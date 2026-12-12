import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { os } from "../../lib/platform";
import { isSettingsOpen } from "../../lib/settings";
import { missMargin, prefersReducedMotion, useFormFactor, useLayer } from "../../lib/ui";
import { nearest } from "../../tv/spatial";
import { Check, Close, Info, Instant, LastUsed } from "../icons";
import { Segmented } from "../Segmented";
import { useSourceRowPress } from "../SourceInfo";
import { Still } from "../StillPlaceholder";
import { IconButton } from "../ui/Button";
import { Tip } from "../ui/Tooltip";
import { usePagedOptions } from "../shared/player/playerUi";
import { railInset } from "./EpisodeRail";
import { isMpv, type MediaLike } from "./mpvMedia";
import { hasOpenPlayerBlockingDialog } from "./usePlayerKeyboard";
import { VideoBackdrop } from "./VideoBackdrop";

export interface OptionItem {
  id: string; label: string; detail?: string; lastUsed?: string; thumbnail?: string; unwatched?: boolean; progress?: number;
  badge?: { text: string; tone?: "good" | "bad"; icon?: ReactNode }; icon?: ReactNode; heading?: string;
  disabled?: boolean; ready?: "yes" | "no"; note?: string;
  onInfo?: (anchor: HTMLElement) => void; onMenu?: (anchor: HTMLElement) => void;
}

export interface OptionColumn {
  title: string; options: OptionItem[]; value?: string; onSelect: (id: string) => void;
  empty?: string; size?: "narrow" | "medium" | "wide" | "full"; titleHidden?: boolean; header?: ReactNode; content?: ReactNode;
}

const FROST_SIZE = [192, 168] as const;
const DOCK_EDGE = 16, DOCK_GAP = 12, CLICK_SLOP = 10;
const OPEN_POPUP = ".select-popup:not([data-closed]), .srcf-popover:not([data-closed]), .source-info, .tv-source-menu";
const OPEN_MENU_OR_HUD = `${OPEN_POPUP}, [role="menu"]:not([hidden]):not([aria-hidden="true"]):not([data-closed]), .shud-dialog`;
const TEXT_INPUT = 'input:not([type]), input[type="text"], input[type="url"], input[type="search"], textarea';
const ITEM_SELECTOR = '.options-item:not(:disabled), .options-custom :is(button, input:not([type="hidden"]), select, .sub-swatch-custom):not(:disabled)';
const HGROUP_SELECTOR = ".sub-stepper, .sub-swatches, .sub-split, .sub-tiles, .source-chips, .party-buttons, .party-join, .party-member-actions";

const topIn = (list: HTMLElement, el: HTMLElement) => el.getBoundingClientRect().top - list.getBoundingClientRect().top + list.scrollTop;

function scrollChecked(root: HTMLElement | null, selector: string) {
  root?.querySelectorAll<HTMLElement>(selector).forEach((el) => {
    const list = el.closest<HTMLElement>(".options-list");
    if (list) list.scrollTop = topIn(list, el) - list.clientHeight / 2 + el.offsetHeight / 2;
  });
}

