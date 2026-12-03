import type { Meta, RankedStream, Stream } from "../types";

/**
 * Checks whether a stream's filename names a different show or film than the one asked for.
 * Add-ons occasionally misindex another show (e.g. a different series sharing `S01E03`, or a
 * spinoff/sequel with an extra subtitle) under the requested IMDb id.
 *
 * Designed to avoid false positives on localized titles, anime romaji fansubs, acronyms and
 * streams that omit a title: a stream is only flagged when at least one source in the same
 * list cleanly matches a known title, and non-English-original shows keep large recurring
 * alternative-title clusters (such as romaji fansub releases).
 */

export interface WantedTitle {
  /** Known titles for the requested show or film (display title, original title, progress fallback). */
  names: string[];
  /** Current episode's title, so a filename repeating it before `S01E03` isn't mistaken for a spinoff. */
  episodeTitle?: string | null;
  /** ISO 639-1 original language (e.g. "en", "ja"), when known. */
  originalLanguage?: string | null;
  /** True for episodes of a series. */
  isSeries?: boolean;
}

/** Build a {@link WantedTitle} from loaded metadata and/or saved progress; undefined if no title is known yet. */
export function wantedTitleOf(
  meta: Pick<Meta, "name" | "type" | "details" | "videos"> | undefined,
  videoId?: string,
  fallbackName?: string | null,
): WantedTitle | undefined {
  const names: string[] = [];
  const push = (s?: string | null) => {
    const t = s?.trim();
    if (t && !names.includes(t)) names.push(t);
  };
  push(meta?.name);
  push(meta?.details?.originalTitle);
  push(fallbackName);
  if (!names.length) return undefined;
  const episodeTitle = videoId ? meta?.videos?.find((v) => v.id === videoId)?.title : undefined;
  return {
    names,
    episodeTitle: episodeTitle || null,
    originalLanguage: meta?.details?.originalLanguage ?? null,
    isSeries: meta ? meta.type === "series" : videoId?.includes(":") ?? false,
  };
}

const STOP_WORDS = new Set([
  "the",
  "a",
  "an",
  "of",
  "and",
  "in",
  "on",
  "at",
  "to",
  "for",
  "with",
  "by",
  "from",
  "de",
  "la",
  "le",
  "les",
  "el",
  "los",
  "las",
  "der",
  "die",
  "das",
]);

const COUNTRY_TAGS = new Set(["us", "uk", "au", "ca", "nz", "jp", "kr", "fr", "de"]);
const SEQUEL_TOKENS = new Set(["2", "3", "4", "5", "6", "7", "8", "9", "ii", "iii", "iv", "v", "vi"]);
const VIDEO_EXT = /\.(?:mkv|mp4|avi|ts|m2ts|webm|mov|m4v|iso)$/i;
const LEADING_DECOR = /^[^\p{L}\p{N}\[(【]+/u;
const LEADING_TAG = /^(?:\[[^\]]{1,48}\]|\([^)]{1,48}\)|【[^】]{1,48}】)\s*/;
const YEAR_RE = /^(?:19|20)\d{2}$/;

