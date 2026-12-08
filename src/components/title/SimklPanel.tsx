import type { CSSProperties } from "react";
import simklMark from "../../assets/simkl-mark.svg";
import { api } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { SIMKL_STATUSES, useSimklTitle, type SimklKind, type SimklStatus } from "../../lib/simkl";
import type { ContentType } from "../../lib/types";
import { Check, ChevronDown, Star, Trash } from "../icons";
import { buttonClass } from "../ui/Button";
import { MenuHeader, MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "../ui/Menu";

const STATUS_KEYS = {
  watching: "detail.simkl.statusWatching",
  plantowatch: "detail.simkl.statusPlanToWatch",
  hold: "detail.simkl.statusHold",
  completed: "detail.simkl.statusCompleted",
  dropped: "detail.simkl.statusDropped",
} as const satisfies Record<SimklStatus, string>;

const SCALE = [10, 9, 8, 7, 6, 5, 4, 3, 2, 1];

/** The lists a title of this kind can go on: films have no Watching or On Hold on Simkl. */
const statusesFor = (kind: SimklKind) => SIMKL_STATUSES.filter((s) => kind !== "movies" || (s !== "watching" && s !== "hold"));

/**
 * The title on the profile's Simkl lists (#86), under a title page's actions: only when the profile
 * has linked Simkl and the title is one Simkl can be told about (`tt…` or `kitsu:N`). Its list and
 * its rating 1 to 10, each in a menu, and a link to the title's page on Simkl, which Simkl's API
 * rules ask for, with Simkl's monochrome mark in it (#319): Simkl's own file, unchanged, drawn as a
 * mask in the link's colour, as the rules suggest (credited in credits.ts and docs/licensing.md).
 */
export function SimklPanel({ item }: { item: { id: string; type: ContentType } }) {
  const tr = useT();
  const t = useSimklTitle(item);
  if (!t) return null;
  const ratingLabel = t.rating ? tr("detail.simkl.yourRating", { rating: t.rating }) : tr("detail.simkl.rateTitle");
  const open = async () => {
    const url = await t.pageUrl();
    if (url) void api.openExternal(url);
  };
  return (
    <div className="simkl-panel" role="group" aria-label="Simkl">
      <MenuRoot modal={false}>
        <MenuTrigger className={buttonClass("glass", false, "simkl-status", "sm")}>
          {t.status ? tr("detail.simkl.statusPrefix", { status: tr(STATUS_KEYS[t.status]) }) : tr("detail.simkl.add")}
          <ChevronDown size={16} />
        </MenuTrigger>
        <MenuPopup side="bottom" align="start" sideOffset={8} collisionPadding={12} aria-label={tr("detail.simkl.listTitle")}>
          <MenuHeader title={tr("detail.simkl.listTitle")} />
          {statusesFor(t.kind).map((s) => (
            <MenuItem key={s} icon={<span className="menu-check">{t.status === s && <Check />}</span>} onClick={() => t.setStatus(s)}>
              {tr(STATUS_KEYS[s])}
            </MenuItem>
          ))}
          {t.status ? (
            <>
              <MenuSeparator />
              <MenuItem icon={<Trash />} onClick={() => t.setStatus(null)}>
                {tr("detail.simkl.remove")}
              </MenuItem>
            </>
          ) : null}
        </MenuPopup>
      </MenuRoot>
      <MenuRoot modal={false}>
        <MenuTrigger className={buttonClass("glass", false, "simkl-rating", "sm")} aria-label={ratingLabel} title={ratingLabel}>
          <Star size={16} />
          {t.rating ? <span className="tabular">{t.rating}</span> : tr("detail.simkl.rate")}
        </MenuTrigger>
        <MenuPopup side="bottom" align="start" sideOffset={8} collisionPadding={12} aria-label={tr("detail.simkl.rateTitle")}>
          <MenuHeader title={tr("detail.simkl.rateTitle")} detail={tr("detail.simkl.rateScale")} />
          {SCALE.map((n) => (
            <MenuItem key={n} icon={<span className="menu-check">{t.rating === n && <Check />}</span>} onClick={() => t.rate(n)}>
              {String(n)}
            </MenuItem>
          ))}
          {t.rating ? (
            <>
              <MenuSeparator />
              <MenuItem icon={<Trash />} onClick={() => t.rate(null)}>
                {tr("detail.simkl.removeRating")}
              </MenuItem>
            </>
          ) : null}
        </MenuPopup>
      </MenuRoot>
      <button type="button" className="simkl-page t-caption" onClick={() => void open()}>
        <span className="simkl-mark" aria-hidden style={{ "--simkl-mark": `url("${simklMark}")` } as CSSProperties} />
        {tr("detail.simkl.view")}
      </button>
    </div>
  );
}
