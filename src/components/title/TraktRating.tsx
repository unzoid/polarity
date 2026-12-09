import { useState } from "react";
import { useT } from "../../lib/i18n";
import type { MetaPreview } from "../../lib/types";
import { useTraktNotSent, useTraktRating } from "../../lib/trakt";
import { Check, Star, Trash } from "../icons";
import { buttonClass } from "../ui/Button";
import { MenuHeader, MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "../ui/Menu";
import { Tip } from "../ui/Tooltip";

const SCALE = [10, 9, 8, 7, 6, 5, 4, 3, 2, 1];

/**
 * The profile's Trakt rating of a film or show (#85), in a title page's action row: only when the
 * profile has linked Trakt and the title is one Trakt knows (a `tt…` id). A star alone until rated,
 * then the star and the rating; a menu of 10 to 1 and, once rated, taking the rating off.
 */
export function TraktRating({ item }: { item: MetaPreview }) {
  const t = useT();
  const r = useTraktRating(item);
  const [open, setOpen] = useState(false);
  if (!r) return null;
  const label = r.rating ? t("detail.trakt.yourRating", { rating: r.rating }) : t("detail.trakt.rateTitle");
  return (
    <MenuRoot modal={false} open={open} onOpenChange={setOpen}>
      <Tip content={label} side="top" disabled={open}>
        <MenuTrigger className={buttonClass("glass", !r.rating, "trakt-rating")} aria-label={label}>
          <Star size={r.rating ? 18 : 20} />
          {r.rating ? <span className="tabular">{r.rating}</span> : null}
        </MenuTrigger>
      </Tip>
      <MenuPopup side="bottom" align="center" sideOffset={8} collisionPadding={12} aria-label={t("detail.trakt.rateTitle")}>
        <MenuHeader title={t("detail.trakt.rateTitle")} detail={t("detail.simkl.rateScale")} />
        {SCALE.map((n) => (
          <MenuItem key={n} icon={<span className="menu-check">{r.rating === n && <Check />}</span>} onClick={() => r.rate(n)}>
            {String(n)}
          </MenuItem>
        ))}
        {r.rating ? (
          <>
            <MenuSeparator />
            <MenuItem icon={<Trash />} onClick={() => r.rate(null)}>
              {t("detail.simkl.removeRating")}
            </MenuItem>
          </>
        ) : null}
      </MenuPopup>
    </MenuRoot>
  );
}

/** Under an anime's actions when Trakt is linked and the anime plays as `kitsu:N`: says Trakt isn't told what is watched of it (#85). */
export function TraktNotSent({ id }: { id: string | undefined }) {
  const t = useT();
  if (!useTraktNotSent(id)) return null;
  return <p className="anime-unavailable t-caption">{t("detail.trakt.notSent")}</p>;
}