/** Structural markers that end the title portion of a release/file name (pre-compiled with `g` flag for zero-alloc scanning). */
const EPISODE_CUTS: RegExp[] = [
  /(?:^|[\s._\-\[(])s\d{1,2}[\s._-]?e\d{1,4}\b/gi,
  /(?:^|[\s._\-\[(])s\d{1,2}\s*[-~]\s*s?\d{1,2}\b/gi,
  /(?:^|[\s._\-\[(])s\d{1,2}(?:$|[\s._\-\])])/gi,
  /(?:^|[\s._\-\[(])\d{1,2}x\d{2,3}\b/gi,
  /(?:^|[\s._\-\[(])\d{1,2}(?:st|nd|rd|th)?[\s._-]*(?:season|temporada|saison|staffel|stagione|sezon|сезон)\b/gi,
  /(?:^|[\s._\-\[(])(?:season|temporada|saison|staffel|stagione|sezon|сезон|complete|integrale|intégrale)(?:$|[\s._\-\]):])/gi,
  /\s+-\s+\d{1,4}(?:v\d)?(?:\s|$|[\[(])/gi,
  /(?:^|[\s._\-\[(])(?:episode|ep\.?)\s*\d{1,4}\b/gi,
];

const SERIES_PART_CUT = /(?:^|[\s._\-\[(])(?:part|pt\.?)\s*\d+\b/gi;
const DELIM_CHAR = /[\s._\-\[(]/;
const EDGE_DELIMS = /^[\s._\-\[(]+|[\s._\-\])]+$/g;

const QUALITY_CUTS: { re: RegExp; word?: string; allowAtZero?: boolean }[] = [
  { re: /(?:^|[\s._\-\[(])(?:2160p|1440p|1080[pi]|720p|576p|480p|360p|4k|uhd)(?:$|[\s._\-\])])/gi, allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])(?:web[\s._-]?(?:dl|rip)|blu[\s._-]?ray|bdrip|brrip|bdremux|remux|hdtv|dvdrip|hdrip|hdcam|camrip|telesync|hdts)(?:$|[\s._\-\])])/gi, allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])(?:amzn|hmax|dsnp|atvp|pcok|hulu|itunes)(?:$|[\s._\-\])])/gi, allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])(?:x264|x265|h\.?264|h\.?265|hevc|avc|av1|xvid|divx|10[\s._-]?bit|hdr10\+?|hdr|dovi|dv|ddp?\d|aac|ac3|eac3|dts(?:[\s._-]?hd|[:\-. ]?x)?|truehd|atmos|flac|opus)(?:$|[\s._\-\])])/gi, allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])(?:multi(?:[\s._-]?audio|[\s._-]?subs?)?|dual[\s._-]?audio|dubbed|dublado|proper|repack|internal|extended|unrated|theatrical|remastered|imax|directors?[\s._-]?cut|final[\s._-]?cut|special[\s._-]?edition|uncut|open[\s._-]?matte|swesub|engsub|vostfr|truefrench|lektor)(?:$|[\s._\-\])])/gi, allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])web(?:$|[\s._\-\])])/gi, word: "web", allowAtZero: true },
  { re: /(?:^|[\s._\-\[(])(?:19|20)\d{2}(?:$|[\s._\-\])])/g },
];

