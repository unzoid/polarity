import { useState } from "react";
import type { Meta, Video } from "../../lib/types";
import { BatchProgress, useBatchDownload } from "../BatchDownload";
import { Download, More, Shuffle, Star } from "../icons";
import { iconButtonClass } from "../ui/Button";
import { MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "../ui/Menu";
import { Tip } from "../ui/Tooltip";
import { EpisodeRatingsDialog, useEpisodeRatings } from "./EpisodeRatings";

/** Season options menu: Download Season, Shuffle Episodes, and Episode Ratings dialog. */
export function SeasonActions({
  meta, episodes, season, part, onShuffle, onOpenEpisode,
}: {
  meta: Meta; episodes: Video[]; season?: number; part?: number; onShuffle: () => void; onOpenEpisode: (v: Video) => void;
}) {
  const download = useBatchDownload({ item: meta, videos: episodes, season, part });
  const grid = useEpisodeRatings(meta.videos);
  const [ratings, setRatings] = useState(false), [open, setOpen] = useState(false);
  return (
    <>
      <BatchProgress download={download} />
      <MenuRoot open={open} onOpenChange={setOpen}>
        <Tip content="Season options" side="top" disabled={open}>
          <MenuTrigger className={iconButtonClass("glass", "season-actions")} aria-label="Season Options"><More size={20} /></MenuTrigger>
        </Tip>
        <MenuPopup aria-label="Season options" align="end">
          <MenuItem icon={<Download size={15} />} disabled={download.running || download.disabled} onClick={download.start}>{download.label}</MenuItem>
          <MenuItem icon={<Shuffle size={15} />} onClick={onShuffle}>Shuffle Episodes</MenuItem>
          {grid && <MenuItem icon={<Star size={15} />} onClick={() => setRatings(true)}>Episode Ratings</MenuItem>}
        </MenuPopup>
      </MenuRoot>
      {grid && <EpisodeRatingsDialog grid={grid} title={meta.name} open={ratings} onClose={() => setRatings(false)} onOpen={onOpenEpisode} />}
    </>
  );
}