export function OptionsOverlay({
  open, onClose, columns, media, foreground, beside = false, dockedTo, live = false,
}: {
  open: boolean; media: MediaLike | null; onClose: () => void; columns: OptionColumn[];
  foreground?: ReactNode; beside?: boolean; dockedTo?: string; live?: boolean;
}) {
  const t = useT();
  const root = useRef<HTMLDivElement>(null);
  const docked = !!dockedTo && !beside;
  const { compact } = useFormFactor();
  const tabbed = compact && !beside && columns.length > 1 && columns.some((c) => !c.content);
  const [tabIndex, setTabIndex] = useState(0);
  useEffect(() => { if (open) setTabIndex(0); }, [open]);
  const clampedTab = tabbed ? Math.min(tabIndex, columns.length - 1) : 0;
  const visibleColumns = tabbed ? [columns[clampedTab]] : columns;

  const views = useRef(new Map<string, { custom: boolean; turn?: "in" | "back" }>());
  if (!open) views.current.clear();
  const turnOf = (col: OptionColumn) => {
    const custom = !!col.content, prev = views.current.get(col.title);
    const turn = prev && prev.custom !== custom ? (custom ? "in" : "back") : prev?.turn;
    views.current.set(col.title, { custom, turn });
    return turn;
  };

  const press = useRef<{ id: number; x: number; y: number } | null>(null);
  const missesPanel = (e: { target: EventTarget; clientX: number; clientY: number; pointerType: string }) => {
    if ((e.target as Element).closest?.(".options-close, .options-tabs, .select-popup, .srcf-popover, .source-info, .tv-source-menu-layer")) return false;
    const rects = [...(root.current?.querySelectorAll(".options-column, .options-tabs") ?? [])].map((el) => el.getBoundingClientRect());
    return outsidePanel(e.clientX, e.clientY, rects, missMargin(e.pointerType));
  };

  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (open) return setMounted(true);
    const t = window.setTimeout(() => setMounted(false), 160);
    return () => window.clearTimeout(t);
  }, [open]);

  useLayer(root, open, onClose, { modal: !beside && !docked });

  useLayoutEffect(() => {
    const el = root.current;
    if (!docked || !open || !mounted || !el) return;
    const place = () => {
      const player = el.closest<HTMLElement>(".player");
      const button = player?.querySelector<HTMLElement>(`[data-panel="${dockedTo}"]`);
      if (!player || !button) return;
      const p = player.getBoundingClientRect(), b = button.getBoundingClientRect();
      const floor = player.querySelector<HTMLElement>(".player-timeline")?.getBoundingClientRect().top ?? b.top;
      const right = Math.max(DOCK_EDGE, p.right - b.right);
      el.style.setProperty("--dock-right", `${right}px`);
      el.style.setProperty("--dock-bottom", `${Math.max(DOCK_EDGE, p.bottom - floor + DOCK_GAP)}px`);
      el.style.setProperty("--dock-pw", `${p.width}px`);
      el.style.setProperty("--dock-ph", `${p.height}px`);
      el.style.setProperty("--dock-origin", `${Math.max(0, p.right - (b.left + b.width / 2) - right)}px`);
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [docked, dockedTo, open, mounted]);

  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    if (!docked || !open) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Element | null;
      if (!target?.closest || e.button !== 0 || root.current?.querySelector(".options-columns")?.contains(target) || target.closest(`[data-panel], ${OPEN_POPUP}, [role="menu"]`)) return;
      if (target.closest(".player-surface")) {
        e.stopPropagation();
        const swallow = (c: Event) => c.stopPropagation();
        window.addEventListener("click", swallow, { capture: true, once: true });
        window.setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 600);
      }
      closeRef.current();
    };
    window.addEventListener("pointerdown", onDown, true);
    return () => window.removeEventListener("pointerdown", onDown, true);
  }, [docked, open]);

  useEffect(() => {
    if (!open || !mounted) return;
    scrollChecked(root.current, '.options-column [aria-checked="true"]');
    const chosen =
      root.current?.querySelector<HTMLElement>('.episode-rail [aria-current="true"] > .episode-rail-main, .ep-menu [aria-current="true"] > .ep-menu-row, .speed-line, .options-column [aria-checked="true"]');
    (chosen ?? root.current)?.focus({ preventScroll: true });
  }, [open, mounted]);

  const pages = columns.map((c) => (c.content ? 1 : 0)).join("");
  useEffect(() => { if (open && mounted) scrollChecked(root.current, '.options-column[data-turn="back"] [aria-checked="true"]'); }, [open, mounted, pages]);
  useEffect(() => { if (open && mounted && tabbed) scrollChecked(root.current, '.options-column [aria-checked="true"]'); }, [open, mounted, tabbed, clampedTab]);

  useEffect(() => {
    if (!open || !mounted) return;
    const onKey = (e: KeyboardEvent) => {
      if (isSettingsOpen() || hasOpenPlayerBlockingDialog()) return;
      if (document.querySelector(OPEN_MENU_OR_HUD)) return;
      const target = e.target as HTMLElement | null;
      if ((docked || beside) && (!target || !root.current?.contains(target))) return;
      if (target?.closest?.('[role="slider"], input[type="range"]')) return;
      if (target?.closest?.(".options-tabs .segmented") && (e.key === "ArrowLeft" || e.key === "ArrowRight")) return;
      if (target?.matches?.(TEXT_INPUT)) {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          const input = target as HTMLInputElement;
          if (!(e.key === "ArrowRight" && !input.value && input.closest(".party-join"))) return;
        } else if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      }
      if (e.key.startsWith("Arrow")) { e.stopPropagation(); e.preventDefault(); moveFocus(root.current, e.key); }
      if (e.key === "Enter" && target?.matches?.('input[type="checkbox"]:not(:disabled)')) {
        e.stopPropagation(); e.preventDefault(); (target as HTMLInputElement).click(); return;
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, mounted, docked, beside]);

  if (!mounted) return null;
  const androidMpv = os === "android" && isMpv(media);
  return (
    <div
      ref={root} className="options-overlay" data-open={open} data-tabbed={tabbed || undefined}
      data-place={beside ? "beside" : docked ? "dock" : undefined} data-live={live && !beside && !docked ? "true" : undefined}
      role="dialog" aria-modal={!beside && !docked} aria-label={beside || docked ? columns.map((c) => c.title).join(" & ") : undefined}
      tabIndex={-1} data-layer=""
      onKeyDown={(e) => {
        if (isSettingsOpen() || hasOpenPlayerBlockingDialog()) return;
        if (document.querySelector(OPEN_MENU_OR_HUD)) return;
        const target = e.target as HTMLElement | null;
        if (!target || !root.current?.contains(target)) return;
        if ((e.key === " " || e.key === "Enter") && !target.closest?.("[data-hold-ok]")) {
          e.stopPropagation();
          e.nativeEvent.stopPropagation();
        }
      }}
      onPointerDown={(e) => {
        press.current = null;
        if (!beside && !docked && e.button === 0 && missesPanel(e) && !document.querySelector(OPEN_POPUP)) press.current = { id: e.pointerId, x: e.clientX, y: e.clientY };
      }}
      onPointerUp={(e) => {
        const p = press.current;
        press.current = null;
        if (p?.id === e.pointerId && Math.hypot(e.clientX - p.x, e.clientY - p.y) <= CLICK_SLOP && missesPanel(e)) onClose();
      }}
      onPointerCancel={() => (press.current = null)}
    >
      {!beside && !docked && !live && !androidMpv && <VideoBackdrop media={media} />}
      {!beside && !docked && !live && <div className="options-shade" aria-hidden />}
      {!docked && <Tip content={t("common.close")} shortcut="Esc" side="bottom"><IconButton variant="player" className="options-close" onClick={onClose} label={t("common.close")}><Close size={26} /></IconButton></Tip>}
      <div className="options-columns" data-count={visibleColumns.length}>
        {docked && !androidMpv && <VideoBackdrop media={media} className="options-frost" crop cropSize={FROST_SIZE} fade />}
        {tabbed && (
          <div className="options-tabs">
            <Segmented label={t("player.options.panelSectionAria")} value={clampedTab} onChange={setTabIndex} options={columns.map((col, idx) => ({ id: idx, label: col.title }))} />
          </div>
        )}
        {visibleColumns.map((col, c) => (
          <section key={col.title} className="options-column" data-column={tabbed ? clampedTab : c} data-size={col.size ?? "narrow"} data-turn={turnOf(col)}>
            <div className="options-head" data-title-only={(!col.header && tabbed) || undefined}>
              <h2 className="options-title" data-hidden={col.titleHidden || tabbed || undefined}>{col.title}</h2>
              {col.header}
            </div>
            {col.content ? <div key="custom" className="options-list options-custom">{col.content}</div> : (
              <>
                {col.options.length === 0 && col.empty && <p className="options-empty">{col.empty}</p>}
                <OptionRowsList title={col.title} options={col.options} value={col.value} onSelect={col.onSelect} />
              </>
            )}
          </section>
        ))}
      </div>
      {foreground}
    </div>
  );
}