function normalizeText(s: string): string {
  return s
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/&/g, " and ")
    // Collapse dotted acronyms ("A.B.C.D." -> "ABCD", "E.F." -> "EF").
    .replace(/(?:^|[\s._\-])((?:[a-zA-Z]\.){2,})(?=$|[\s._\-])/g, (m, g: string) => m.replace(g, g.replace(/\./g, "")))
    // Keep contractions/possessives together ("Baker's" -> "Bakers").
    .replace(/['’`]/g, "")
    .toLowerCase();
}

function tokenize(s: string): string[] {
  return normalizeText(s).match(/[\p{L}\p{N}]+/gu) ?? [];
}

function contentTokens(tokens: string[]): string[] {
  const kept = tokens.filter((t) => !STOP_WORDS.has(t));
  return kept.length ? kept : tokens;
}

type ScriptKind = "latin" | "other" | "neutral";

function scriptOf(s: string): ScriptKind {
  const hasLatin = /\p{Script=Latin}/u.test(s);
  const hasOtherLetter = /(?=\p{L})(?!\p{Script=Latin})./u.test(s);
  if (hasLatin) return "latin";
  if (hasOtherLetter) return "other";
  return "neutral";
}

function cleanDisplay(raw: string): string {
  return raw
    .replace(/[._]+/g, " ")
    .replace(/[\s\-:(\[【]+$/, "")
    .replace(/\s+/g, " ")
    .trim();
}

interface ExtractOptions {
  isSeries?: boolean;
  /** Lowercased tokens present in the wanted title so we never cut inside it (e.g. "web" in "Velvet Web", "2049" in "Harbor Runner 2049"). */
  wantedWords?: ReadonlySet<string>;
}

/** Extract the human-readable title prefix from a single release/file string, or null when none is present. */
export function extractTitlePrefix(raw: string, opts: ExtractOptions = {}): string | null {
  let s = raw.trim().replace(LEADING_DECOR, "").trim();
  if (!s) return null;

  // Folder path ("Season 1/Show.S01E03.mkv"): take basename; leave bilingual "A / B" intact (handled by caller).
  if (s.includes("/") && !s.includes(" / ")) {
    const base = s.split("/").pop()?.trim();
    if (base) s = base;
  }

  s = s.replace(VIDEO_EXT, "").trim();
  // Strip leading release-group tags ("[Group] ", "(2010) ") without emptying the string.
  let stripped = s;
  for (let i = 0; i < 4; i++) {
    const next = stripped.replace(LEADING_TAG, "").trim();
    if (next === stripped || !next) break;
    stripped = next;
  }
  s = stripped;

  const wanted = opts.wantedWords;
  let cut = s.length;
  const consider = (g: RegExp, allowAtZero = false) => {
    g.lastIndex = 0;
    for (let m = g.exec(s); m; m = g.exec(s)) {
      // Skip leading delimiter character so index points to the marker itself.
      let idx = m.index;
      if (idx < s.length && DELIM_CHAR.test(s[idx])) idx++;
      if (!allowAtZero && idx === 0) continue;
      if (idx >= cut) break;
      // Never cut on a token that belongs to the wanted title itself (e.g. "2049", "web", "final").
      if (wanted) {
        const token = m[0].replace(EDGE_DELIMS, "").toLowerCase();
        if (wanted.has(token)) continue;
      }
      cut = idx;
      break;
    }
  };

  for (const re of EPISODE_CUTS) consider(re, true);
  if (opts.isSeries) consider(SERIES_PART_CUT, false);
  for (const { re, word, allowAtZero } of QUALITY_CUTS) {
    if (word && wanted?.has(word)) continue;
    consider(re, !!allowAtZero);
  }

  let prefix = cleanDisplay(s.slice(0, cut));
  if (!prefix) return null;

  // Strip trailing year or country disambiguators ("Show (2010)", "Silver Harbor US") when not part of the wanted title.
  const parts = prefix.split(" ");
  while (parts.length > 1) {
    const tail = parts[parts.length - 1].replace(/^[(\[]|[)\]]$/g, "").toLowerCase();
    if ((YEAR_RE.test(tail) || COUNTRY_TAGS.has(tail)) && !wanted?.has(tail)) {
      parts.pop();
    } else {
      break;
    }
  }
  prefix = cleanDisplay(parts.join(" "));
  return tokenize(prefix).length ? prefix : null;
}

/** Extract candidate title prefixes from a stream (authoritative `behaviorHints.filename` first, then release title lines). */
function streamCandidates(stream: Stream, opts: ExtractOptions): { fromFile: string[]; fromRows: string[] } {
  const splitBilingual = (line: string): string[] =>
    line
      .split(/\s+\/\s+|\s+\|\s+/)
      .map((seg) => extractTitlePrefix(seg, opts))
      .filter((x): x is string => !!x);

  const rawFile = typeof stream.behaviorHints?.filename === "string" ? stream.behaviorHints.filename.trim() : "";
  const fromFile = rawFile ? splitBilingual(rawFile) : [];

  const fromRows: string[] = [];
  for (const field of [stream.title, stream.description]) {
    if (!field) continue;
    const lines = field
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean)
      .slice(0, 2);
    for (const line of lines) {
      // Skip metadata-only stat lines ("👤 2 💾 1.0 GB ...").
      if (/^[👤💾🔎⚙️📹🔊⭐🏷️🌎🌍🌏]/u.test(line)) continue;
      for (const cand of splitBilingual(line)) {
        if (!fromRows.includes(cand)) fromRows.push(cand);
      }
    }
  }
  return { fromFile, fromRows };
}

interface WantedVariant {
  all: string[];
  content: string[];
  joined: string;
  acronyms: Set<string>;
  sequels: Set<string>;
  script: ScriptKind;
}

function buildVariant(name: string): WantedVariant | null {
  const all = tokenize(name);
  if (!all.length) return null;
  const content = contentTokens(all);
  const acronyms = new Set<string>();
  if (all.length >= 2) {
    const a1 = all.map((t) => t[0]).join("");
    if (a1.length >= 2) acronyms.add(a1);
  }
  if (content.length >= 2) {
    const a2 = content.map((t) => t[0]).join("");
    if (a2.length >= 2) acronyms.add(a2);
  }
  const sequels = new Set(all.filter((t) => SEQUEL_TOKENS.has(t)));
  return { all, content, joined: content.join(""), acronyms, sequels, script: scriptOf(name) };
}

function expandWanted(names: string[]): { variants: WantedVariant[]; wantedWords: Set<string>; scripts: Set<ScriptKind> } {
  const variants: WantedVariant[] = [];
  const wantedWords = new Set<string>();
  const scripts = new Set<ScriptKind>();
  const seen = new Set<string>();
  const add = (raw: string) => {
    const v = buildVariant(raw);
    if (!v) return;
    const key = v.all.join(" ");
    if (seen.has(key)) return;
    seen.add(key);
    variants.push(v);
    for (const t of v.all) wantedWords.add(t);
    scripts.add(v.script);
  };

  for (const name of names) {
    add(name);
    // Strip parenthetical disambiguators like "Silver Harbor (US)" or "Glass Coast (2011)".
    const stripped = name.replace(/\s*\([^)]*\)\s*$/, "").trim();
    if (stripped && stripped !== name) add(stripped);
    // For colon-subtitled titles ("Starlight: Beyond the Rim"),
    // allow matching either the main title before `:` or a distinctive subtitle after `:`.
    const colon = name.indexOf(":");
    if (colon > 0) {
      const left = name.slice(0, colon).trim();
      const right = name.slice(colon + 1).trim();
      if (tokenize(left).length >= 1) add(left);
      const rightTokens = contentTokens(tokenize(right));
      if (rightTokens.length >= 2 || (rightTokens.length === 1 && rightTokens[0].length >= 5)) add(right);
    }
  }
  return { variants, wantedWords, scripts };
}

type MatchKind = "match" | "spinoff" | "mismatch" | "unknown";

function compareCandidate(
  cand: string,
  variants: WantedVariant[],
  wantedScripts: Set<ScriptKind>,
  episodeWords: Set<string>,
): MatchKind {
  const fileAll = tokenize(cand);
  if (!fileAll.length) return "unknown";
  const fileContent = contentTokens(fileAll);
  const fileJoined = fileContent.join("");
  const fileScript = scriptOf(cand);

  // Different script than every known title (e.g. Cyrillic filename vs Latin metadata): can't verify.
  if (fileScript !== "neutral" && !wantedScripts.has("neutral") && !wantedScripts.has(fileScript)) {
    return "unknown";
  }

  let sawSpinoff = false;
  for (const w of variants) {
    if (fileScript !== "neutral" && w.script !== "neutral" && fileScript !== w.script) continue;

    // 1. Exact content-token match or joined alphanumeric match ("Harbor-Line" === "Harborline", "9-1-1" === "911").
    if (fileJoined === w.joined || fileAll.join("") === w.all.join("")) return "match";

    // 2. Acronym match ("SH" -> "Silver Harbor", "TBOH" -> "The Book of Hours").
    if (fileAll.length === 1 && w.acronyms.has(fileAll[0])) return "match";

    // 3. Sequel-number guard: if the wanted title specifies a sequel number ("Glass Coast 2")
    // that the file omits, don't let partial overlap treat the first film as a match.
    const fileAllSet = new Set(fileAll);
    const missingSequel = [...w.sequels].some((n) => !fileAllSet.has(n));

    // 4. Prefix + extra words check: e.g. "Silver Harbor Dark Tide" vs "Silver Harbor".
    if (
      !missingSequel &&
      fileContent.length > w.content.length &&
      w.content.every((t, i) => fileContent[i] === t)
    ) {
      const extra = fileContent.slice(w.content.length);
      // If the extra words are simply the episode's own title, it's a match.
      if (episodeWords.size > 0 && extra.every((t) => episodeWords.has(t))) return "match";
      sawSpinoff = true;
      continue;
    }

    // 5. High token overlap (handles minor word differences/omissions in long titles).
    if (!missingSequel && w.content.length >= 2) {
      const wSet = new Set(w.content);
      const shared = fileContent.filter((t) => wSet.has(t)).length;
      const extraInFile = fileContent.length - shared;
      // Require strong Jaccard similarity so 2-word near-collisions ("Quiet Doctor" vs "Quiet Harbor", Jaccard 1/3) don't pass.
      const union = wSet.size + extraInFile;
      if (shared >= 2 && shared / union >= 0.5) return "match";
      if (w.content.length >= 3 && shared / w.content.length >= 0.67 && extraInFile <= 1) return "match";
    }
  }

  return sawSpinoff ? "spinoff" : "mismatch";
}

/**
 * Identify streams in `streams` whose filename clearly names another show or film.
 * Returns a map from each mismatched stream to the title read from its filename.
 */
export function findWrongTitles(streams: readonly RankedStream[], wanted?: WantedTitle | null): Map<RankedStream, string> {
  const out = new Map<RankedStream, string>();
  if (!wanted?.names.length || !streams.length) return out;

  const { variants, wantedWords, scripts } = expandWanted(wanted.names);
  if (!variants.length) return out;

  const episodeWords = new Set(wanted.episodeTitle ? contentTokens(tokenize(wanted.episodeTitle)) : []);
  const opts: ExtractOptions = { isSeries: wanted.isSeries, wantedWords };

  interface Classified {
    stream: RankedStream;
    kind: MatchKind;
    display: string | null;
    key: string | null;
  }

  const classified: Classified[] = streams.map((stream) => {
    const { fromFile, fromRows } = streamCandidates(stream.stream, opts);
    // Prefer authoritative `behaviorHints.filename`; only fall back to title/description rows when filename
    // is absent or in another script (e.g. Cyrillic filename paired with a bilingual "RU / EN" row header).
    const fileKinds = fromFile.map((c) => ({ cand: c, kind: compareCandidate(c, variants, scripts, episodeWords) }));
    const fileDecided = fileKinds.some((x) => x.kind !== "unknown");
    const pool = fileDecided
      ? fileKinds
      : [...fileKinds, ...fromRows.map((c) => ({ cand: c, kind: compareCandidate(c, variants, scripts, episodeWords) }))];

    if (!pool.length) return { stream, kind: "unknown", display: null, key: null };
    if (pool.some((x) => x.kind === "match")) return { stream, kind: "match", display: null, key: null };

    const spinoff = pool.find((x) => x.kind === "spinoff");
    if (spinoff) {
      const key = contentTokens(tokenize(spinoff.cand)).join(" ");
      return { stream, kind: "spinoff", display: spinoff.cand, key };
    }
    const mismatch = pool.find((x) => x.kind === "mismatch");
    if (mismatch) {
      const key = contentTokens(tokenize(mismatch.cand)).join(" ");
      return { stream, kind: "mismatch", display: mismatch.cand, key };
    }
    return { stream, kind: "unknown", display: null, key: null };
  });

  // Consensus safety gate: only flag wrong titles when at least one non-otherEpisode stream in this list
  // cleanly matches a known title. Prevents false positives on unmapped localized/romaji-only shows.
  const matchCount = classified.filter((c) => c.kind === "match" && !c.stream.otherEpisode).length;
  if (matchCount === 0) return out;

  const nonEnglishOriginal = !!wanted.originalLanguage && !wanted.originalLanguage.toLowerCase().startsWith("en");
  const titledCount = classified.filter((c) => c.kind !== "unknown").length;
  const mismatchCounts = new Map<string, number>();
  for (const c of classified) {
    if (c.kind === "mismatch" && c.key) mismatchCounts.set(c.key, (mismatchCounts.get(c.key) ?? 0) + 1);
  }

  for (const c of classified) {
    if (!c.display) continue;
    if (c.kind === "spinoff") {
      out.set(c.stream, c.display);
    } else if (c.kind === "mismatch") {
      // On non-English-original titles (e.g. anime with romaji fansubs alongside English releases),
      // a large recurring cluster sharing one alternative title is usually the show's romanized title.
      const count = c.key ? (mismatchCounts.get(c.key) ?? 0) : 0;
      if (nonEnglishOriginal && count >= 3 && titledCount > 0 && count / titledCount >= 0.2) continue;
      out.set(c.stream, c.display);
    }
  }

  return out;
}
