import { useEffect, useMemo, useState, type RefObject } from "react";
import { animeItemName, animeItemToPreview, useAnimeSearchCatalog, withoutAnimeItems } from "../../lib/anime";
import { genreOf, searchMinLength, setSearchText, trendingPicks, useAddonSearches, useTrending } from "../../lib/catalog";
import { useT } from "../../lib/i18n";
import { useSearch } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import { usePref } from "../../lib/settings";
import type { AnimeItem, MetaPreview, SmartSearchItem } from "../../lib/types";
import { Img } from "../Img";

export type ResultScope = "all" | "series" | "movie" | "anime";
export type UnifiedSearchEntry = { kind: "meta"; id: string; item: MetaPreview } | { kind: "anime"; id: string; anime: AnimeItem };

export function useDebouncedValue<T>(value: T, delayMs: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => { const t = window.setTimeout(() => setDebounced(value), delayMs); return () => window.clearTimeout(t); }, [value, delayMs]);
  return debounced;
}

export function dedupeById<T extends { id: string }>(items: readonly T[]): T[] {
  const seen = new Set<string>();
  return items.filter((item) => !seen.has(item.id) && seen.add(item.id));
}

export function interleave<T>(a: readonly T[], b: readonly T[]): T[] {
  const out: T[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (i < a.length) out.push(a[i]);
    if (i < b.length) out.push(b[i]);
  }
  return out;
}

export const foldTitle = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();

export function useTrendingPicks(limit: number, requireBoth = false) {
  const { series, movies } = useTrending();
  return useMemo(() => (requireBoth && (!series || !movies) ? undefined : trendingPicks(series, movies, [], limit)), [series, movies, limit, requireBoth]);
}

export function useSearchInputFocus(active: boolean, input: RefObject<HTMLInputElement | null>) {
  useEffect(() => { active ? input.current?.focus({ preventScroll: true }) : input.current?.blur(); }, [active, input]);
}

export function smartHitToAnimeItem(hit: SmartSearchItem): AnimeItem {
  const p = hit.preview, yearMatch = p.releaseInfo?.match(/\d{4}/);
  return {
    id: p.id, type: p.type, titles: { english: p.name }, name: p.name, poster: p.poster, background: p.background,
    logo: p.logo, logos: p.logos, description: p.description, year: yearMatch ? Number(yearMatch[0]) : undefined,
    genres: p.genres, format: p.type === "movie" ? "MOVIE" : "TV",
  };
}

export function SearchClearGlyph({ stroke }: { stroke: string }) {
  return <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden><circle cx="9" cy="9" r="9" fill="currentColor" /><path d="M6 6l6 6M12 6l-6 6" stroke={stroke} strokeWidth="1.8" strokeLinecap="round" /></svg>;
}

export function SearchClearButton({ className, stroke, inputRef }: { className: string; stroke: string; inputRef: RefObject<HTMLInputElement | null> }) {
  const t = useT();
  return (
    <button type="button" className={className} aria-label={t("common.clear")} onPointerDown={(e) => e.preventDefault()} onClick={() => { setSearchText(""); inputRef.current?.focus(); }}>
      <SearchClearGlyph stroke={stroke} />
    </button>
  );
}

export function AnimeSearchPoster({ prefix, anime }: { prefix: "dk" | "ph"; anime: AnimeItem }) {
  const { navigate } = useNavigation(), animeTitles = usePref("animeTitles"), [failed, setFailed] = useState(false);
  const title = animeItemName(anime, animeTitles);
  const src = prefix === "dk" ? anime.poster ?? anime.background : anime.poster;
  useEffect(() => setFailed(false), [src]);
  return (
    <button
      type="button" className={prefix === "dk" ? "dk-poster scheme-dark" : "ph-poster"} data-origin="4" aria-label={title}
      onClick={() => navigate({ name: "detail", type: anime.type, id: anime.id, preview: animeItemToPreview(anime, animeTitles), season: anime.seasonHint })}
    >
      {!failed && src
        ? <Img src={src} fallbacks={prefix === "dk" && anime.poster && anime.background ? [anime.background] : undefined} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} />
        : <span className={`${prefix}-poster-name`}>{title}</span>}
    </button>
  );
}

export function useBasicSearch(query: string, { includeAddons = false }: { includeAddons?: boolean } = {}) {
  const animeEnabled = usePref("animeEnabled"), hasQuery = query.length >= searchMinLength(query);
  const search = useSearch(hasQuery ? query : "");
  const anime = useAnimeSearchCatalog(animeEnabled && hasQuery ? query : "");
  const fromAddons = useAddonSearches(includeAddons && hasQuery ? query : "");
  return {
    ...search, hasQuery, animeEnabled, anime, fromAddons,
    movies: withoutAnimeItems(search.data?.movies, anime.items),
    series: withoutAnimeItems(search.data?.series, anime.items),
    people: search.data?.people ?? [],
    genre: hasQuery ? genreOf(query) : undefined,
  };
}
