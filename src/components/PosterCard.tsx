import { memo } from "react";
import { prefetchTitlePage, useEntryShown } from "../lib/anime";
import { prefetchMeta, preloadImage } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview, Progress } from "../lib/types";
import { detailBackdropUrl, sizedArt, useCardIntent } from "../lib/ui";
import { preloadRoute } from "../screens/lazyScreens";
import { cardMenu } from "./CardMenu";
import { CardRating } from "./ImdbBadge";
import { ArtTitle, Card, ProgressBar } from "./title/Card";
import { warmLogo } from "./TitleLogo";

export function useIntent(item: MetaPreview) {
  return useCardIntent(() => {
    preloadRoute({ name: "detail", type: item.type, id: item.id });
    prefetchTitlePage(item.type, item.id, item);
    prefetchMeta(item.type, item.id);
    preloadImage(detailBackdropUrl(item.background));
    warmLogo(sizedArt(item.logo, "w500"), item.logos?.map((u) => sizedArt(u, "w500") ?? u));
  }, 120);
}

function useOpen(item: MetaPreview, id = item.id) {
  const { navigate } = useNavigation();
  return () => navigate({ name: "detail", type: item.type, id, preview: id === item.id ? item : undefined });
}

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
