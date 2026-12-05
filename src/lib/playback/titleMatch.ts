import { playContext } from "../anime/playContext";
import type { Meta, RankedStream, Stream } from "../types";

export interface WantedTitle {
  names: string[]; episodeTitle?: string | null; originalLanguage?: string | null; isSeries?: boolean; isAnime?: boolean;
}

export function wantedTitleOf(
  meta: Pick<Meta, "name" | "type" | "details" | "videos"> | undefined,
  videoId?: string,
  fallbackName?: string | null,
): WantedTitle | undefined {
  const seasonNames = videoId ? (playContext.seasonNames(videoId) ?? []) : [];
  const names = [...new Set([meta?.name, meta?.details?.originalTitle, fallbackName, ...seasonNames].map((s) => s?.trim()).filter((s): s is string => !!s))];
  if (!names.length) return undefined;
  const isAnime = !!videoId && (videoId.startsWith("kitsu:") || !!playContext.episode(videoId) || seasonNames.length > 0);
  return {
    names,
    episodeTitle: (videoId ? meta?.videos?.find((v) => v.id === videoId)?.title : undefined) || null,
    originalLanguage: meta?.details?.originalLanguage ?? null,
    isSeries: meta ? meta.type === "series" : videoId?.includes(":") ?? false,
    ...(isAnime ? { isAnime: true } : {}),
  };
}

