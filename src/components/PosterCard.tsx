import { memo, useCallback, useMemo } from "react";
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
export function useIntent(item: MetaPreview, opensId = item.id) {
  return useCardIntent(() => {
    const target = opensId === item.id ? item : { ...item, id: opensId };
    preloadRoute({ name: "detail", type: target.type, id: target.id });
    prefetchTitlePage(target.type, target.id, target);
    prefetchMeta(target.type, target.id);
    preloadImage(detailBackdropUrl(target.background));
    // The logo as the title's page draws it (desk TitleView), so it arrives with the art instead of after it.
    warmLogo(
      sizedArt(target.logo, "w500"),
      target.logos?.map((u) => sizedArt(u, "w500") ?? u),
    );
  }, INTENT_DELAY);
}

function useOpen(item: MetaPreview, id = item.id) {
  const { navigate } = useNavigation();
  return useCallback(
    () => navigate({ name: "detail", type: item.type, id, preview: id === item.id ? item : undefined }),
    [navigate, item, id],
  );
}

type PosterCardProps = { item: MetaPreview; progress?: number; entry?: Progress; watching?: string };

const PosterCardView = memo(function PosterCardView({
  stored,
  item,
  opens,
  progress,
  entry,
}: {
  stored: MetaPreview;
  item: MetaPreview;
  opens: string;
  progress?: number;
  entry?: Progress;
}) {
  const open = useOpen(item, opens);
  const intent = useIntent(item, opens);
  const artFallbacks = useMemo(() => (item.background ? [item.background] : undefined), [item.background]);
  const menu = useMemo(() => cardMenu(stored, entry), [stored, entry]);
  const fallback = useMemo(() => <span className="card-fallback t-headline">{item.name}</span>, [item.name]);
  const trailing = useMemo(() => <CardRating rating={item.imdbRating} />, [item.imdbRating]);
  return (
    <Card
      shape="poster"
      art={item.poster}
      artFallbacks={artFallbacks}
      fallback={fallback}
      title={item.name}
      detail={item.releaseInfo ?? ""}
      trailing={trailing}
      onClick={open}
      {...intent}
      {...menu}
    >
      {progress != null && <ProgressBar fraction={progress} />}
      <CardRating rating={item.imdbRating} placement="poster" />
    </Card>
  );
});

/** Subscribes to anime entry prefs only when the card actually represents a watched episode. */
const EntryPosterCard = memo(function EntryPosterCard({
  item: stored,
  progress,
  entry,
  watching,
}: PosterCardProps & { watching: string }) {
  const { item, opens } = useEntryShown(stored, watching);
  return <PosterCardView stored={stored} item={item} opens={opens} progress={progress} entry={entry} />;
});

/**
 * Portrait 2:3 poster — used in grids (Movies, Series, Search, Library). A poster that doesn't load gives way to the
 * backdrop, and when neither does, the name (lists drop such a title when it can't play either: useListable).
 * `watching`: the episode being watched (`entry`'s by default); with seasons as separate shows, an anime shows its entry (#22).
 */
export const PosterCard = memo(function PosterCard({ item, progress, entry, watching }: PosterCardProps) {
  const videoId = watching ?? entry?.videoId;
  if (videoId) return <EntryPosterCard item={item} progress={progress} entry={entry} watching={videoId} />;
  return <PosterCardView stored={item} item={item} opens={item.id} progress={progress} entry={entry} />;
});

/**
 * Landscape 16:9 lockup in the tvOS style: backdrop art with the title
 * treatment (logo) set on it, caption underneath. Falls back to the poster
 * when an item has no backdrop.
 */
export const LandscapeCard = memo(function LandscapeCard({ item }: { item: MetaPreview }) {
  const open = useOpen(item);
  const intent = useIntent(item);
  const artFallbacks = useMemo(() => (item.background && item.poster ? [item.poster] : undefined), [item.background, item.poster]);
  const menu = useMemo(() => cardMenu(item), [item]);
  const detail = useMemo(
    () => [item.type === "movie" ? "Movie" : "Series", item.genres?.[0], item.releaseInfo].filter(Boolean).join(" · "),
    [item.type, item.genres, item.releaseInfo],
  );
  return (
    <Card
      shape="landscape"
      art={item.background ?? item.poster}
      artFallbacks={artFallbacks}
      title={item.name}
      detail={detail}
      tabular={false}
      onClick={open}
      {...intent}
      {...menu}
    >
      <ArtTitle name={item.name} logo={item.logo} decorative />
    </Card>
  );
});
