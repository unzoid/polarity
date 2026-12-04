import type { ContentType, MetaPreview } from "../types";

export type SearchChipKind = "genre" | "type" | "decade" | "rating" | "runtime";
export interface SearchFilterChip {
  id: string; kind: SearchChipKind; label: string; matched: string;
  genre?: string; mediaType?: ContentType | "anime"; yearRange?: [number, number]; minRating?: number; maxRuntimeMins?: number;
}
export interface ParsedSmartQuery {
  raw: string; textQuery: string; chips: SearchFilterChip[]; genres: string[];
  mediaType?: ContentType | "anime"; yearRange?: [number, number]; minRating?: number; maxRuntimeMins?: number;
}

const GENRE_AKAS: readonly [RegExp, readonly string[]][] = [
  [/\brom-?coms?\b/i, ["Romance", "Comedy"]], [/\bsci-?fi\b|\bscience\s+fiction\b/i, ["Sci-Fi"]],
  [/\bdocs?\b|\bdocumentar(?:y|ies)\b/i, ["Documentary"]], [/\bthrillers?\b|\bsuspense\b/i, ["Thriller"]],
  [/\bhorrors?\b|\bscary\b|\bspooky\b/i, ["Horror"]], [/\bcomed(?:y|ies)\b|\bfunny\b/i, ["Comedy"]],
  [/\baction\b/i, ["Action"]], [/\bdramas?\b/i, ["Drama"]], [/\bromance\b|\bromantic\b/i, ["Romance"]],
  [/\bmyster(?:y|ies)\b|\bwhodunit\b/i, ["Mystery"]], [/\bfantasy\b/i, ["Fantasy"]],
  [/\bcrime\b|\bnoir\b|\bheist\b/i, ["Crime"]], [/\banimated\b|\banimation\b/i, ["Animation"]],
  [/\badventure\b/i, ["Adventure"]], [/\bwesterns?\b/i, ["Western"]],
];
const TYPE_PATTERNS: readonly [RegExp, ContentType | "anime", string][] = [
  [/\banime\b/i, "anime", "Anime"],
  [/\b(movies?|films?)\b/i, "movie", "Movies"],
  [/\b(series|shows?|tv\s+shows?|miniseries)\b/i, "series", "Series"],
];
const DECADE_RE = /\b(19[5-9]0|20[0-2]0)['’]?s\b|(?:['’]|\b)([5-9]0)['’]?s\b/i;
const RATING_RE = /\b([5-9](?:\.\d)?)\s*\+|\b(?:rated|rating)\s*(?:>=?|above|over)?\s*([5-9](?:\.\d)?)\b|\bhigh(?:ly)?[\s-]rated\b/i;
const RUNTIME_RE = /\b(?:under|<|<=|max|less\s+than)\s*(\d{2,3})\s*(?:m|min|mins|minutes)\b|\b(quick|short)\s+(?:watch|watches|movie|movies|film|films)\b/i;
const NEG_BEFORE_RE = /\b(?:not|no|without|avoid|avoiding|non)\s+$/i;

export function parseSmartQuery(raw: string): ParsedSmartQuery {
  let working = raw.trim();
  const chips: SearchFilterChip[] = [], genres: string[] = [];
  let mediaType: ContentType | "anime" | undefined, yearRange: [number, number] | undefined, minRating: number | undefined, maxRuntimeMins: number | undefined;
  const strip = (m: RegExpMatchArray) => { if (m.index != null) working = `${working.slice(0, m.index)} ${working.slice(m.index + m[0].length)}`; };

  const dec = working.match(DECADE_RE);
  if (dec) {
    const start = dec[1] ? Number(dec[1]) : 1900 + Number(dec[2]);
    yearRange = [start, start + 9];
    chips.push({ id: `decade:${start}`, kind: "decade", label: `${start}s`, matched: dec[0], yearRange });
    strip(dec);
  }
  const rat = working.match(RATING_RE);
  const ratingVal = rat && Number(rat[1] ?? rat[2] ?? "7.5");
  if (rat && Number.isFinite(ratingVal) && ratingVal! >= 5 && ratingVal! <= 9.9) {
    minRating = ratingVal!;
    chips.push({ id: `rating:${minRating}`, kind: "rating", label: `${minRating}+ rating`, matched: rat[0], minRating });
    strip(rat);
  }
  const run = working.match(RUNTIME_RE);
  const minsVal = run && (run[1] ? Number(run[1]) : 95);
  if (run && Number.isFinite(minsVal) && minsVal! >= 20 && minsVal! <= 300) {
    maxRuntimeMins = minsVal!;
    chips.push({ id: `runtime:${maxRuntimeMins}`, kind: "runtime", label: `Under ${maxRuntimeMins}m`, matched: run[0], maxRuntimeMins });
    strip(run);
  }
  if (raw.trim().split(/\s+/).length >= 2) {
    for (const [re, kindType, label] of TYPE_PATTERNS) {
      const m = working.match(re);
      if (!m) continue;
      mediaType = kindType;
      chips.push({ id: `type:${kindType}`, kind: "type", label, matched: m[0], mediaType });
      strip(m);
      break;
    }
  }
  for (const [re, mapped] of GENRE_AKAS) {
    const m = working.match(re);
    if (!m || NEG_BEFORE_RE.test(working.slice(0, m.index ?? 0))) continue;
    for (const g of mapped) {
      if (!genres.includes(g)) { genres.push(g); chips.push({ id: `genre:${g.toLowerCase()}`, kind: "genre", label: g, matched: m[0], genre: g }); }
    }
    strip(m);
  }
  return { raw: raw.trim(), textQuery: working.replace(/\s+/g, " ").trim(), chips, genres, mediaType, yearRange, minRating, maxRuntimeMins };
}

const SERIES_GENRE_TWINS: Record<string, string> = { "sci-fi": "fantasy", fantasy: "sci-fi", action: "adventure", adventure: "action" };
const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();

export function looksLikeTitle(raw: string, items: readonly MetaPreview[] | undefined): boolean {
  if (!parseSmartQuery(raw).chips.some((c) => c.kind === "genre" || c.kind === "type")) return false;
  const words = fold(raw).split(/\s+/).filter((w) => w.length > 1);
  return words.length >= 2 && !!items?.length && items.slice(0, 5).some((item) => { const n = fold(item.name); return words.every((w) => n.includes(w)); });
}

export function chipMatchesItem(item: MetaPreview, chip: SearchFilterChip): boolean {
  if (chip.kind === "type") return chip.mediaType === "anime" || item.type === chip.mediaType;
  if (chip.kind === "genre") {
    if (!item.genres?.length) return true;
    const want = chip.genre?.toLowerCase() ?? "", twin = item.type === "series" ? SERIES_GENRE_TWINS[want] : undefined;
    return item.genres.some((g) => g.toLowerCase() === want || g.toLowerCase() === twin);
  }
  if (chip.kind === "decade") {
    if (!chip.yearRange) return true;
    const y = Number(item.releaseInfo?.match(/\b(19\d{2}|20\d{2})\b/)?.[1]);
    return Number.isFinite(y) && y >= chip.yearRange[0] && y <= chip.yearRange[1];
  }
  if (chip.kind === "rating") {
    if (chip.minRating == null) return true;
    const r = Number.parseFloat(item.imdbRating ?? "");
    return Number.isFinite(r) && r > 0 && r >= chip.minRating;
  }
  return true;
}

export function applySmartFilters(
  items: readonly MetaPreview[] | undefined, parsed: ParsedSmartQuery, dismissed: ReadonlySet<string> = new Set(),
): MetaPreview[] | undefined {
  if (!items) return items;
  const active = parsed.chips.filter((c) => !dismissed.has(c.id));
  return active.length ? items.filter((item) => active.every((chip) => chipMatchesItem(item, chip))) : [...items];
}