export function outsidePanel(x: number, y: number, rects: readonly Pick<DOMRect, "left" | "top" | "right" | "bottom">[], margin: { x: number; y: number }) {
  if (!rects.length) return true;
  return x < Math.min(...rects.map((r) => r.left)) - margin.x || x > Math.max(...rects.map((r) => r.right)) + margin.x
    || y < Math.min(...rects.map((r) => r.top)) - margin.y || y > Math.max(...rects.map((r) => r.bottom)) + margin.y;
}

function OptionRowsList({ title, options, value, onSelect }: { title: string; options: OptionItem[]; value?: string; onSelect: (id: string) => void }) {
  const t = useT();
  const { shown, remaining, listRef, sentinelRef, loadMore } = usePagedOptions(options, value, true);
  return (
    <div ref={listRef} role="radiogroup" aria-label={title} className="options-list">
      {shown.map((o) => <Fragment key={o.id}>{o.heading && <p className="options-group">{o.heading}</p>}<Row item={o} selected={o.id === value} onSelect={onSelect} /></Fragment>)}
      {remaining > 0 && (
        <div ref={sentinelRef} style={{ display: "flex", justifyContent: "center", padding: "0.375rem 0" }}>
          <button type="button" className="options-item" onClick={loadMore}>{t("player.sources.showMoreLeft", { count: remaining })}</button>
        </div>
      )}
    </div>
  );
}

