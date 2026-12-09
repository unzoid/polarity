import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { memo, useCallback, useState } from "react";
import { EpisodeRatingsViews } from "../components/title/EpisodeRatingsViews";
import { useT } from "../lib/i18n";
import type { RatingGrid } from "../lib/library";
import type { Video } from "../lib/types";
import { IconClose } from "../phone/icons";

/**
 * Cardless full-screen frosted overlay for Episode Ratings, matching SourcesOverlay and ListDialog:
 * dark blurred scrim, centred header + segmented views floating directly on the canvas (no modal box),
 * and the signature round white ✕ button at the foot.
 */
export const DeskRatingsOverlay = memo(function DeskRatingsOverlay({
  grid,
  title,
  open,
  onClose,
  onOpen,
}: {
  grid: RatingGrid;
  title: string;
  open: boolean;
  onClose: () => void;
  onOpen: (v: Video) => void;
}) {
  const t = useT();
  const [everOpen, setEverOpen] = useState(open);
  if (open && !everOpen) setEverOpen(true);

  const handleOpenChange = useCallback((next: boolean) => {
    if (!next) onClose();
  }, [onClose]);

  const handleSelect = useCallback((v: Video) => {
    onClose();
    onOpen(v);
  }, [onClose, onOpen]);

  if (!everOpen) return null;
  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogBackdrop className="dk-ratings-backdrop" />
      <DialogContent className="dk-ratings-overlay scheme-dark" initialFocus="content">
        <div className="dk-ratings-head">
          <DialogTitle className="dk-ratings-title">{t("detail.ratings.title")}</DialogTitle>
          <p className="dk-ratings-sub">{title}</p>
        </div>
        <div className="dk-ratings-body">
          <EpisodeRatingsViews grid={grid} onOpen={handleSelect} />
        </div>
        <DialogClose className="dk-list-close dk-ratings-close" aria-label={t("common.close")}><IconClose size={28} stroke={2} /></DialogClose>
      </DialogContent>
    </Dialog>
  );
});
