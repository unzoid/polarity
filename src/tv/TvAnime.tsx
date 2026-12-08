import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { animeGenreLabel, formatAnimeCountdown, useAnimeHub } from "../components/shared/browseAnime";
import {
  ANIME_GENRES,
  animeItemToPreview,
  formatAnimeItemScore,
  untilAiring,
  useAnimeGenreShelf,
} from "../lib/anime";
import type { Shape } from "../lib/catalog";
import { useMatureContent } from "../lib/catalog";
import { useLocale, useT } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { call } from "../lib/platform/bridge";
import { useNavigation } from "../lib/router";
import { usePref } from "../lib/settings";
import type { AnimeItem, AnimeSeasonMapping } from "../lib/types";
import { TvBrowse, TvCard, TvRail, TvSkeletonRail, type RailRow } from "./TvRails";
import { TvNote } from "./TvScreens";
import { useStage } from "./TvStage";

const TIME_OPTS: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };

export function TvAnime() {
  const t = useT();
  const { locale } = useLocale();
  const hub = useAnimeHub("tv");

  const todayChip = useCallback(
    (a: AnimeItem) => (a.airing ? formatDate(a.airing.airingAt * 1000, TIME_OPTS, locale) : t("anime.sched.today")),
    [t, locale],
  );

  const todayRow = useMemo<RailRow[]>(
    () => (hub.showToday ? [{ key: "today", render: () => <TvAnimeRail title={t("anime.airingToday")} shape="landscape" items={hub.today.data} chip={todayChip} /> }] : []),
    [hub.showToday, hub.today.data, t, todayChip],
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

  if (hub.isError && !hub.data) return <TvNote title={t("anime.title")}>{t("anime.loadErrorNow")}</TvNote>;
  return rows.length ? <TvBrowse rows={rows} /> : <TvNote title={t("anime.title")}>{t("anime.tv.allShelvesOff")}</TvNote>;
}

const TvGenreRail = memo(function TvGenreRail({ genre, near, shape }: { genre: string; near: boolean; shape: Shape }) {
  const t = useT();
  const { data } = useAnimeGenreShelf(genre, near);
  const label = animeGenreLabel(t, genre);
  if (!near && !data) return <TvSkeletonRail title={label} shape={shape} idle />;
  return <TvAnimeRail title={label} items={data} shape={shape} />;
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
  const t = useT();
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
  const nextText = animeCardCountdown && item.airing ? t("anime.sched.inCountdown", { time: formatAnimeCountdown(untilAiring(item.airing.airingAt), t) }) : undefined;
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
  const t = useT();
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
  return missing ? <TvNote title={t("anime.title")}>{t("anime.tv.notAvailable")}</TvNote> : null;
}
