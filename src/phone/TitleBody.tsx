import { memo } from "react";
import { ShowTitleSurface, type ShowTitleSurfaceProps } from "../components/shared/title/ShowTitleSurface";
import type { AnimeCard } from "../lib/anime";
import { AnimeTitle } from "./AnimeTitle";

/** Unified show-first title sheet on Phone. */
export const TitleBody = memo(function TitleBody(props: Omit<ShowTitleSurfaceProps, "mode"> & { onClose: () => void }) {
  return <ShowTitleSurface mode="phone" {...props} />;
});

/** An anime's own page (by AniList id) in the sheet. */
export const AnimeBody = memo(function AnimeBody({
  top = true,
  ...rest
}: {
  id: number;
  preview?: AnimeCard;
  episode?: string;
  top?: boolean;
  onClose: () => void;
  onBack?: () => void;
}) {
  return <AnimeTitle top={top} {...rest} />;
});
