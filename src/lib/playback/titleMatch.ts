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
const BILINGUAL_SPLIT_RE = /\s+\/\s+|\s+\|\s+/;
const LINE_SPLIT_RE = /\r?\n/;
const STAT_LINE_RE = /^[👤💾🔎⚙️📹🔊⭐🏷️🌎🌍🌏]/u;
const PAREN_TAIL_RE = /\s*\([^)]*\)\s*$/;

/**
 * Fused structural + quality markers (`allowAtZero = true`) using zero-width trailing lookaheads
 * so skipping a wanted word (e.g. "web" in "Velvet.Web.1080p") never consumes the delimiter before
 * the next marker.
 */
const PRIMARY_CUT_RE = new RegExp(
  "(?:^|[\\s._\\-\\[(])(?:" +
    "s\\d{1,2}[\\s._-]?e\\d{1,4}\\b|" +
    "s\\d{1,2}\\s*[-~]\\s*s?\\d{1,2}\\b|" +
    "s\\d{1,2}(?=$|[\\s._\\-\\])])|" +
    "\\d{1,2}x\\d{2,3}\\b|" +
    "\\d{1,2}(?:st|nd|rd|th)?[\\s._-]*(?:season|temporada|saison|staffel|stagione|sezon|сезон)\\b|" +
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

/** Non-zero-position markers (years, plus series `Part N`) scanned only on the remaining prefix. */
const YEAR_CUT_RE = /(?:^|[\s._\-\[(])(?:19|20)\d{2}(?=$|[\s._\-\])])/g;
const SERIES_SECONDARY_CUT_RE = /(?:^|[\s._\-\[(])(?:(?:19|20)\d{2}(?=$|[\s._\-\])])|(?:part|pt\.?)\s*\d+\b)/gi;

function isAscii(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    if (s.charCodeAt(i) > 127) return false;
  }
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
  // Collapse dotted acronyms ("A.B.C.D." -> "ABCD", "E.F." -> "EF").
  if (out.includes(".")) {
    out = out.replace(DOTTED_ACRONYM_RE, (m, g: string) => m.replace(g, g.replace(/\./g, "")));
  }
  // Keep contractions/possessives together ("Baker's" -> "Bakers").
  if (out.includes("'") || out.includes("`") || (!ascii && out.includes("’"))) {
    out = out.replace(APOSTROPHE_RE, "");
  }
  return out.toLowerCase();
}

