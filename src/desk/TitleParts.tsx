import { memo } from "react";
import { SurfaceListAction } from "../components/shared/title/TitleSurfaceParts";
import type { MetaPreview } from "../lib/types";

export { CompactPlay, IconRatingsGrid, NextUp, PinnedBar, useCardStrip } from "../components/shared/title/TitleSurfaceParts";

export const ListAction = memo(function ListAction({ item }: { item: MetaPreview }) {
  return <SurfaceListAction mode="desk" item={item} />;
});
