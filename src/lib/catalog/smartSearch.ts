import type {
  AnimeItem,
  HydratedMeta,
  MetaPreview,
  SmartHit,
  SmartSearchItemV2,
  SmartSignal,
} from "../types";

/**
 * Smart Search v2 frontend helpers.
 *
 * Intent parsing, signal extraction, hard/soft filtering, negation, entity recognition, and
 * constraint relaxation live exclusively in Rust (`crates/index/src/smart_search`). The frontend
 * never runs duplicate regex parsers — Rust `signals` are the single source of truth.
 */

export const VIBE_PROMPTS = [
  "comforting christmas movie",
  "cozy anime without fighting",
  "slow burn korean revenge thriller",
  "like inception but funnier",
  "a24 slow burn horror",
  "fun sci-fi movie not depressing",
] as const;

/** D-pad friendly one-tap vibe & constraint chips for TV mode. */
export const TV_QUICK_CHIPS = [
  { label: "Cozy", token: "cozy" },
  { label: "90s", token: "90s" },
  { label: "Under 100m", token: "under 100m" },
  { label: "Not scary", token: "not scary" },
  { label: "Top rated", token: "top rated" },
  { label: "Anime", token: "anime" },
  { label: "Movies", token: "movies" },
] as const;

export interface QuickRefiner {
  id: string;
  label: string;
  /** Token appended to the query when clicked. */
  append: string;
  /** Hide this refiner if any active Rust signal matches this predicate. */
  isActive: (signals: readonly SmartSignal[]) => boolean;
}

const ALL_REFINERS: readonly QuickRefiner[] = [
  {
    id: "ref:under100",
    label: "+ Under 100m",
    append: "under 100m",
    isActive: (sigs) => sigs.some((s) => s.kind === "runtime"),
  },
  {
    id: "ref:notscary",
    label: "+ Not scary",
    append: "not scary",
    isActive: (sigs) => sigs.some((s) => s.id === "exclude:scary" || s.id === "tone:scary" || s.id === "genre:horror"),
  },
  {
    id: "ref:movies",
    label: "+ Movies only",
    append: "movies",
    isActive: (sigs) => sigs.some((s) => s.kind === "media"),
  },
  {
    id: "ref:toprated",
    label: "+ Top rated",
    append: "top rated",
    isActive: (sigs) => sigs.some((s) => s.kind === "quality"),
  },
  {
    id: "ref:anime",
    label: "+ Anime",
    append: "anime",
    isActive: (sigs) => sigs.some((s) => s.kind === "media"),
  },
];

/** Contextual 1-tap refinement pills that steer semantic results without overlapping existing signals. */
export function quickRefinersFor(signals: readonly SmartSignal[], allowAnime: boolean): QuickRefiner[] {
  return ALL_REFINERS.filter((r) => {
    if (r.id === "ref:anime" && !allowAnime) return false;
    return !r.isActive(signals);
  }).slice(0, 4);
}

/**
 * Maps a profile's numeric age viewing limit (`LIMIT_STEPS`: 6, 9, 12, 14, 16) to the `PSRC v2`
 * `cert_bucket` ceiling (`1=G, 2=PG, 3=PG-13, 4=R, 5=NC-17`), matching `ageRating.ts::AGES`.
 */
export function viewingLimitToCertMax(limit: number | null): number | undefined {
  if (limit === null) return undefined;
  if (limit < 8) return 1; // G / TV-Y / TV-G
  if (limit < 13) return 2; // PG / TV-Y7 / TV-PG
  if (limit < 17) return 3; // PG-13 / TV-14
  if (limit < 18) return 4; // R / TV-MA
  return 5;
}

/** Merges Phase B `HydratedMeta` into a Phase A `MetaPreview` strictly in-place without dropping fallbacks. */
export function applyHydration(preview: MetaPreview, hydrated: HydratedMeta | undefined): MetaPreview {
  if (!hydrated) return preview;
  return {
    ...preview,
    poster: hydrated.poster || preview.poster,
    background: hydrated.background || preview.background,
    logo: hydrated.logo || preview.logo,
    imdbRating: hydrated.imdbRating || preview.imdbRating,
    certification: hydrated.certification || preview.certification,
    description: hydrated.description || preview.description,
  };
}

/** Converts a v2 smart hit (with optional in-place hydration) into a show-first `AnimeItem`. */
export function smartHitToAnimeItem(entry: SmartSearchItemV2, hydrated?: HydratedMeta): AnimeItem {
  const p = applyHydration(entry.preview, hydrated);
  const h = entry.hit;
  const year = h.year > 0 ? h.year : undefined;
  const ratingNum = p.imdbRating ? Number.parseFloat(p.imdbRating) : undefined;
  return {
    id: p.id,
    type: h.isMovie ? "movie" : "series",
    titles: { english: h.title },
    name: h.title,
    poster: p.poster,
    background: p.background,
    logo: p.logo,
    logos: p.logos,
    description: p.description,
    year,
    score: ratingNum && Number.isFinite(ratingNum) ? ratingNum : undefined,
    genres: h.genres.length ? h.genres : p.genres,
    format: h.isMovie ? "MOVIE" : "TV",
    certification: p.certification,
    anilistId: h.anilistId ?? undefined,
  };
}

/** Formats a compact metadata line for semantic search cards: `"2003 · 120m · ★ 8.4"`. */
export function formatHitSubtitle(hit: SmartHit, hydrated?: HydratedMeta): string {
  const parts: string[] = [];
  if (hit.year > 0) parts.push(String(hit.year));
  const mins = hydrated?.runtime ?? (hit.runtime > 0 ? hit.runtime : undefined);
  if (mins && mins > 0) parts.push(`${mins}m`);
  const rating = hydrated?.imdbRating;
  if (rating) parts.push(`★ ${rating}`);
  else if (hit.genres.length && parts.length < 2) parts.push(hit.genres[0]);
  return parts.join(" · ");
}

/** Picks up to 2 crisp, deduplicated "why it matched" micro-tags from `matchReasons` and `whyTags`. */
export function formatHitReasons(hit: SmartHit, max = 2): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const tag of [...hit.matchReasons, ...hit.whyTags]) {
    const clean = tag.trim();
    if (!clean) continue;
    const key = clean.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(clean);
    if (out.length >= max) break;
  }
  return out;
}

/** Appends a refinement token to a search query without duplicating an existing phrase. */
export function appendQueryToken(current: string, token: string): string {
  const base = current.trim();
  const add = token.trim();
  if (!add) return base;
  if (!base) return add;
  if (base.toLowerCase().includes(add.toLowerCase())) return base;
  return `${base} ${add}`;
}
