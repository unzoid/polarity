import { t, type TranslateFn } from "../i18n";
import { genreLabel } from "./genres";
import type {
  AnimeItem,
  HydratedMeta,
  MetaPreview,
  SmartHit,
  SmartSearchItemV2,
  SmartSignal,
} from "../types";

declare module "../types" {
  interface SmartSearchRequest {
    /** Force literal title matching (used by disambiguation without injecting quotes into the query). */
    forceLiteral?: boolean;
  }
}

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

/** D-pad friendly one-tap vibe & constraint chips for TV mode (canonical English tokens for Rust parser). */
export const TV_QUICK_CHIPS = [
  { label: "Cozy", token: "cozy" },
  { label: "90s", token: "90s" },
  { label: "Under 100m", token: "under 100m" },
  { label: "Not scary", token: "not scary" },
  { label: "Top rated", token: "top rated" },
  { label: "Anime", token: "anime" },
  { label: "Movies", token: "movies" },
] as const;

export function tvQuickChips(translate: TranslateFn = t): readonly { label: string; token: string }[] {
  return [
    { label: translate("browse.search.chipCozy"), token: "cozy" },
    { label: translate("browse.search.chip90s"), token: "90s" },
    { label: translate("browse.search.chipUnder100m"), token: "under 100m" },
    { label: translate("browse.search.chipNotScary"), token: "not scary" },
    { label: translate("browse.search.chipTopRated"), token: "top rated" },
    { label: translate("nav.anime"), token: "anime" },
    { label: translate("nav.movies"), token: "movies" },
  ];
}

export interface QuickRefiner {
  id: string;
  label: string;
  /** Token appended to the query when clicked. */
  append: string;
  /** Hide this refiner if any active Rust signal matches this predicate. */
  isActive: (signals: readonly SmartSignal[]) => boolean;
}

function allRefiners(translate: TranslateFn): readonly QuickRefiner[] {
  return [
    {
      id: "ref:under100",
      label: translate("browse.search.refineUnder100m"),
      append: "under 100m",
      isActive: (sigs) => sigs.some((s) => s.kind === "runtime"),
    },
    {
      id: "ref:notscary",
      label: translate("browse.search.refineNotScary"),
      append: "not scary",
      isActive: (sigs) => sigs.some((s) => s.id === "exclude:scary" || s.id === "tone:scary" || s.id === "genre:horror"),
    },
    {
      id: "ref:movies",
      label: translate("browse.search.refineMoviesOnly"),
      append: "movies",
      isActive: (sigs) => sigs.some((s) => s.kind === "media"),
    },
    {
      id: "ref:toprated",
      label: translate("browse.search.refineTopRated"),
      append: "top rated",
      isActive: (sigs) => sigs.some((s) => s.kind === "quality"),
    },
    {
      id: "ref:anime",
      label: translate("browse.search.refineAnime"),
      append: "anime",
      isActive: (sigs) => sigs.some((s) => s.kind === "media"),
    },
  ];
}

