import { memo } from "react";
import { detailBackdropUrl, sizedArt, useCardIntent } from "../lib/ui";
import { warmLogo } from "./TitleLogo";
import { prefetchMeta, preloadImage } from "../lib/net";
import { prefetchTitlePage, useEntryShown } from "../lib/anime";
import { useNavigation } from "../lib/router";
import type { MetaPreview, Progress } from "../lib/types";
import { preloadRoute } from "../screens/lazyScreens";
import { cardMenu } from "./CardMenu";
import { CardRating } from "./ImdbBadge";
import { ArtTitle, Card, ProgressBar } from "./title/Card";

const INTENT_DELAY = 120;

/** Prefetch detail + backdrop once the pointer rests on a title. */
export function useIntent(item: MetaPreview) {
  return useCardIntent(() => {
    preloadRoute({ name: "detail", type: item.type, id: item.id });
    prefetchTitlePage(item.type, item.id, item);
    prefetchMeta(item.type, item.id);
    preloadImage(detailBackdropUrl(item.background));
    // The logo as the title's page draws it (desk TitleView), so it arrives with the art instead of after it.
    warmLogo(
      sizedArt(item.logo, "w500"),
      item.logos?.map((u) => sizedArt(u, "w500") ?? u),
    );
  }, INTENT_DELAY);
}

function useOpen(item: MetaPreview, id = item.id) {
  const { navigate } = useNavigation();
  return () => navigate({ name: "detail", type: item.type, id, preview: id === item.id ? item : undefined });
}

/**
 * Portrait 2:3 poster — used in grids (Movies, Series, Search, Library). A poster that doesn't load gives way to the
 * backdrop, and when neither does, the name (lists drop such a title when it can't play either: useListable).
 * `watching`: the episode being watched (`entry`'s by default); with seasons as separate shows, an anime shows its entry (#22).
 */
export const PosterCard = memo(function PosterCard({ item: stored, progress, entry, watching }: { item: MetaPreview; progress?: number; entry?: Progress; watching?: string }) {
  const { item, opens } = useEntryShown(stored, watching ?? entry?.videoId);
  const open = useOpen(item, opens);
  const intent = useIntent(opens === item.id ? item : { ...item, id: opens });
  return (
    <Card
      shape="poster"
      art={item.poster}
      artFallbacks={item.background ? [item.background] : undefined}
      fallback={<span className="card-fallback t-headline">{item.name}</span>}
      title={item.name}
      detail={item.releaseInfo ?? ""}
      trailing={<CardRating rating={item.imdbRating} />}
      onClick={open}
      {...intent}
      {...cardMenu(stored, entry)}
    >
      {progress != null && <ProgressBar fraction={progress} />}
      <CardRating rating={item.imdbRating} placement="poster" />
    </Card>
  );
});

/**
 * Landscape 16:9 lockup in the tvOS style: backdrop art with the title
 * treatment (logo) set on it, caption underneath. Falls back to the poster
 * when an item has no backdrop.
 */
export const LandscapeCard = memo(function LandscapeCard({ item }: { item: MetaPreview }) {
  const open = useOpen(item);
  const intent = useIntent(item);
  return (
    <Card
      shape="landscape"
      art={item.background ?? item.poster}
      artFallbacks={item.background && item.poster ? [item.poster] : undefined}
      title={item.name}
      detail={[item.type === "movie" ? "Movie" : "Series", item.genres?.[0], item.releaseInfo].filter(Boolean).join(" · ")}
      tabular={false}
      onClick={open}
      {...intent}
      {...cardMenu(item)}
    >
      <ArtTitle name={item.name} logo={item.logo} decorative />
    </Card>
  );
});
