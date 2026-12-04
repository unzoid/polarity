import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useAnimeHub } from "../components/shared/browseAnime";
import {
  ANIME_GENRES,
  animeItemToPreview,
  countdown,
  formatAnimeItemScore,
  untilAiring,
  useAnimeGenreShelf,
} from "../lib/anime";
import type { Shape } from "../lib/catalog";
import { useMatureContent } from "../lib/catalog";
import { call } from "../lib/platform/bridge";
import { useNavigation } from "../lib/router";
import { usePref } from "../lib/settings";
import type { AnimeItem, AnimeSeasonMapping } from "../lib/types";
import { TvBrowse, TvCard, TvRail, TvSkeletonRail, type RailRow } from "./TvRails";
import { TvNote } from "./TvScreens";
import { useStage } from "./TvStage";

const todayChip = (a: AnimeItem) =>
  a.airing ? new Date(a.airing.airingAt * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) : "Today";

export function TvAnime() {
  const hub = useAnimeHub("tv");

  const todayRow = useMemo<RailRow[]>(
    () => (hub.showToday ? [{ key: "today", render: () => <TvAnimeRail title="Airing Today" shape="landscape" items={hub.today.data} chip={todayChip} /> }] : []),
    [hub.showToday, hub.today.data],
  );
  const shelfRows = useMemo<RailRow[]>(
    () => hub.on.map((s) => ({ key: s.id, render: () => <TvAnimeRail title={s.title} items={s.items} shape={s.shape} /> })),
    [hub.on],
  );
  const genreRows = useMemo<RailRow[]>(
    () =>
      hub.showGenres
        ? ANIME_GENRES.map((g, i) => ({
            key: `genre/${g}`,
            render: (near: boolean) => <TvGenreRail genre={g} near={near} shape={i % 3 === 0 ? "landscape" : "poster"} />,
          }))
        : [],
    [hub.showGenres],
  );
  const rows = useMemo<RailRow[]>(
    () => [...shelfRows.slice(0, hub.todayAt), ...todayRow, ...shelfRows.slice(hub.todayAt), ...genreRows],
    [shelfRows, hub.todayAt, todayRow, genreRows],
  );

  if (hub.isError && !hub.data) return <TvNote title="Anime">Couldn't load anime right now. Check your connection and try again.</TvNote>;
  return rows.length ? <TvBrowse rows={rows} /> : <TvNote title="Anime">Every shelf is turned off in Settings.</TvNote>;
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
    () => (shape === "landscape" ? [item.poster] : [item.background]).filter((u): u is string => !!u),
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
        if (target) replace({ name: "detail", type: m?.type?.toLowerCase() === "movie" ? "movie" : "series", id: target, season: m?.season?.tmdb ?? m?.season?.tvdb });
        else setMissing(true);
      });
    return () => { live = false; };
  }, [id, replace]);
  return missing ? <TvNote title="Anime">Not available from your sources yet. Press Back to return.</TvNote> : null;
}
