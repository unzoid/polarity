import { useEffect, useMemo, useRef, useState } from "react";
import { useAnimeCardData, useAnimeHub } from "../components/shared/browseAnime";
import { ANIME_GENRES, countdown, untilAiring, useAnimeGenreShelf } from "../lib/anime";
import type { Shape } from "../lib/catalog";
import { useMatureContent } from "../lib/catalog";
import { call } from "../lib/platform/bridge";
import { useNavigation } from "../lib/router";
import type { AnimeItem, AnimeSeasonMapping } from "../lib/types";
import { TvBrowse, TvCard, TvRail, TvSkeletonRail, type RailRow } from "./TvRails";
import { TvNote } from "./TvScreens";
import { useStage } from "./TvStage";

export function TvAnime() {
  const hub = useAnimeHub("tv");
  if (hub.isError && !hub.data) return <TvNote title="Anime">Couldn't load anime right now. Check your connection and try again.</TvNote>;

  const todayRow: RailRow[] = hub.showToday
    ? [{
        key: "today",
        render: () => (
          <TvAnimeRail
            title="Airing Today"
            shape="landscape"
            items={hub.today.data}
            chip={(a) => (a.airing ? new Date(a.airing.airingAt * 1000).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }) : "Today")}
          />
        ),
      }]
    : [];
  const shelfRows: RailRow[] = hub.on.map((s) => ({ key: s.id, render: () => <TvAnimeRail title={s.title} items={s.items} shape={s.shape} /> }));
  const rows: RailRow[] = [
    ...shelfRows.slice(0, hub.todayAt),
    ...todayRow,
    ...shelfRows.slice(hub.todayAt),
    ...(hub.showGenres ? ANIME_GENRES.map((g, i) => ({ key: `genre/${g}`, render: (near: boolean) => <TvGenreRail genre={g} near={near} shape={i % 3 === 0 ? "landscape" : "poster"} /> })) : []),
  ];
  return rows.length ? <TvBrowse rows={rows} /> : <TvNote title="Anime">Every shelf is turned off in Settings.</TvNote>;
}

function TvGenreRail({ genre, near, shape }: { genre: string; near: boolean; shape: Shape }) {
  const { data } = useAnimeGenreShelf(genre, near);
  return <TvAnimeRail title={genre} items={data} shape={shape} />;
}

export function TvAnimeRail({ title, items, shape, chip }: { title: string; items?: AnimeItem[]; shape: Shape; chip?: (a: AnimeItem) => string | undefined }) {
  const matureContent = useMatureContent();
  if (!items) return <TvSkeletonRail title={title} shape={shape} />;
  const kept = matureContent === "show" ? items : items.filter((a) => !a.mature);
  if (!kept.length) return null;
  return <TvRail title={title}>{kept.map((item) => <TvAnimeCard key={item.id} item={item} shape={shape} chip={chip?.(item)} />)}</TvRail>;
}

function TvAnimeCard({ item, shape, chip }: { item: AnimeItem; shape: Shape; chip?: string }) {
  const stage = useStage();
  const focused = useRef(false);
  const { score, airing, preview, open } = useAnimeCardData(item, shape);
  const fallbacks = useMemo(() => (shape === "landscape" ? [item.poster] : [item.background]).filter((u): u is string => !!u), [shape, item.poster, item.background]);
  const kicker = [item.seasonLabel, score && `★ ${score}`, chip ?? (airing ? `in ${countdown(untilAiring(airing.airingAt))}` : undefined)].filter(Boolean).join(" · ") || undefined;

  useEffect(() => { if (focused.current) stage({ item: preview, kicker }); }, [preview, kicker, stage]);

  return (
    <TvCard
      item={preview}
      shape={shape}
      artFallbacks={fallbacks}
      kicker={kicker}
      localOnly
      staged={preview}
      onOpen={open.onClick}
      onFocusChange={(f) => { focused.current = f; if (f) stage({ item: preview, kicker }); }}
    />
  );
}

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