function Row({ item: o, selected, onSelect }: { item: OptionItem; selected: boolean; onSelect: (id: string) => void }) {
  const t = useT();
  const press = useSourceRowPress({ onPick: () => onSelect(o.id), onInfo: (a) => o.onInfo?.(a), onMenu: o.onMenu });
  const markedLastUsed = !selected && !!o.lastUsed;
  const row = (
    <button
      role="radio" aria-checked={selected} disabled={o.disabled} className="options-item"
      data-rich={!!(o.detail || o.lastUsed || o.thumbnail)} data-ready={o.ready} data-last-used={markedLastUsed ? "" : undefined} data-hold-ok={o.onInfo && o.onMenu ? true : undefined}
      title={o.note} onClick={() => onSelect(o.id)} {...(o.onInfo ? press : {})}
    >
      <span className="options-check" aria-hidden>{selected ? <Check size={20} strokeWidth={2.5} /> : markedLastUsed ? <LastUsed size={18} /> : o.ready === "yes" ? <Instant size={17} fill="currentColor" strokeWidth={0} /> : null}</span>
      {o.thumbnail !== undefined && (
        <span className="options-thumb" data-unwatched={o.unwatched || undefined} aria-hidden>
          <Still src={o.thumbnail} />
          {o.progress != null && o.progress > 0 && <span className="options-progress"><span style={{ transform: `scaleX(${o.progress})` }} /></span>}
        </span>
      )}
      <span className="options-text">
        {markedLastUsed && <span className="options-overline">{o.lastUsed}</span>}
        <span className="options-label">{o.label}</span>
        {o.detail && <span className="options-detail">{o.detail}</span>}
      </span>
      {o.badge && (
        <span className="options-badge" data-tone={o.badge.tone} data-icon={!!o.badge.icon} title={o.badge.icon ? o.badge.text : undefined} aria-label={o.badge.icon ? o.badge.text : undefined}>
          {o.badge.icon ?? o.badge.text}
        </span>
      )}
    </button>
  );
  if (!o.onInfo || o.onMenu) return row;
  return (
    <div className="options-item-wrap">
      {row}
      <Tip content={t("player.sources.infoAria")} side="left">
        <button className="options-info" aria-label={t("player.sources.infoAria")} onPointerDown={(e) => e.stopPropagation()} onClick={(e) => { e.stopPropagation(); o.onInfo?.(e.currentTarget.previousElementSibling as HTMLElement); }}>
          <Info size={20} />
        </button>
      </Tip>
    </div>
  );
}

const collectItems = (scope: ParentNode): HTMLElement[] => [
  ...new Set([...scope.querySelectorAll<HTMLElement>(ITEM_SELECTOR)].map((el) =>
    el.classList.contains("sub-swatch-custom") ? (el.querySelector<HTMLElement>("input:not(:disabled)") ?? el) : el)),
];
const hGroupOf = (el: Element | null): HTMLElement | null => {
  const g = el?.closest<HTMLElement>(HGROUP_SELECTOR) ?? null;
  return g?.classList.contains("party-stream") ? (g.parentElement?.closest<HTMLElement>(".party-buttons") ?? g) : g;
};
const entryOfGroup = (group: HTMLElement, pool: HTMLElement[]) => {
  const inGroup = pool.filter((el) => group.contains(el));
  return inGroup.find((el) => el.getAttribute("aria-checked") === "true" || el.getAttribute("aria-pressed") === "true" || el.closest('[aria-checked="true"]') !== null) ?? inGroup[0];
};

function show(el: HTMLElement | undefined) {
  if (!el) return;
  el.focus({ preventScroll: true });
  const list = el.closest<HTMLElement>(".options-list");
  if (list) list.scrollTo({ top: topIn(list, el) - list.clientHeight / 2 + el.offsetHeight / 2, behavior: prefersReducedMotion() ? "auto" : "smooth" });
}