function tokenizeAsciiLower(s: string): string[] {
  const out: string[] = [];
  let start = -1;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    const alnum = (c >= 97 && c <= 122) || (c >= 48 && c <= 57);
    if (alnum) {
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
  if (ascii) return tokenizeAsciiLower(norm);
  return norm.match(UNI_TOKEN_RE) ?? [];
}

function contentTokens(tokens: string[]): string[] {
  let dropped = false;
  for (let i = 0; i < tokens.length; i++) {
    if (STOP_WORDS.has(tokens[i])) {
      dropped = true;
      break;
    }
  }
  if (!dropped) return tokens;
  const kept: string[] = [];
  for (let i = 0; i < tokens.length; i++) {
    if (!STOP_WORDS.has(tokens[i])) kept.push(tokens[i]);
  }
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

function hasTitleToken(s: string): boolean {
  return HAS_ASCII_ALNUM_OR_AMP.test(s) || HAS_UNI_ALNUM.test(s);
}

interface ExtractOptions {
  isSeries?: boolean;
  /** Lowercased tokens present in the wanted title so we never cut inside it (e.g. "web" in "Velvet Web", "2049" in "Harbor Runner 2049"). */
  wantedWords?: ReadonlySet<string>;
}

function findCut(s: string, re: RegExp, allowAtZero: boolean, wanted: ReadonlySet<string> | undefined, limit: number): number {
  re.lastIndex = 0;
  for (let m = re.exec(s); m; m = re.exec(s)) {
    let idx = m.index;
    if (idx < s.length && isDelimAt(s, idx)) idx++;
    if (!allowAtZero && idx === 0) continue;
    if (idx >= limit) break;
    if (wanted) {
      const token = m[0].replace(EDGE_DELIMS, "").toLowerCase();
      if (wanted.has(token)) continue;
    }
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
      if (s.charCodeAt(j) === close) {
        end = j;
        break;
      }
    }
    if (end <= start + 1) break;
    let next = end + 1;
    while (next < len && (s.charCodeAt(next) === 32 || s.charCodeAt(next) === 9)) next++;
    if (next >= len) break;
    start = next;
  }
  return start === 0 ? s : s.slice(start);
}

/** Extract the human-readable title prefix from a single release/file string, or null when none is present. */
export function extractTitlePrefix(raw: string, opts: ExtractOptions = {}): string | null {
  let s = raw.trim();
  if (!s) return null;
  const c0 = s.charCodeAt(0);
  const startsClean =
    (c0 >= 65 && c0 <= 90) || (c0 >= 97 && c0 <= 122) || (c0 >= 48 && c0 <= 57) || c0 === 91 || c0 === 40;
  if (!startsClean) {
    s = s.replace(LEADING_DECOR, "").trim();
    if (!s) return null;
  }

  // Folder path ("Season 1/Show.S01E03.mkv"): take basename; leave bilingual "A / B" intact (handled by caller).
  const slash = s.lastIndexOf("/");
  if (slash >= 0 && !s.includes(" / ")) {
    const base = s.slice(slash + 1).trim();
    if (base) s = base;
  }

  const len = s.length;
  if (len > 4 && (s.charCodeAt(len - 4) === 46 || (len > 5 && s.charCodeAt(len - 5) === 46) || s.charCodeAt(len - 3) === 46)) {
    s = s.replace(VIDEO_EXT, "").trim();
  }
  // Strip leading release-group tags ("[Group] ", "(2010) ") without emptying the string.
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

  // Strip trailing year or country disambiguators ("Show (2010)", "Silver Harbor US") when not part of the wanted title.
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
  return prefix && hasTitleToken(prefix) ? prefix : null;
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

/** Extract candidate title prefixes from title/description rows (only called when filename is absent or undecided). */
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
      // Skip metadata-only stat lines ("👤 2 💾 1.0 GB ...").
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
    for (const t of v.all) wantedWords.add(t);
    scripts.add(v.script);
  };

  for (const name of names) {
    add(name);
    // Strip parenthetical disambiguators like "Silver Harbor (US)" or "Glass Coast (2011)".
    const stripped = name.replace(PAREN_TAIL_RE, "").trim();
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

interface CandidateEval {
  kind: MatchKind;
  key: string | null;
}

function compareCandidate(
  cand: string,
  variants: WantedVariant[],
  wantedScripts: Set<ScriptKind>,
  episodeWords: Set<string>,
): CandidateEval {
  const ascii = isAscii(cand);
  const fileAll = tokenize(cand, ascii);
  if (!fileAll.length) return { kind: "unknown", key: null };
  const fileScript = scriptOf(cand, ascii);

  // Different script than every known title (e.g. Cyrillic filename vs Latin metadata): can't verify.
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

    // 1. Exact content-token match or joined alphanumeric match ("Harbor-Line" === "Harborline", "9-1-1" === "911").
    if (fileJoined === w.joined || fileAllJoined === w.allJoined) return { kind: "match", key: null };

    // 2. Acronym match ("SH" -> "Silver Harbor", "TBOH" -> "The Book of Hours").
    if (fileAll.length === 1 && w.acronyms.has(fileAll[0])) return { kind: "match", key: null };

    // 3. Sequel-number guard: if the wanted title specifies a sequel number ("Glass Coast 2")
    // that the file omits, don't let partial overlap treat the first film as a match.
    let missingSequel = false;
    if (w.sequels.length > 0) {
      fileAllSet ??= new Set(fileAll);
      for (let si = 0; si < w.sequels.length; si++) {
        if (!fileAllSet.has(w.sequels[si])) {
          missingSequel = true;
          break;
        }
      }
    }

    // 4. Prefix + extra words check: e.g. "Silver Harbor Dark Tide" vs "Silver Harbor".
    if (!missingSequel && fileContent.length > w.content.length) {
      let prefixOk = true;
      for (let i = 0; i < w.content.length; i++) {
        if (fileContent[i] !== w.content[i]) {
          prefixOk = false;
          break;
        }
      }
      if (prefixOk) {
        if (episodeWords.size > 0) {
          let allEp = true;
          for (let i = w.content.length; i < fileContent.length; i++) {
            if (!episodeWords.has(fileContent[i])) {
              allEp = false;
              break;
            }
          }
          if (allEp) return { kind: "match", key: null };
        }
        sawSpinoff = true;
        continue;
      }
    }

    // 5. High token overlap (handles minor word differences/omissions in long titles).
    if (!missingSequel && w.content.length >= 2) {
      const wSet = w.contentSet;
      let shared = 0;
      for (let i = 0; i < fileContent.length; i++) {
        if (wSet.has(fileContent[i])) shared++;
      }
      const extraInFile = fileContent.length - shared;
      // Require strong Jaccard similarity so 2-word near-collisions ("Quiet Doctor" vs "Quiet Harbor", Jaccard 1/3) don't pass.
      const union = wSet.size + extraInFile;
      if (shared >= 2 && shared / union >= 0.5) return { kind: "match", key: null };
      if (w.content.length >= 3 && shared / w.content.length >= 0.67 && extraInFile <= 1) return { kind: "match", key: null };
    }
  }

  return { kind: sawSpinoff ? "spinoff" : "mismatch", key: fileContent.join(" ") };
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

  // Deduplicate repeated filenames and extracted title prefixes within this call.
  const candCache = new Map<string, CandidateEval>();
  const evalCand = (c: string): CandidateEval => {
    let hit = candCache.get(c);
    if (!hit) {
      hit = compareCandidate(c, variants, scripts, episodeWords);
      candCache.set(c, hit);
    }
    return hit;
  };

  interface DecidedResult {
    kind: MatchKind;
    display: string | null;
    key: string | null;
  }
  const fileResultCache = new Map<string, DecidedResult | null>();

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
        if (spinoffDisplay === null) {
          spinoffDisplay = cand;
          spinoffKey = ev.key;
        }
      } else if (ev.kind === "mismatch") {
        decided = true;
        if (mismatchDisplay === null) {
          mismatchDisplay = cand;
          mismatchKey = ev.key;
        }
      }
    }
    if (!decided) return null;
    if (spinoffDisplay !== null) return { kind: "spinoff", display: spinoffDisplay, key: spinoffKey };
    return { kind: "mismatch", display: mismatchDisplay, key: mismatchKey };
  };

  const n = streams.length;
  const classified: Classified[] = new Array(n);
  let matchCount = 0;
  let titledCount = 0;
  let mismatchCounts: Map<string, number> | undefined;

  for (let i = 0; i < n; i++) {
    const stream = streams[i];
    const rawFile = typeof stream.stream.behaviorHints?.filename === "string" ? stream.stream.behaviorHints.filename.trim() : "";

    // Prefer authoritative `behaviorHints.filename`; only fall back to title/description rows when filename
    // is absent or in another script (e.g. Cyrillic filename paired with a bilingual "RU / EN" row header).
    let res: DecidedResult | null = null;
    if (rawFile) {
      const cached = fileResultCache.get(rawFile);
      if (cached !== undefined) {
        res = cached;
      } else {
        const fromFile = splitBilingual(rawFile, opts);
        res = fromFile.length ? decidePool(fromFile) : null;
        fileResultCache.set(rawFile, res);
      }
    }

    if (res === null) {
      const fromRows = streamRowCandidates(stream.stream, opts);
      res = fromRows.length ? decidePool(fromRows) : null;
    }

    const kind: MatchKind = res ? res.kind : "unknown";
    const display = res ? res.display : null;
    const key = res ? res.key : null;
    classified[i] = { stream, kind, display, key };

    if (kind === "match") {
      titledCount++;
      if (!stream.otherEpisode) matchCount++;
    } else if (kind !== "unknown") {
      titledCount++;
      if (kind === "mismatch" && key) {
        mismatchCounts ??= new Map();
        mismatchCounts.set(key, (mismatchCounts.get(key) ?? 0) + 1);
      }
    }
  }

  // Consensus safety gate: only flag wrong titles when at least one non-otherEpisode stream in this list
  // cleanly matches a known title. Prevents false positives on unmapped localized/romaji-only shows.
  if (matchCount === 0) return out;

  const nonEnglishOriginal = !!wanted.originalLanguage && !wanted.originalLanguage.toLowerCase().startsWith("en");

  for (let i = 0; i < n; i++) {
    const c = classified[i];
    if (!c.display) continue;
    if (c.kind === "spinoff") {
      out.set(c.stream, c.display);
    } else if (c.kind === "mismatch") {
      // On non-English-original titles (e.g. anime with romaji fansubs alongside English releases),
      // a large recurring cluster sharing one alternative title is usually the show's romanized title.
      const count = c.key && mismatchCounts ? (mismatchCounts.get(c.key) ?? 0) : 0;
      if (nonEnglishOriginal && count >= 3 && titledCount > 0 && count / titledCount >= 0.2) continue;
      out.set(c.stream, c.display);
    }
  }

  return out;
}