const STOP_WORDS = new Set("the a an of and in on at to for with by from de la le les el los las der die das".split(" "));
const COUNTRY_TAGS = new Set("us uk au ca nz jp kr fr de".split(" "));
const SEQUEL_TOKENS = new Set("2 3 4 5 6 7 8 9 ii iii iv v vi".split(" "));
const VIDEO_EXT = /\.(?:mkv|mp4|avi|ts|m2ts|webm|mov|m4v|iso)$/i;
const LEADING_DECOR = /^[^\p{L}\p{N}\[(【]+/u;
const YEAR_RE = /^(?:19|20)\d{2}$/;
const DELIM_CHAR = /[\s._\-\[(]/;
const EDGE_DELIMS = /^[\s._\-\[(]+|[\s._\-\])]+$/g;
const DOTTED_ACRONYM_RE = /(?:^|[\s._\-])((?:[a-zA-Z]\.){2,})(?=$|[\s._\-])/g;
const APOSTROPHE_RE = /['’`]/g;
const COMBINING_RE = /[\u0300-\u036f]/g;
const UNI_TOKEN_RE = /[\p{L}\p{N}]+/gu;
const LATIN_RE = /\p{Script=Latin}/u;
const OTHER_LETTER_RE = /(?=\p{L})(?!\p{Script=Latin})./u;
const CLEAN_DOTS_RE = /[._]+/g;
const CLEAN_TAIL_RE = /[\s\-:(\[【]+$/;
const CLEAN_SPACES_RE = /\s+/g;
const HAS_ASCII_ALNUM_OR_AMP = /[a-zA-Z0-9&]/;
const HAS_UNI_ALNUM = /[\p{L}\p{N}]/u;
const HAS_LETTER_RE = /\p{L}/u;
const NUMERIC_ONLY_RE = /^\d+$/;
const PATH_SPLIT_RE = /[\\/]+/;
const FANSUB_CUE_RE = /^[\[【]|(?:\s+-\s+\d{1,4}(?:v\d)?(?:\s|$|[\[(]))/;
const SEASON_QUALIFIER_WORDS = new Set("final season seasons part pt cour arc chapter chapters ii iii iv v 2nd 3rd 4th 5th 1 2 3 4 5".split(" "));
const BILINGUAL_SPLIT_RE = /\s+\/\s+|\s+\|\s+/;
const LINE_SPLIT_RE = /\r?\n/;
const STAT_LINE_RE = /^[👤💾🔎⚙️📹🔊⭐🏷️🌎🌍🌏]/u;
const PAREN_TAIL_RE = /\s*\([^)]*\)\s*$/;

const PRIMARY_CUT_RE = new RegExp(
  "(?:^|[\\s._\\-\\[(])(?:" +
    "s\\d{1,2}[\\s._-]?e\\d{1,4}\\b|" +
    "s\\d{1,2}\\s*[-~]\\s*s?\\d{1,2}\\b|" +
    "s\\d{1,2}(?=$|[\\s._\\-\\])])|" +
    "\\d{1,2}x\\d{2,3}\\b|" +
    "\\d{1,2}(?:st|nd|rd|th)?[\\s._-]*(?:season|temporada|saison|staffel|stagione|sezon|сезон)\\b|" +
    "(?:(?:the[\\s._-]+)?final[\\s._-]+(?:season|chapters?|arc)\\b)|" +
    "(?:season|temporada|saison|staffel|stagione|sezon|сезон|complete|integrale|intégrale)(?=$|[\\s._\\-\\]):])|" +
    "(?:episode|ep\\.?)\\s*\\d{1,4}\\b|" +
    "(?:2160p|1440p|1080[pi]|720p|576p|480p|360p|4k|uhd|" +
    "web[\\s._-]?(?:dl|rip)|blu[\\s._-]?ray|bdrip|brrip|bdremux|remux|hdtv|dvdrip|hdrip|hdcam|camrip|telesync|hdts|" +
    "amzn|hmax|dsnp|atvp|pcok|hulu|itunes|" +
    "x264|x265|h\\.?264|h\\.?265|hevc|avc|av1|xvid|divx|10[\\s._-]?bit|hdr10\\+?|hdr|dovi|dv|ddp?\\d|aac|ac3|eac3|dts(?:[\\s._-]?hd|[:\\-. ]?x)?|truehd|atmos|flac|opus|" +
    "multi(?:[\\s._-]?audio|[\\s._-]?subs?)?|dual[\\s._-]?audio|dubbed|dublado|proper|repack|internal|extended|unrated|theatrical|remastered|imax|directors?[\\s._-]?cut|final[\\s._-]?cut|special[\\s._-]?edition|uncut|open[\\s._-]?matte|swesub|engsub|vostfr|truefrench|lektor|" +
    "web)(?=$|[\\s._\\-\\])])" +
  ")|\\s+-\\s+\\d{1,4}(?:v\\d)?(?=\\s|$|[\\[(])",
  "gi",
);

const YEAR_CUT_RE = /(?:^|[\s._\-\[(])(?:19|20)\d{2}(?=$|[\s._\-\])])/g;
const SERIES_SECONDARY_CUT_RE = /(?:^|[\s._\-\[(])(?:(?:19|20)\d{2}(?=$|[\s._\-\])])|(?:part|pt\.?|cour)\s*(?:\d+|[ivx]+)\b)/gi;

function isAscii(s: string): boolean {
  for (let i = 0; i < s.length; i++) if (s.charCodeAt(i) > 127) return false;
  return true;
}

function isDelimAt(s: string, idx: number): boolean {
  const c = s.charCodeAt(idx);
  if (c === 32 || c === 46 || c === 95 || c === 45 || c === 91 || c === 40 || c === 9 || c === 10 || c === 13) return true;
  return c > 127 && DELIM_CHAR.test(s[idx]);
}

function normalizeText(s: string, ascii: boolean): string {
  let out = ascii ? s : s.normalize("NFKD").replace(COMBINING_RE, "");
  if (out.includes("&")) out = out.replace(/&/g, " and ");
  if (out.includes(".")) out = out.replace(DOTTED_ACRONYM_RE, (m, g: string) => m.replace(g, g.replace(/\./g, "")));
  if (out.includes("'") || out.includes("`") || (!ascii && out.includes("’"))) out = out.replace(APOSTROPHE_RE, "");
  return out.toLowerCase();
}

function tokenizeAsciiLower(s: string): string[] {
  const out: string[] = [];
  let start = -1;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if ((c >= 97 && c <= 122) || (c >= 48 && c <= 57)) {
      if (start < 0) start = i;
    } else if (start >= 0) {
      out.push(s.slice(start, i));
      start = -1;
    }
  }
  if (start >= 0) out.push(s.slice(start));
  return out;
}

function tokenize(s: string, ascii = isAscii(s)): string[] {
  const norm = normalizeText(s, ascii);
  return ascii ? tokenizeAsciiLower(norm) : (norm.match(UNI_TOKEN_RE) ?? []);
}

function contentTokens(tokens: string[]): string[] {
  let dropped = false;
  for (let i = 0; i < tokens.length; i++) {
    if (STOP_WORDS.has(tokens[i])) { dropped = true; break; }
  }
  if (!dropped) return tokens;
  const kept: string[] = [];
  for (let i = 0; i < tokens.length; i++) if (!STOP_WORDS.has(tokens[i])) kept.push(tokens[i]);
  return kept.length ? kept : tokens;
}

type ScriptKind = "latin" | "other" | "neutral";

function scriptOf(s: string, ascii = isAscii(s)): ScriptKind {
  if (ascii) {
    for (let i = 0; i < s.length; i++) {
      const c = s.charCodeAt(i);
      if ((c >= 65 && c <= 90) || (c >= 97 && c <= 122)) return "latin";
    }
    return "neutral";
  }
  if (LATIN_RE.test(s)) return "latin";
  if (OTHER_LETTER_RE.test(s)) return "other";
  return "neutral";
}

function cleanDisplay(raw: string): string {
  let out = raw;
  if (out.includes(".") || out.includes("_")) out = out.replace(CLEAN_DOTS_RE, " ");
  out = out.replace(CLEAN_TAIL_RE, "");
  if (out.includes("  ") || out.includes("\t") || out.includes("\n")) out = out.replace(CLEAN_SPACES_RE, " ");
  return out.trim();
}

const hasTitleToken = (s: string): boolean => HAS_ASCII_ALNUM_OR_AMP.test(s) || HAS_UNI_ALNUM.test(s);

interface ExtractOptions { isSeries?: boolean; wantedWords?: ReadonlySet<string> }

function findCut(s: string, re: RegExp, allowAtZero: boolean, wanted: ReadonlySet<string> | undefined, limit: number): number {
  re.lastIndex = 0;
  for (let m = re.exec(s); m; m = re.exec(s)) {
    let idx = m.index;
    if (idx < s.length && isDelimAt(s, idx)) idx++;
    if (!allowAtZero && idx === 0) continue;
    if (idx >= limit) break;
    if (wanted && wanted.has(m[0].replace(EDGE_DELIMS, "").toLowerCase())) continue;
    return idx;
  }
  return limit;
}

function hasDigit(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c >= 48 && c <= 57) return true;
  }
  return false;
}

function stripLeadingTags(s: string): string {
  let start = 0;
  const len = s.length;
  for (let i = 0; i < 4 && start < len; i++) {
    const open = s.charCodeAt(start);
    const close = open === 91 ? 93 : open === 40 ? 41 : open === 0x3010 ? 0x3011 : 0;
    if (close === 0) break;
    let end = -1;
    const maxEnd = Math.min(len - 1, start + 49);
    for (let j = start + 1; j <= maxEnd; j++) {
      if (s.charCodeAt(j) === close) { end = j; break; }
    }
    if (end <= start + 1) break;
    let next = end + 1;
    while (next < len && (s.charCodeAt(next) === 32 || s.charCodeAt(next) === 9)) next++;
    if (next >= len) break;
    start = next;
  }
  return start === 0 ? s : s.slice(start);
}
function extractSegmentPrefix(raw: string, opts: ExtractOptions): string | null {
  let s = raw.trim();
  if (!s) return null;
  const c0 = s.charCodeAt(0);
  const startsClean = (c0 >= 65 && c0 <= 90) || (c0 >= 97 && c0 <= 122) || (c0 >= 48 && c0 <= 57) || c0 === 91 || c0 === 40;
  if (!startsClean) {
    s = s.replace(LEADING_DECOR, "").trim();
    if (!s) return null;
  }

  const len = s.length;
  if (len > 4 && (s.charCodeAt(len - 4) === 46 || (len > 5 && s.charCodeAt(len - 5) === 46) || s.charCodeAt(len - 3) === 46)) {
    s = s.replace(VIDEO_EXT, "").trim();
  }
  if (s.length > 0 && (s.charCodeAt(0) === 91 || s.charCodeAt(0) === 40 || s.charCodeAt(0) === 0x3010)) {
    s = stripLeadingTags(s);
  }

  const wanted = opts.wantedWords;
  let cut = findCut(s, PRIMARY_CUT_RE, true, wanted, s.length);
  if (cut === 0) return null;

  const head = cut < s.length ? s.slice(0, cut) : s;
  if (hasDigit(head)) {
    cut = findCut(head, opts.isSeries ? SERIES_SECONDARY_CUT_RE : YEAR_CUT_RE, false, wanted, cut);
    if (cut === 0) return null;
  }

  let prefix = cleanDisplay(cut < s.length ? s.slice(0, cut) : s);
  if (!prefix) return null;

  let sp = prefix.lastIndexOf(" ");
  while (sp > 0) {
    let start = sp + 1;
    let end = prefix.length;
    const fc = prefix.charCodeAt(start);
    if (fc === 40 || fc === 91) start++;
    const lc = prefix.charCodeAt(end - 1);
    if (lc === 41 || lc === 93) end--;
    const tLen = end - start;
    if (tLen === 2 || tLen === 4) {
      const tail = prefix.slice(start, end).toLowerCase();
      if (((tLen === 4 && YEAR_RE.test(tail)) || (tLen === 2 && COUNTRY_TAGS.has(tail))) && !wanted?.has(tail)) {
        prefix = cleanDisplay(prefix.slice(0, sp));
        sp = prefix.lastIndexOf(" ");
        continue;
      }
    }
    break;
  }
  if (!prefix || !hasTitleToken(prefix)) return null;
  if ((NUMERIC_ONLY_RE.test(prefix) || !HAS_LETTER_RE.test(prefix)) && !wanted?.has(prefix.toLowerCase())) return null;
  return prefix;
}

export function extractTitlePrefix(raw: string, opts: ExtractOptions = {}): string | null {
  const s = raw.trim();
  if (!s) return null;
  if ((s.includes("/") || s.includes("\\")) && !s.includes(" / ")) {
    const segs = s.split(PATH_SPLIT_RE);
    for (let i = segs.length - 1; i >= 0; i--) {
      if (!segs[i]) continue;
      const hit = extractSegmentPrefix(segs[i], opts);
      if (hit) return hit;
    }
    return null;
  }
  return extractSegmentPrefix(s, opts);
}

function splitBilingual(line: string, opts: ExtractOptions): string[] {
  if (!line.includes(" / ") && !line.includes(" | ")) {
    const single = extractTitlePrefix(line, opts);
    return single ? [single] : [];
  }
  const segs = line.split(BILINGUAL_SPLIT_RE);
  const out: string[] = [];
  for (let i = 0; i < segs.length; i++) {
    const cand = extractTitlePrefix(segs[i], opts);
    if (cand) out.push(cand);
  }
  return out;
}

function streamRowCandidates(stream: Stream, opts: ExtractOptions): string[] {
  const fromRows: string[] = [];
  for (let f = 0; f < 2; f++) {
    const field = f === 0 ? stream.title : stream.description;
    if (!field) continue;
    const rawLines = field.split(LINE_SPLIT_RE);
    let keptLines = 0;
    for (let i = 0; i < rawLines.length && keptLines < 2; i++) {
      const line = rawLines[i].trim();
      if (!line) continue;
      keptLines++;
      if (line.charCodeAt(0) > 127 && STAT_LINE_RE.test(line)) continue;
      const cands = splitBilingual(line, opts);
      for (let j = 0; j < cands.length; j++) {
        if (!fromRows.includes(cands[j])) fromRows.push(cands[j]);
      }
    }
  }
  return fromRows;
}

interface WantedVariant {
  all: string[];
  allJoined: string;
  content: string[];
  contentSet: Set<string>;
  joined: string;
  acronyms: Set<string>;
  sequels: string[];
  script: ScriptKind;
}

function buildVariant(name: string): WantedVariant | null {
  const ascii = isAscii(name);
  const all = tokenize(name, ascii);
  if (!all.length) return null;
  const content = contentTokens(all);
  const acronyms = new Set<string>();
  if (all.length >= 2) {
    let a1 = "";
    for (let i = 0; i < all.length; i++) a1 += all[i][0];
    if (a1.length >= 2) acronyms.add(a1);
  }
  if (content.length >= 2) {
    let a2 = "";
    for (let i = 0; i < content.length; i++) a2 += content[i][0];
    if (a2.length >= 2) acronyms.add(a2);
  }
  const sequels: string[] = [];
  for (let i = 0; i < all.length; i++) {
    if (SEQUEL_TOKENS.has(all[i]) && !sequels.includes(all[i])) sequels.push(all[i]);
  }
  return {
    all,
    allJoined: all.join(""),
    content,
    contentSet: new Set(content),
    joined: content.join(""),
    acronyms,
    sequels,
    script: scriptOf(name, ascii),
  };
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
    for (let i = 0; i < v.all.length; i++) wantedWords.add(v.all[i]);
    scripts.add(v.script);
  };
  for (const name of names) {
    add(name);
    const stripped = name.replace(PAREN_TAIL_RE, "").trim();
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

interface CandidateEval {
  kind: MatchKind;
  key: string | null;
}

function compareCandidate(
  cand: string,
  variants: WantedVariant[],
  wantedScripts: Set<ScriptKind>,
  episodeWords: Set<string>,
  isSeries = false,
): CandidateEval {
  const ascii = isAscii(cand);
  const fileAll = tokenize(cand, ascii);
  if (!fileAll.length) return { kind: "unknown", key: null };
  const fileScript = scriptOf(cand, ascii);

  if (fileScript !== "neutral" && !wantedScripts.has("neutral") && !wantedScripts.has(fileScript)) {
    return { kind: "unknown", key: null };
  }

  const fileContent = contentTokens(fileAll);
  const fileJoined = fileContent.join("");
  const fileAllJoined = fileContent === fileAll ? fileJoined : fileAll.join("");
  let fileAllSet: Set<string> | undefined;
  let sawSpinoff = false;
  for (let vi = 0; vi < variants.length; vi++) {
    const w = variants[vi];
    if (fileScript !== "neutral" && w.script !== "neutral" && fileScript !== w.script) continue;
    if (fileJoined === w.joined || fileAllJoined === w.allJoined) return { kind: "match", key: null };
    if (fileAll.length === 1 && w.acronyms.has(fileAll[0])) return { kind: "match", key: null };

    let missingSequel = false;
    if (w.sequels.length > 0) {
      fileAllSet ??= new Set(fileAll);
      for (let si = 0; si < w.sequels.length; si++) {
        if (!fileAllSet.has(w.sequels[si])) { missingSequel = true; break; }
      }
    }

    if (!missingSequel && fileContent.length > w.content.length) {
      let prefixOk = true;
      for (let i = 0; i < w.content.length; i++) {
        if (fileContent[i] !== w.content[i]) { prefixOk = false; break; }
      }
      if (prefixOk) {
        if (episodeWords.size > 0 || isSeries) {
          let allAllowed = true;
          for (let i = w.content.length; i < fileContent.length; i++) {
            const tok = fileContent[i];
            if (!episodeWords.has(tok) && !(isSeries && SEASON_QUALIFIER_WORDS.has(tok))) { allAllowed = false; break; }
          }
          if (allAllowed) return { kind: "match", key: null };
        }
        sawSpinoff = true;
        continue;
      }
    }

    if (!missingSequel && w.content.length >= 2) {
      const wSet = w.contentSet;
      let shared = 0;
      for (let i = 0; i < fileContent.length; i++) if (wSet.has(fileContent[i])) shared++;
      const extraInFile = fileContent.length - shared;
      const union = wSet.size + extraInFile;
      if (shared >= 2 && shared / union >= 0.5) return { kind: "match", key: null };
      if (w.content.length >= 3 && shared / w.content.length >= 0.67 && extraInFile <= 1) return { kind: "match", key: null };
    }
  }

  return { kind: sawSpinoff ? "spinoff" : "mismatch", key: fileContent.join(" ") };
}

interface DecidedResult {
  kind: MatchKind;
  display: string | null;
  key: string | null;
}

const TITLE_MATCH_CACHE_MAX = 512;
const WANTED_CACHE_MAX = 32;
const titleMatchLru = new Map<string, DecidedResult | null>();
const wantedLru = new Map<string, { variants: WantedVariant[]; wantedWords: Set<string>; scripts: Set<ScriptKind>; episodeWords: Set<string> }>();

function lruGet<V>(map: Map<string, V>, key: string): V | undefined {
  const val = map.get(key);
  if (val !== undefined) {
    map.delete(key);
    map.set(key, val);
  }
  return val;
}

function lruSet<V>(map: Map<string, V>, key: string, val: V, max: number) {
  if (map.has(key)) map.delete(key);
  else if (map.size >= max) {
    const oldest = map.keys().next().value;
    if (oldest !== undefined) map.delete(oldest);
  }
  map.set(key, val);
}

/** Testing helper: clear the cross-snapshot titleMatch LRU caches. */
export function clearTitleMatchCache() {
  titleMatchLru.clear();
  wantedLru.clear();
}

export function findWrongTitles(streams: readonly RankedStream[], wanted?: WantedTitle | null): Map<RankedStream, string> {
  const out = new Map<RankedStream, string>();
  if (!wanted?.names.length || !streams.length) return out;
  const wantedKey = `${wanted.isSeries ? "1" : "0"}\u0001${wanted.names.join("\u0002")}\u0001${wanted.episodeTitle ?? ""}`;
  let expanded = lruGet(wantedLru, wantedKey);
  if (!expanded) {
    const exp = expandWanted(wanted.names);
    const episodeWords = new Set(wanted.episodeTitle ? contentTokens(tokenize(wanted.episodeTitle)) : []);
    expanded = { ...exp, episodeWords };
    lruSet(wantedLru, wantedKey, expanded, WANTED_CACHE_MAX);
  }
  const { variants, wantedWords, scripts, episodeWords } = expanded;
  if (!variants.length) return out;

  const opts: ExtractOptions = { isSeries: wanted.isSeries, wantedWords };

  interface Classified {
    stream: RankedStream;
    kind: MatchKind;
    display: string | null;
    key: string | null;
  }

  const candCache = new Map<string, CandidateEval>();
  const evalCand = (c: string): CandidateEval => {
    let hit = candCache.get(c);
    if (!hit) {
      hit = compareCandidate(c, variants, scripts, episodeWords, !!wanted.isSeries);
      candCache.set(c, hit);
    }
    return hit;
  };

  const decidePool = (cands: string[]): DecidedResult | null => {
    let spinoffDisplay: string | null = null;
    let spinoffKey: string | null = null;
    let mismatchDisplay: string | null = null;
    let mismatchKey: string | null = null;
    let decided = false;
    for (let i = 0; i < cands.length; i++) {
      const cand = cands[i];
      const ev = evalCand(cand);
      if (ev.kind === "match") return { kind: "match", display: null, key: null };
      if (ev.kind === "spinoff") {
        decided = true;
        if (spinoffDisplay === null) { spinoffDisplay = cand; spinoffKey = ev.key; }
      } else if (ev.kind === "mismatch") {
        decided = true;
        if (mismatchDisplay === null) { mismatchDisplay = cand; mismatchKey = ev.key; }
      }
    }
    if (!decided) return null;
    if (spinoffDisplay !== null) return { kind: "spinoff", display: spinoffDisplay, key: spinoffKey };
    return { kind: "mismatch", display: mismatchDisplay, key: mismatchKey };
  };

  const n = streams.length;
  const classified: Classified[] = new Array(n);
  let matchCount = 0;
  let mismatchCounts: Map<string, number> | undefined;
  let mismatchFansub: Map<string, boolean> | undefined;

  for (let i = 0; i < n; i++) {
    const stream = streams[i];
    const rawFile = typeof stream.stream.behaviorHints?.filename === "string" ? stream.stream.behaviorHints.filename.trim() : "";

    let res: DecidedResult | null = null;
    if (rawFile) {
      const fKey = `f\u0000${wantedKey}\u0000${rawFile}`;
      if (titleMatchLru.has(fKey)) {
        res = lruGet(titleMatchLru, fKey) ?? null;
      } else {
        const fromFile = splitBilingual(rawFile, opts);
        res = fromFile.length ? decidePool(fromFile) : null;
        lruSet(titleMatchLru, fKey, res, TITLE_MATCH_CACHE_MAX);
      }
    }

    if (res === null) {
      const sTitle = stream.stream.title ?? "";
      const sDesc = stream.stream.description ?? "";
      if (sTitle || sDesc) {
        const rKey = `r\u0000${wantedKey}\u0000${sTitle}\u0000${sDesc}`;
        if (titleMatchLru.has(rKey)) {
          res = lruGet(titleMatchLru, rKey) ?? null;
        } else {
          const fromRows = streamRowCandidates(stream.stream, opts);
          res = fromRows.length ? decidePool(fromRows) : null;
          lruSet(titleMatchLru, rKey, res, TITLE_MATCH_CACHE_MAX);
        }
      }
    }

    const kind: MatchKind = res ? res.kind : "unknown";
    const display = res ? res.display : null;
    const key = res ? res.key : null;
    classified[i] = { stream, kind, display, key };

    if (kind === "match") {
      if (!stream.otherEpisode) matchCount++;
    } else if (kind !== "unknown") {
      if (kind === "mismatch" && key) {
        mismatchCounts ??= new Map();
        mismatchCounts.set(key, (mismatchCounts.get(key) ?? 0) + 1);
        const sample = rawFile || stream.stream.title || stream.stream.description || "";
        if (FANSUB_CUE_RE.test(sample.trim())) {
          mismatchFansub ??= new Map();
          mismatchFansub.set(key, true);
        }
      }
    }
  }

  if (matchCount === 0) return out;
  const nonEnglishOriginal = !!wanted.originalLanguage && !wanted.originalLanguage.toLowerCase().startsWith("en");
  const nonEnglishOrAnime = nonEnglishOriginal || scripts.has("other") || !!wanted.isAnime;
  const unknownOriginalLang = !wanted.originalLanguage;

  for (let i = 0; i < n; i++) {
    const c = classified[i];
    if (!c.display) continue;
    if (c.kind === "spinoff") {
      out.set(c.stream, c.display);
    } else if (c.kind === "mismatch") {
      const count = c.key && mismatchCounts ? (mismatchCounts.get(c.key) ?? 0) : 0;
      if (nonEnglishOrAnime && count >= 2) continue;
      if (unknownOriginalLang && count >= 2 && c.key && mismatchFansub?.get(c.key)) continue;
      out.set(c.stream, c.display);
    }
  }
  return out;
}