/** Contextual 1-tap refinement pills that steer semantic results without overlapping existing signals. */
export function quickRefinersFor(signals: readonly SmartSignal[], allowAnime: boolean, translate: TranslateFn = t): QuickRefiner[] {
  return allRefiners(translate).filter((r) => {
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
export function formatHitSubtitle(hit: SmartHit, hydrated?: HydratedMeta, translate: TranslateFn = t): string {
  const parts: string[] = [];
  if (hit.year > 0) parts.push(String(hit.year));
  const mins = hydrated?.runtime ?? (hit.runtime > 0 ? hit.runtime : undefined);
  if (mins && mins > 0) parts.push(`${mins}m`);
  const rating = hydrated?.imdbRating;
  if (rating) parts.push(`★ ${rating}`);
  else if (hit.genres.length && parts.length < 2) parts.push(genreLabel(hit.genres[0], translate));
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

/** Returns true when a query is explicitly wrapped in matching quotes (`"Dune"`). */
export function hasWrappingQuotes(query: string): boolean {
  const t = query.trim();
  return t.length >= 3 && ((t.startsWith('"') && t.endsWith('"')) || (t.startsWith("'") && t.endsWith("'")));
}

/** Strips matching outer quotation marks (`"Dune"` -> `Dune`) before live catalog/anime searches. */
export function stripWrappingQuotes(query: string): string {
  const t = query.trim();
  return hasWrappingQuotes(t) ? t.slice(1, -1).trim() : t;
}

const CANONICAL_NUM_TOKENS: Record<string, string> = {
  pt: "part",
  two: "2",
  ii: "2",
  three: "3",
  iii: "3",
  four: "4",
  iv: "4",
};

/** Normalizes diacritics (NFKD), glues apostrophes (`Don't` -> `dont`, `Schindler's` -> `schindlers`), and folds punctuation. */
export function foldSearchTitle(s: string): string {
  return s
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/['’`]/g, "")
    .replace(/&/g, " and ")
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

function foldWithoutPossessive(s: string): string {
  return s
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/([a-z0-9])['’`]s\b/g, "$1")
    .replace(/['’`]/g, "")
    .replace(/&/g, " and ")
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

function stripLeadingArticle(s: string): string {
  return s.replace(/^(?:the|a|an)\s+/, "");
}

function canonicalTitleTokens(folded: string): string[] {
  if (!folded) return [];
  return folded.split(" ").map((tok) => CANONICAL_NUM_TOKENS[tok] ?? tok);
}

function pairMatchTier(nt: string, nq: string): 0 | 1 | 2 | 3 {
  if (!nq || !nt) return 3;

  const cq = canonicalTitleTokens(nq).join(" ");
  const ct = canonicalTitleTokens(nt).join(" ");
  const qHasArticle = /^(?:the|a|an)\s+/.test(nq);
  const ntNoArt = stripLeadingArticle(nt);
  const ctNoArt = stripLeadingArticle(ct);

  if (nt === nq || ct === cq || (!qHasArticle && (ntNoArt === nq || ctNoArt === cq))) {
    return 0;
  }

  if (
    nt.startsWith(`${nq} `) ||
    ct.startsWith(`${cq} `) ||
    (!qHasArticle && (ntNoArt.startsWith(`${nq} `) || ctNoArt.startsWith(`${cq} `)))
  ) {
    return 1;
  }

  if (` ${nt} `.includes(` ${nq} `) || ` ${ct} `.includes(` ${cq} `)) {
    return 2;
  }

  const qTokens = canonicalTitleTokens(nq);
  if (qTokens.length >= 2) {
    const tSet = new Set(canonicalTitleTokens(nt));
    if (qTokens.every((w) => tSet.has(w))) return 2;
  }

  return 3;
}

/**
 * Ranks how closely a candidate title matches a literal search query:
 * - `0`: exact normalized title match (including NFKD diacritics, apostrophes/possessives, leading `the`/`a`/`an`, and `2`↔`two`/`ii`/`pt`↔`part`)
 * - `1`: word-boundary prefix / franchise subtitle match (`"Dune: Part Two"`, `"Dune: Prophecy"`)
 * - `2`: whole-phrase or all-query-token title match (`"Frank Herbert's Dune"`, `"Children of Dune"`)
 * - `3`: non-lexical / weak match
 */
export function titleMatchTier(title: string, query: string): 0 | 1 | 2 | 3 {
  const cleanQ = stripWrappingQuotes(query);
  const nq = foldSearchTitle(cleanQ);
  const nt = foldSearchTitle(title);
  let best = pairMatchTier(nt, nq);
  if (best === 0) return 0;

  const nqNoPoss = foldWithoutPossessive(cleanQ);
  const ntNoPoss = foldWithoutPossessive(title);
  if (nqNoPoss !== nq || ntNoPoss !== nt) {
    const alt = pairMatchTier(ntNoPoss, nqNoPoss);
    if (alt < best) best = alt;
  }
  return best;
}

/** Returns true when a Phase A `SmartHit` is a direct title or franchise match rather than a "Similar vibe" neighbor. */
export function isTitleOrFranchiseSmartHit(hit: SmartHit, query: string): boolean {
  if (hit.exactTitle) return true;
  if (hit.matchReasons.some((r) => /exact|typo|franchise|related/i.test(r))) return true;
  return titleMatchTier(hit.title, query) <= 2;
}
