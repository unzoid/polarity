import type { Meta, RankedStream, Stream } from "../types";

export interface WantedTitle {
  names: string[]; episodeTitle?: string | null; originalLanguage?: string | null; isSeries?: boolean;
}

export function wantedTitleOf(
  meta: Pick<Meta, "name" | "type" | "details" | "videos"> | undefined,
  videoId?: string,
  fallbackName?: string | null,
): WantedTitle | undefined {
  const names = [...new Set([meta?.name, meta?.details?.originalTitle, fallbackName].map((s) => s?.trim()).filter((s): s is string => !!s))];
  if (!names.length) return undefined;
  return {
    names,
    episodeTitle: (videoId ? meta?.videos?.find((v) => v.id === videoId)?.title : undefined) || null,
    originalLanguage: meta?.details?.originalLanguage ?? null,
    isSeries: meta ? meta.type === "series" : videoId?.includes(":") ?? false,
  };
}

const STOP_WORDS = new Set("the a an of and in on at to for with by from de la le les el los las der die das".split(" "));
const COUNTRY_TAGS = new Set("us uk au ca nz jp kr fr de".split(" "));
const SEQUEL_TOKENS = new Set("2 3 4 5 6 7 8 9 ii iii iv v vi".split(" "));
const VIDEO_EXT = /\.(?:mkv|mp4|avi|ts|m2ts|webm|mov|m4v|iso)$/i;
const LEADING_DECOR = /^[^\p{L}\p{N}\[(【]+/u;
const LEADING_TAG = /^(?:\[[^\]]{1,48}\]|\([^)]{1,48}\)|【[^】]{1,48}】)\s*/;
const YEAR_RE = /^(?:19|20)\d{2}$/;
const DELIM_CHAR = /[\s._\-\[(]/;
const EDGE_DELIMS = /^[\s._\-\[(]+|[\s._\-\])]+$/g;
const B = String.raw`(?:^|[\s._\-\[(])`;
const E = String.raw`(?:$|[\s._\-\])])`;
const cutRe = (body: string, flags = "gi") => new RegExp(body, flags);

const EPISODE_CUTS = [
  `${B}s\\d{1,2}[\\s._-]?e\\d{1,4}\\b`,
  `${B}s\\d{1,2}\\s*[-~]\\s*s?\\d{1,2}\\b`,
  `${B}s\\d{1,2}${E}`,
  `${B}\\d{1,2}x\\d{2,3}\\b`,
  `${B}\\d{1,2}(?:st|nd|rd|th)?[\\s._-]*(?:season|temporada|saison|staffel|stagione|sezon|сезон)\\b`,
  `${B}(?:season|temporada|saison|staffel|stagione|sezon|сезон|complete|integrale|intégrale)(?:$|[\\s._\\-\\]):])`,
  `\\s+-\\s+\\d{1,4}(?:v\\d)?(?:\\s|$|[\\[(])`,
  `${B}(?:episode|ep\\.?)\\s*\\d{1,4}\\b`,
].map((p) => cutRe(p));

const SERIES_PART_CUT = cutRe(`${B}(?:part|pt\\.?)\\s*\\d+\\b`);

const QUALITY_CUTS: [RegExp, string | undefined, boolean][] = [
  ...[
    `${B}(?:2160p|1440p|1080[pi]|720p|576p|480p|360p|4k|uhd)${E}`,
    `${B}(?:web[\\s._-]?(?:dl|rip)|blu[\\s._-]?ray|bdrip|brrip|bdremux|remux|hdtv|dvdrip|hdrip|hdcam|camrip|telesync|hdts)${E}`,
    `${B}(?:amzn|hmax|dsnp|atvp|pcok|hulu|itunes)${E}`,
    `${B}(?:x264|x265|h\\.?264|h\\.?265|hevc|avc|av1|xvid|divx|10[\\s._-]?bit|hdr10\\+?|hdr|dovi|dv|ddp?\\d|aac|ac3|eac3|dts(?:[\\s._-]?hd|[:\\-. ]?x)?|truehd|atmos|flac|opus)${E}`,
    `${B}(?:multi(?:[\\s._-]?audio|[\\s._-]?subs?)?|dual[\\s._-]?audio|dubbed|dublado|proper|repack|internal|extended|unrated|theatrical|remastered|imax|directors?[\\s._-]?cut|final[\\s._-]?cut|special[\\s._-]?edition|uncut|open[\\s._-]?matte|swesub|engsub|vostfr|truefrench|lektor)${E}`,
  ].map((p): [RegExp, undefined, boolean] => [cutRe(p), undefined, true]),
  [cutRe(`${B}web${E}`), "web", true],
  [cutRe(`${B}(?:19|20)\\d{2}${E}`, "g"), undefined, false],
];

const normalizeText = (s: string) =>
  s.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").replace(/&/g, " and ")
    .replace(/(?:^|[\s._\-])((?:[a-zA-Z]\.){2,})(?=$|[\s._\-])/g, (m, g: string) => m.replace(g, g.replace(/\./g, "")))
    .replace(/['’`]/g, "").toLowerCase();

const tokenize = (s: string): string[] => normalizeText(s).match(/[\p{L}\p{N}]+/gu) ?? [];
const contentTokens = (tokens: string[]): string[] => { const kept = tokens.filter((t) => !STOP_WORDS.has(t)); return kept.length ? kept : tokens; };
type ScriptKind = "latin" | "other" | "neutral";
const scriptOf = (s: string): ScriptKind =>
  /\p{Script=Latin}/u.test(s) ? "latin" : /(?=\p{L})(?!\p{Script=Latin})./u.test(s) ? "other" : "neutral";
const cleanDisplay = (raw: string) => raw.replace(/[._]+/g, " ").replace(/[\s\-:(\[【]+$/, "").replace(/\s+/g, " ").trim();

interface ExtractOptions { isSeries?: boolean; wantedWords?: ReadonlySet<string> }

export function extractTitlePrefix(raw: string, opts: ExtractOptions = {}): string | null {
  let s = raw.trim().replace(LEADING_DECOR, "").trim();
  if (!s) return null;
  if (s.includes("/") && !s.includes(" / ")) s = s.split("/").pop()?.trim() || s;
  s = s.replace(VIDEO_EXT, "").trim();
  for (let i = 0; i < 4; i++) {
    const next = s.replace(LEADING_TAG, "").trim();
    if (next === s || !next) break;
    s = next;
  }

  const wanted = opts.wantedWords;
  let cut = s.length;
  const consider = (g: RegExp, allowAtZero = false) => {
    g.lastIndex = 0;
    for (let m = g.exec(s); m; m = g.exec(s)) {
      let idx = m.index;
      if (idx < s.length && DELIM_CHAR.test(s[idx])) idx++;
      if (idx >= cut) break;
      if ((!allowAtZero && idx === 0) || wanted?.has(m[0].replace(EDGE_DELIMS, "").toLowerCase())) continue;
      cut = idx;
      break;
    }
  };

  for (const re of EPISODE_CUTS) consider(re, true);
  if (opts.isSeries) consider(SERIES_PART_CUT, false);
  for (const [re, word, allowAtZero] of QUALITY_CUTS) if (!word || !wanted?.has(word)) consider(re, allowAtZero);

  const rawPrefix = cleanDisplay(s.slice(0, cut));
  if (!rawPrefix) return null;
  const parts = rawPrefix.split(" ");
  while (parts.length > 1) {
    const tail = parts[parts.length - 1].replace(/^[(\[]|[)\]]$/g, "").toLowerCase();
    if ((YEAR_RE.test(tail) || COUNTRY_TAGS.has(tail)) && !wanted?.has(tail)) parts.pop();
    else break;
  }
  const prefix = cleanDisplay(parts.join(" "));
  return tokenize(prefix).length ? prefix : null;
}

function streamCandidates(stream: Stream, opts: ExtractOptions) {
  const splitBilingual = (line: string) =>
    line.split(/\s+\/\s+|\s+\|\s+/).map((seg) => extractTitlePrefix(seg, opts)).filter((x): x is string => !!x);
  const rawFile = typeof stream.behaviorHints?.filename === "string" ? stream.behaviorHints.filename.trim() : "";
  const fromFile = rawFile ? splitBilingual(rawFile) : [];
  const fromRows: string[] = [];
  for (const field of [stream.title, stream.description]) {
    for (const line of (field ?? "").split(/\r?\n/).map((l) => l.trim()).filter(Boolean).slice(0, 2)) {
      if (!/^[👤💾🔎⚙️📹🔊⭐🏷️🌎🌍🌏]/u.test(line)) {
        for (const cand of splitBilingual(line)) if (!fromRows.includes(cand)) fromRows.push(cand);
      }
    }
  }
  return { fromFile, fromRows };
}

interface WantedVariant {
  all: string[]; content: string[]; joined: string; acronyms: Set<string>; sequels: Set<string>; script: ScriptKind;
}

function expandWanted(names: string[]) {
  const variants: WantedVariant[] = [];
  const wantedWords = new Set<string>();
  const scripts = new Set<ScriptKind>();
  const seen = new Set<string>();
  const add = (raw: string) => {
    const all = tokenize(raw);
    const key = all.join(" ");
    if (!all.length || seen.has(key)) return;
    seen.add(key);
    const content = contentTokens(all);
    const acronyms = new Set([all, content].filter((l) => l.length >= 2).map((l) => l.map((t) => t[0]).join("")).filter((a) => a.length >= 2));
    const script = scriptOf(raw);
    variants.push({ all, content, joined: content.join(""), acronyms, sequels: new Set(all.filter((t) => SEQUEL_TOKENS.has(t))), script });
    all.forEach((t) => wantedWords.add(t));
    scripts.add(script);
  };
  for (const name of names) {
    add(name);
    const stripped = name.replace(/\s*\([^)]*\)\s*$/, "").trim();
    if (stripped && stripped !== name) add(stripped);
    const colon = name.indexOf(":");
    if (colon > 0) {
      const left = name.slice(0, colon).trim();
      const right = name.slice(colon + 1).trim();
      if (tokenize(left).length) add(left);
      const rt = contentTokens(tokenize(right));
      if (rt.length >= 2 || (rt.length === 1 && rt[0].length >= 5)) add(right);
    }
  }
  return { variants, wantedWords, scripts };
}

type MatchKind = "match" | "spinoff" | "mismatch" | "unknown";

function compareCandidate(cand: string, variants: WantedVariant[], wantedScripts: Set<ScriptKind>, episodeWords: Set<string>): MatchKind {
  const fileAll = tokenize(cand);
  if (!fileAll.length) return "unknown";
  const fileContent = contentTokens(fileAll);
  const fileJoined = fileContent.join("");
  const fileScript = scriptOf(cand);
  if (fileScript !== "neutral" && !wantedScripts.has("neutral") && !wantedScripts.has(fileScript)) return "unknown";

  const fileAllSet = new Set(fileAll);
  let sawSpinoff = false;
  for (const w of variants) {
    if (fileScript !== "neutral" && w.script !== "neutral" && fileScript !== w.script) continue;
    if (fileJoined === w.joined || fileAll.join("") === w.all.join("") || (fileAll.length === 1 && w.acronyms.has(fileAll[0]))) return "match";
    if ([...w.sequels].some((n) => !fileAllSet.has(n))) continue;
    if (fileContent.length > w.content.length && w.content.every((t, i) => fileContent[i] === t)) {
      if (episodeWords.size > 0 && fileContent.slice(w.content.length).every((t) => episodeWords.has(t))) return "match";
      sawSpinoff = true;
      continue;
    }
    if (w.content.length >= 2) {
      const wSet = new Set(w.content);
      const shared = fileContent.filter((t) => wSet.has(t)).length;
      const extraInFile = fileContent.length - shared;
      if ((shared >= 2 && shared / (wSet.size + extraInFile) >= 0.5) || (w.content.length >= 3 && shared / w.content.length >= 0.67 && extraInFile <= 1)) {
        return "match";
      }
    }
  }
  return sawSpinoff ? "spinoff" : "mismatch";
}

export function findWrongTitles(streams: readonly RankedStream[], wanted?: WantedTitle | null): Map<RankedStream, string> {
  const out = new Map<RankedStream, string>();
  if (!wanted?.names.length || !streams.length) return out;
  const { variants, wantedWords, scripts } = expandWanted(wanted.names);
  if (!variants.length) return out;

  const episodeWords = new Set(wanted.episodeTitle ? contentTokens(tokenize(wanted.episodeTitle)) : []);
  const opts: ExtractOptions = { isSeries: wanted.isSeries, wantedWords };
  const classify = (cand: string) => ({ cand, kind: compareCandidate(cand, variants, scripts, episodeWords) });

  const classified = streams.map((stream) => {
    const { fromFile, fromRows } = streamCandidates(stream.stream, opts);
    const fileKinds = fromFile.map(classify);
    const pool = fileKinds.some((x) => x.kind !== "unknown") ? fileKinds : [...fileKinds, ...fromRows.map(classify)];
    if (!pool.length || pool.some((x) => x.kind === "match")) return { stream, kind: pool.length ? ("match" as const) : ("unknown" as const) };
    const pick = pool.find((x) => x.kind === "spinoff") ?? pool.find((x) => x.kind === "mismatch");
    return pick ? { stream, kind: pick.kind, display: pick.cand, key: contentTokens(tokenize(pick.cand)).join(" ") } : { stream, kind: "unknown" as const };
  });

  if (!classified.some((c) => c.kind === "match" && !c.stream.otherEpisode)) return out;
  const nonEnglishOriginal = !!wanted.originalLanguage && !wanted.originalLanguage.toLowerCase().startsWith("en");
  const titledCount = classified.filter((c) => c.kind !== "unknown").length;
  const mismatchCounts = new Map<string, number>();
  for (const c of classified) if (c.kind === "mismatch" && c.key) mismatchCounts.set(c.key, (mismatchCounts.get(c.key) ?? 0) + 1);

  for (const c of classified) {
    if (!c.display) continue;
    const count = c.kind === "mismatch" && c.key ? (mismatchCounts.get(c.key) ?? 0) : 0;
    if (c.kind === "mismatch" && nonEnglishOriginal && count >= 3 && titledCount > 0 && count / titledCount >= 0.2) continue;
    out.set(c.stream, c.display);
  }
  return out;
}