function moveFocus(root: HTMLElement | null, key: string) {
  if (!root) return;
  const active = document.activeElement as HTMLElement | null;
  const columns = [...root.querySelectorAll<HTMLElement>(".options-column")];
  if (!columns.length) return;
  const tabsEl = root.querySelector<HTMLElement>(".options-tabs");
  const ci = Math.max(0, columns.findIndex((c) => c.contains(active)));
  const column = columns[ci];
  const head = [...column.querySelectorAll<HTMLElement>(".options-head :is(button, .select-trigger):not(:disabled)")];
  const items = collectItems(column);
  const hi = head.indexOf(active as HTMLElement);
  const horizontal = key === "ArrowLeft" || key === "ArrowRight";
  const step = key === "ArrowDown" || key === "ArrowRight" ? 1 : -1;
  const enterFirst = () => { const f = items[0], fg = f ? hGroupOf(f) : null; show(fg ? entryOfGroup(fg, items) : f); };

  if (tabsEl && active && tabsEl.contains(active)) return key === "ArrowDown" ? (head.length ? head[0].focus() : enterFirst()) : undefined;

  const rail = column.querySelector<HTMLElement>(".episode-rail");
  if (rail) {
    const mains = [...rail.querySelectorAll<HTMLElement>(".episode-rail-main:not(:disabled)")];
    const card = active?.closest<HTMLElement>(".episode-rail-card");
    if (card && rail.contains(card)) {
      const main = card.querySelector<HTMLElement>(".episode-rail-main");
      if (horizontal) return mains[mains.indexOf(main!) + step]?.focus({ preventScroll: true });
      if (active !== main) return key === "ArrowUp" ? main?.focus({ preventScroll: true }) : undefined;
      return key === "ArrowDown" ? card.querySelector<HTMLElement>(".episode-rail-download")?.focus({ preventScroll: true }) : head[0]?.focus();
    }
    if (key === "ArrowDown" || (horizontal && hi < 0)) {
      const inset = railInset(rail);
      return (mains.find((m) => m.closest<HTMLElement>(".episode-rail-card")!.offsetLeft - inset >= rail.scrollLeft - 1) ?? mains[0])?.focus({ preventScroll: true });
    }
  }

  if (hi >= 0) {
    const row = active!.closest(".srcf-chiprow");
    if (row) {
      const inRow = head.filter((el) => row.contains(el));
      if (horizontal) return inRow[inRow.indexOf(active!) + step]?.focus();
      const next = nearest(active!, head.filter((el) => !row.contains(el)), key === "ArrowDown" ? "down" : "up");
      if (next) return next.focus();
    } else if (horizontal && head[hi + step]) return head[hi + step].focus();
    if (key === "ArrowUp" && tabsEl) return tabsEl.querySelector<HTMLElement>('[aria-checked="true"], button')?.focus();
    if (key === "ArrowDown") return enterFirst();
    if (!horizontal) return;
  }

  const group = active && column.contains(active) ? hGroupOf(active) : null;
  if (horizontal) {
    if (group) {
      const inGroup = items.filter((el) => group.contains(el));
      const gi = inGroup.indexOf(active!);
      if (gi >= 0 && inGroup[gi + step]) return show(inGroup[gi + step]);
    }
    const target = columns[ci + step];
    if (!target) return;
    const checked = target.querySelector<HTMLElement>('.options-list [aria-checked="true"]');
    const resolved = checked?.classList.contains("sub-swatch-custom") ? (checked.querySelector<HTMLElement>("input:not(:disabled)") ?? checked) : checked;
    return show(resolved ?? collectItems(target)[0]);
  }

  const i = items.indexOf(active as HTMLElement);
  let nextIdx = i + step;
  if (group && i >= 0) {
    const inGroup = items.filter((el) => group.contains(el));
    nextIdx = items.indexOf(step > 0 ? inGroup.at(-1)! : inGroup[0]!) + step;
  }
  if ((i < 0 ? step < 0 : nextIdx < 0) && (head.length || tabsEl)) {
    if (head.length) {
      const last = [...column.querySelectorAll(".options-head .srcf-chiprow")].at(-1);
      const pool = last ? head.filter((el) => last.contains(el)) : head;
      return (pool.find((el) => el.getAttribute("aria-pressed") === "true") ?? pool[0]).focus();
    }
    return tabsEl?.querySelector<HTMLElement>('[aria-checked="true"], button')?.focus();
  }
  if (!items.length) return;
  const candidate = items[i < 0 ? (step > 0 ? 0 : items.length - 1) : Math.min(items.length - 1, Math.max(0, nextIdx))];
  const cg = candidate ? hGroupOf(candidate) : null;
  show(cg && cg !== group ? entryOfGroup(cg, items) : candidate);
}
