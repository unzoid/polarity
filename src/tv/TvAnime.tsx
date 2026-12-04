import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EmptyState } from "../components/ui/EmptyState";
import {
  ANIME_GENRES,
  SEASON_LABEL,
  animeItemToPreview,
  countdown,
  formatAnimeItemScore,
  nextSeason,
  seasonOf,
  untilAiring,
  useAnimeGenreShelf,
  useAnimeHomeCatalog,
  useAnimeToday,
  useShelfVisible,
} from "../lib/anime";
import type { Shape } from "../lib/catalog";
import { useMatureContent } from "../lib/catalog";
import { call } from "../lib/platform/bridge";
import { useNavigation } from "../lib/router";
import { usePref } from "../lib/settings";
import type { AnimeItem, AnimeSeasonMapping } from "../lib/types";
import { TvBrowse, TvCard, TvRail, TvSkeletonRail, type RailRow } from "./TvRails";
import { useStage } from "./TvStage";

const NO_SOURCE = "Not available from your sources yet";

const todayChip = (a: AnimeItem) =>
  a.airing ? new Date(a.airing.airingAt * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) : "Today";

/**
 * Show-first Anime on the 10-foot screen: powered by the Rust backend (zero per-card AniList calls).
 * Every card already carries its canonical show id, 16:9 fanart, logo, and optional season hint.
 */
export function TvAnime() {
  const { data, isError } = useAnimeHomeCatalog();
  const visible = useShelfVisible();
  const todayOn = visible("today");
  const today = useAnimeToday(todayOn);
  const now = useMemo(() => seasonOf(), []);
  const next = useMemo(() => nextSeason(now), [now]);

  const showSeason = visible("season");
  const showTrending = visible("trending");
  const showToday = todayOn && !today.isError;
  const showUpcoming = visible("upcoming");
  const showTop = visible("top");
  const showPopular = visible("popular");
  const showMovies = visible("movies");
  const showGenres = visible("genres");

  const seasonRow = useMemo<RailRow | null>(
    () => (showSeason ? { key: "season", render: () => <TvAnimeRail title={`Airing This ${SEASON_LABEL[now.season]}`} items={data?.season} shape="poster" /> } : null),
    [showSeason, now.season, data?.season],
  );
  const trendingRow = useMemo<RailRow | null>(
    () => (showTrending ? { key: "trending", render: () => <TvAnimeRail title="Trending Now" items={data?.trending} shape="poster" /> } : null),
    [showTrending, data?.trending],
  );
  const todayRow = useMemo<RailRow | null>(
    () => (showToday ? { key: "today", render: () => <TvAnimeRail title="Airing Today" shape="landscape" items={today.data} chip={todayChip} /> } : null),
    [showToday, today.data],
  );
  const upcomingRow = useMemo<RailRow | null>(
    () => (showUpcoming ? { key: "upcoming", render: () => <TvAnimeRail title={`Coming in ${SEASON_LABEL[next.season]} ${next.year}`} items={data?.upcoming} shape="poster" /> } : null),
    [showUpcoming, next.season, next.year, data?.upcoming],
  );
  const topRow = useMemo<RailRow | null>(
    () => (showTop ? { key: "top", render: () => <TvAnimeRail title="Highest Rated" items={data?.top} shape="landscape" /> } : null),
    [showTop, data?.top],
  );
  const popularRow = useMemo<RailRow | null>(
    () => (showPopular ? { key: "popular", render: () => <TvAnimeRail title="Most Popular" items={data?.popular} shape="poster" /> } : null),
    [showPopular, data?.popular],
  );
  const moviesRow = useMemo<RailRow | null>(
    () => (showMovies ? { key: "movies", render: () => <TvAnimeRail title="Movies" items={data?.movies} shape="landscape" /> } : null),
    [showMovies, data?.movies],
  );
  const genreRows = useMemo<RailRow[]>(
    () =>
      showGenres
        ? ANIME_GENRES.map((g, i) => ({
            key: `genre/${g}`,
            render: (near: boolean) => <TvGenreRail genre={g} near={near} shape={i % 3 === 0 ? "landscape" : "poster"} />,
          }))
        : [],
    [showGenres],
  );
  const rows = useMemo<RailRow[]>(
    () => [seasonRow, trendingRow, todayRow, upcomingRow, topRow, popularRow, moviesRow, ...genreRows].filter((r): r is RailRow => r !== null),
    [seasonRow, trendingRow, todayRow, upcomingRow, topRow, popularRow, moviesRow, genreRows],
  );

  if (isError && !data) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">Anime</h1>
        <EmptyState variant="tv">Couldn't load anime right now. Check your connection and try again.</EmptyState>
      </div>
    );
  }

  if (!rows.length) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">Anime</h1>
        <EmptyState variant="tv">Every shelf is turned off in Settings.</EmptyState>
      </div>
    );
  }
  return <TvBrowse rows={rows} />;
}

