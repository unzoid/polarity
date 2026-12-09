import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { Check } from "../components/icons";
import { useT } from "../lib/i18n";
import { orderLabel, type EpisodeOrders } from "../lib/library";
import { useBack, useFocusTrap } from "./shell";

type Choice = { id: string | null; name: string; kind?: string };

/**
 * TV's "Episode order" choice above the seasons (lib/library/episodeOrder.ts): one button naming the order in use,
 * opening a menu of As Aired and the orders TMDB lists for the show (a long show lists a dozen or more, far too many
 * to sit in the panel). Nothing when TMDB lists none.
 */
export function TvEpisodeOrders({ orders }: { orders: EpisodeOrders }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const choices = useMemo<Choice[]>(
    () => [
      { id: null, name: t("detail.episode.asAired") },
      ...orders.orders.map((o) => {
        // "Name · Kind" (orderLabel): the kind goes quietly to the right, so the names line up.
        const label = orderLabel(o);
        const at = label.lastIndexOf(" · ");
        return at < 0 ? { id: o.id, name: label } : { id: o.id, name: label.slice(0, at), kind: label.slice(at + 3) };
      }),
    ],
    [orders.orders, t],
  );
  if (!orders.orders.length) return null;
  const current = choices.find((c) => c.id === orders.chosen) ?? choices[0];
  return (
    <>
      <button ref={button} className="tv-season tv-order-button" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(true)}>
        <span className="tv-order-kicker">{t("detail.episode.orderTitle")}</span>
        <span className="tv-order-value">{current.name}</span>
        <svg className="tv-order-caret" width="16" height="16" viewBox="0 0 16 16" aria-hidden>
          <path d="M4 6l4 4 4-4" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </button>
      {open && (
        <OrderMenu
          anchor={button.current}
          choices={choices}
          chosen={orders.chosen}
          onPick={(id) => {
            orders.choose(id);
            setOpen(false);
          }}
          onClose={() => setOpen(false)}
        />
      )}
    </>
  );
}

/** The orders, as TV's menus are drawn (the card menu's look), beside the button; Back closes it onto the button. */
function OrderMenu({
  anchor,
  choices,
  chosen,
  onPick,
  onClose,
}: {
  anchor: HTMLElement | null;
  choices: Choice[];
  chosen: string | null;
  onPick: (id: string | null) => void;
  onClose: () => void;
}) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  useBack(true, onClose);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const menu = ref.current;
    const layer = menu?.parentElement;
    if (!menu || !layer) return;
    const box = layer.getBoundingClientRect();
    const at = anchor?.getBoundingClientRect();
    const edge = 24;
    const left = at ? at.right - box.left + 20 : edge;
    const top = at ? at.top - box.top : edge;
    setPlace({
      left: Math.min(left, box.width - menu.offsetWidth - edge),
      top: Math.max(edge, Math.min(top, box.height - menu.offsetHeight - edge)),
    });
  }, [anchor]);
  return (
    <div className="tv-card-menu-layer tv-order-layer" data-dim onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={ref}
        className="tv-card-menu tv-order-menu"
        data-nav-scope
        role="menu"
        aria-label={t("detail.episode.order")}
        style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}
      >
        <div className="tv-card-menu-head">
          <strong>{t("detail.episode.orderTitle")}</strong>
        </div>
        <div className="tv-card-menu-group tv-order-list" data-nav-scroll="center">
          {choices.map((c) => (
            <button
              key={c.id ?? "aired"}
              className="tv-card-menu-item tv-order-item"
              role="menuitemradio"
              aria-checked={c.id === chosen}
              data-nav-default={c.id === chosen || undefined}
              onClick={() => onPick(c.id)}
            >
              <span className="tv-order-name">{c.name}</span>
              {c.kind && <span className="tv-order-kind">{c.kind}</span>}
              <span className="tv-order-check">{c.id === chosen && <Check size={22} />}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
