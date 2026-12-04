import { useQuery } from "@tanstack/react-query";
import { memo, Suspense } from "react";
import { DeskTitleOutline, ShowTitleSurface, type ShowTitleSurfaceProps } from "../components/shared/title/ShowTitleSurface";
import type { AnimeCard } from "../lib/anime";
import { call } from "../lib/platform/bridge";
import type { AnimeSeasonMapping, ContentType } from "../lib/types";
import { lazyNamed } from "../lib/ui";

const AnimeTitleView = lazyNamed(() => import("./AnimeTitleView"), "AnimeTitleView");
export const preloadAnimeTitleView = () => void AnimeTitleView.preload().catch(() => {});

/** Unified show-first title in the desk dialog. */
export const TitleView = memo(function TitleView(props: Omit<ShowTitleSurfaceProps, "mode" | "onClose" | "onBack">) {
  return <ShowTitleSurface mode="desk" {...props} />;
});

/** Compatibility bridge for legacy `anime-detail` routes (by AniList id): resolves locally via Fribb in 0ms. */
export const AnimeView = memo(function AnimeView({
  id,
  preview,
  episode,
  top = true,
  fallbackArt,
}: {
  id: number;
  preview?: AnimeCard;
  episode?: string;
  top?: boolean;
  fallbackArt?: string;
}) {
  const { data: mapping, isPending } = useQuery({
    queryKey: ["anime", "resolve-anilist", id],
    staleTime: Infinity,
    queryFn: () => call<AnimeSeasonMapping | null>("anime_ids", { key: "anilist_id", value: String(id) }).catch(() => null),
  });
  const canonical = mapping?.imdb_id ?? (mapping?.kitsu_id ? `kitsu:${mapping.kitsu_id}` : mapping?.mal_id ? `mal:${mapping.mal_id}` : undefined);
  const season = mapping?.season?.tmdb ?? mapping?.season?.tvdb;
  const skArt = preview?.bannerImage ?? preview?.coverImage.extraLarge ?? preview?.coverImage.large ?? fallbackArt;
  if (isPending) return <DeskTitleOutline art={skArt} />;
  if (canonical) {
    const type: ContentType = preview?.format === "MOVIE" || mapping?.type === "MOVIE" ? "movie" : "series";
    return <ShowTitleSurface mode="desk" type={type} id={canonical} episode={episode} season={season} top={top} />;
  }
  return <Suspense fallback={<DeskTitleOutline art={skArt} />}><AnimeTitleView id={id} preview={preview} episode={episode} top={top} fallbackArt={fallbackArt} /></Suspense>;
});
