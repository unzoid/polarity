import { memo, type ReactNode } from "react";
import { SurfacePoster, SurfacePosterSkeletons, SurfaceRowHeader } from "../components/shared/browseHome";
import type { MetaPreview, Progress } from "../lib/types";

export const Poster = memo(function Poster({ item, entry, progress }: { item: MetaPreview; entry?: Progress; progress?: number }) {
  return <SurfacePoster prefix="ph" item={item} entry={entry} progress={progress} />;
});

export const Row = memo(function Row({
  title,
  items,
  onMore,
  count,
  children,
}: {
  title: ReactNode;
  items?: readonly MetaPreview[];
  onMore?: () => void;
  count?: number;
  children?: ReactNode;
}) {
  if (items && !items.length && !children) return null;
  return (
    <section className="ph-row">
      <SurfaceRowHeader prefix="ph" title={title} count={count} onMore={onMore} />
      <div className="ph-strip">{children ?? (items ? items.map((item) => <Poster key={`${item.type}:${item.id}`} item={item} />) : <PosterSkeletons />)}</div>
    </section>
  );
});

export const PosterSkeletons = memo(function PosterSkeletons({ count = 4 }: { count?: number }) {
  return <SurfacePosterSkeletons prefix="ph" count={count} />;
});