const TvGenreRail = memo(function TvGenreRail({ genre, near, shape }: { genre: string; near: boolean; shape: Shape }) {
  const { data } = useAnimeGenreShelf(genre, near);
  if (!near && !data) return <TvSkeletonRail title={genre} shape={shape} idle />;
  return <TvAnimeRail title={genre} items={data} shape={shape} />;
});

export const TvAnimeRail = memo(function TvAnimeRail({
  title,
  items,
  shape,
  chip,
}: {
  title: string;
  items?: AnimeItem[];
  shape: Shape;
  chip?: (a: AnimeItem) => string | undefined;
}) {
  const matureContent = useMatureContent();
  const kept = useMemo(() => {
    if (!items) return undefined;
    return matureContent === "show" ? items : items.filter((a) => !a.mature);
  }, [items, matureContent]);
  if (!kept) return <TvSkeletonRail title={title} shape={shape} />;
  if (!kept.length) return null;
  return (
    <TvRail title={title}>
      {kept.map((item) => (
        <TvAnimeCard key={item.id} item={item} shape={shape} chip={chip?.(item)} />
      ))}
    </TvRail>
  );
});

const TvAnimeCard = memo(function TvAnimeCard({ item, shape, chip }: { item: AnimeItem; shape: Shape; chip?: string }) {
  const { navigate } = useNavigation();
  const stage = useStage();
  const animeTitles = usePref("animeTitles");
  const animeCardScores = usePref("animeCardScores");
  const animeScoreFormat = usePref("animeScoreFormat");
  const animeCardCountdown = usePref("animeCardCountdown");
  const score = animeCardScores ? formatAnimeItemScore(item.score, animeScoreFormat) : undefined;
  const focused = useRef(false);

  const preview = useMemo(() => animeItemToPreview(item, animeTitles), [item, animeTitles]);
  const fallbacks = useMemo(
    () => (shape === "landscape" ? [item.poster].filter((u): u is string => !!u) : [item.background].filter((u): u is string => !!u)),
    [shape, item.poster, item.background],
  );
  const nextText = animeCardCountdown && item.airing ? `in ${countdown(untilAiring(item.airing.airingAt))}` : undefined;
  const kicker = [item.seasonLabel, score && `★ ${score}`, chip ?? nextText].filter(Boolean).join(" · ") || undefined;

  useEffect(() => {
    if (focused.current) stage({ item: preview, kicker });
  }, [preview, kicker, stage]);

  const onOpen = useCallback(
    () => navigate({ name: "detail", type: item.type, id: item.id, preview, season: item.seasonHint }),
    [navigate, item.type, item.id, preview, item.seasonHint],
  );
  // TvCard.onFocus already calls stage(); only track focus ref here so prop updates re-stage while focused.
  const onFocusChange = useCallback((f: boolean) => {
    focused.current = f;
  }, []);

  return (
    <TvCard
      item={preview}
      shape={shape}
      artFallbacks={fallbacks}
      kicker={kicker}
      localOnly
      staged={preview}
      onOpen={onOpen}
      onFocusChange={onFocusChange}
    />
  );
});

/** Compatibility redirect for legacy `anime-detail` links in TV mode: resolves via local Fribb in 0ms. */
export function TvAnimeDetail({ id }: { id: number }) {
  const { replace } = useNavigation();
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    let live = true;
    void call<AnimeSeasonMapping | null>("anime_ids", { key: "anilist_id", value: String(id) })
      .catch(() => null)
      .then((m) => {
        if (!live) return;
        const target = m?.imdb_id ?? (m?.kitsu_id ? `kitsu:${m.kitsu_id}` : m?.mal_id ? `mal:${m.mal_id}` : null);
        if (target) {
          const movie = m?.type?.toLowerCase() === "movie";
          replace({ name: "detail", type: movie ? "movie" : "series", id: target, season: m?.season?.tmdb ?? m?.season?.tvdb });
        } else {
          setMissing(true);
        }
      });
    return () => {
      live = false;
    };
  }, [id, replace]);
  if (!missing) return null;
  return (
    <div className="tv-note">
      <h1 className="tv-heading">Anime</h1>
      <EmptyState variant="tv">{NO_SOURCE}. Press Back to return.</EmptyState>
    </div>
  );
}
