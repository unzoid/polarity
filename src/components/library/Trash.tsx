import "../../styles/trash.css";
import { memo, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useT } from "../../lib/i18n";
import { prefersReducedMotion } from "../../lib/ui";
import { ArrowLeft, Check, CheckAll, Trash } from "../icons";
import { Tip } from "../ui/Tooltip";

export interface Selection {
  selecting: boolean;
  selected: string[];
  isSelected: (id: string) => boolean;
  toggle: (id: string) => void;
  toggleAll: () => void;
  allSelected: boolean;
  start: (first?: string) => void;
  stop: () => void;
}

export function useSelection(ids: readonly string[]): Selection {
  const [selecting, setSelecting] = useState(false);
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set());
  const selected = useMemo(() => ids.filter((id) => picked.has(id)), [ids, picked]);
  const allSelected = ids.length > 0 && selected.length === ids.length;
  const idsRef = useRef(ids);
  idsRef.current = ids;
  const allSelectedRef = useRef(allSelected);
  allSelectedRef.current = allSelected;

  const isSelected = useCallback((id: string) => picked.has(id), [picked]);
  const toggle = useCallback(
    (id: string) =>
      setPicked((p) => {
        const next = new Set(p);
        if (!next.delete(id)) next.add(id);
        return next;
      }),
    [],
  );
  const toggleAll = useCallback(() => {
    setPicked(allSelectedRef.current ? new Set() : new Set(idsRef.current));
  }, []);
  const start = useCallback((first?: string) => {
    setPicked(new Set(first ? [first] : []));
    setSelecting(true);
  }, []);
  const stop = useCallback(() => {
    setSelecting(false);
    setPicked(new Set());
  }, []);

  return useMemo(
    () => ({
      selecting,
      selected,
      isSelected,
      toggle,
      toggleAll,
      allSelected,
      start,
      stop,
    }),
    [selecting, selected, isSelected, toggle, toggleAll, allSelected, start, stop],
  );
}

const SelectableInner = memo(function SelectableInner({
  id,
  label,
  selecting,
  on,
  toggle,
  start,
  className,
  children,
}: {
  id: string;
  label: string;
  selecting: boolean;
  on: boolean;
  toggle: (id: string) => void;
  start: (first?: string) => void;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={className ? `selectable ${className}` : "selectable"}
      data-trash-key={id}
      data-selecting={selecting || undefined}
      data-selected={on || undefined}
      // Shift-click a tile: into selection with it picked, instead of opening it.
      onClickCapture={(e) => {
        if (selecting || !e.shiftKey) return;
        e.preventDefault();
        e.stopPropagation();
        start(id);
      }}
    >
      <div className="selectable-body" inert={selecting || undefined}>
        {children}
      </div>
      {selecting && (
        <button
          type="button"
          role="checkbox"
          aria-checked={on}
          aria-label={label}
          className="selectable-hit"
          onClick={() => toggle(id)}
        >
          <span className="select-check" data-on={on || undefined} aria-hidden>
            <Check size={14} strokeWidth={3} />
          </span>
        </button>
      )}
    </div>
  );
});

export function Selectable({ id, label, selection, className, children }: { id: string; label: string; selection: Selection; className?: string; children: ReactNode }) {
  const on = selection.selecting && selection.isSelected(id);
  return (
    <SelectableInner
      id={id}
      label={label}
      selecting={selection.selecting}
      on={on}
      toggle={selection.toggle}
      start={selection.start}
      className={className}
    >
      {children}
    </SelectableInner>
  );
}

export function SelectButton({ selection, className, disabled }: { selection: Selection; className: string; disabled?: boolean }) {
  const t = useT();
  const label = selection.selecting ? t("common.done") : t("library.select.button");
  return (
    <Tip content={label} shortcut="Shift" side="bottom" disabled={disabled}>
      <button type="button" className={className} disabled={disabled} aria-keyshortcuts="Shift" onClick={() => (selection.selecting ? selection.stop() : selection.start())}>{label}</button>
    </Tip>
  );
}

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const isTyping = (t: Element | null) => t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));

export function TrashFlow({ selection, scope, noun, verb, title, body, note, selectedLabel, emptyPrompt, actionLabel, onDelete }: {
  selection: Selection; scope: RefObject<HTMLElement | null>; noun?: readonly [one: string, many: string];
  verb: "Delete" | "Remove"; title: string | ((n: number) => string); body: string | ((n: number) => string);
  note?: string; selectedLabel?: (n: number) => string; emptyPrompt?: string; actionLabel?: (n: number) => string; onDelete: (ids: string[]) => void;
}) {
  const t = useT();
  const [confirming, setConfirming] = useState<string[] | null>(null);
  const n = selection.selected.length;
  const refs = useRef({ selection, confirming });
  refs.current = { selection, confirming };

  useEffect(() => {
    if (!selection.selecting) return;
    const check = () => scope.current?.closest("[inert]") && refs.current.selection.stop();
    const mo = new MutationObserver(check);
    // Observe only the ancestor chain of `scope` (starting at `.page` if present) without a document-wide subtree observer.
    let node: HTMLElement | null = scope.current;
    if (node) {
      while (node && node !== document.body) {
        mo.observe(node, { attributes: true, attributeFilter: ["inert"] });
        node = node.parentElement;
      }
    } else {
      mo.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["inert"] });
    }
    return () => mo.disconnect();
  }, [selection.selecting, scope]);

  useEffect(() => {
    let tap = false;
    const down = (e: KeyboardEvent) => { if (!e.repeat) tap = e.key === "Shift" && !e.ctrlKey && !e.altKey && !e.metaKey && !isTyping(e.target as Element); };
    const up = (e: KeyboardEvent) => {
      if (e.key !== "Shift" || !tap) return;
      tap = false;
      const s = scope.current, { selection: sel, confirming: c } = refs.current;
      if (s?.isConnected && !s.closest("[inert]") && !c && !isTyping(document.activeElement)) sel.selecting ? sel.stop() : sel.start();
    };
    const cancel = () => (tap = false);
    const list: [string, EventListener, boolean?][] = [["keydown", down as EventListener, true], ["keyup", up as EventListener, true], ["pointerdown", cancel, true], ["blur", cancel]];
    for (const [ev, fn, capPhase] of list) window.addEventListener(ev, fn, capPhase);
    return () => { for (const [ev, fn, capPhase] of list) window.removeEventListener(ev, fn, capPhase); };
  }, [scope]);

  useEscape(selection.selecting && !confirming, selection.stop);
  const verbLabel = verb === "Delete" ? t("common.delete") : t("common.remove");
  const fallbackNoun = noun ?? ["item", "items"];
  const what = (k: number) => `${k} ${k === 1 ? fallbackNoun[0] : fallbackNoun[1]}`;
  const statusText = n ? (selectedLabel ? selectedLabel(n) : `${what(n)} selected`) : (emptyPrompt ?? `Select ${fallbackNoun[1]}`);
  const actionFor = (k: number) => (actionLabel ? actionLabel(k) : `${verbLabel} ${k} ${cap(k === 1 ? fallbackNoun[0] : fallbackNoun[1])}`);
  const resolve = (v: string | ((k: number) => string), k: number) => (typeof v === "function" ? v(k) : v);

  return (
    <>
      {selection.selecting && createPortal(
        <div className="select-bar" role="toolbar" aria-label={t("library.select.toolbarAria")} data-paused={!!confirming || undefined}>
          <span className="select-bar-status" aria-live="polite">{statusText}</span>
          <button type="button" className="select-key" onClick={selection.stop}><ArrowLeft size={22} strokeWidth={2} /><span>{t("common.back")}</span></button>
          <button type="button" className="select-key" aria-pressed={selection.allSelected} onClick={selection.toggleAll}>
            <CheckAll size={22} strokeWidth={1.8} /><span>{selection.allSelected ? t("library.select.deselectAll") : t("library.select.selectAll")}</span>
          </button>
          <button type="button" className="select-key" aria-label={actionFor(n)} disabled={!n} onClick={() => n && setConfirming(selection.selected)}>
            <span className="select-key-glyph"><Trash size={22} strokeWidth={1.8} />{n > 0 && <b className="select-key-count tabular" key={n}>{n}</b>}</span>
            <span>{verbLabel}</span>
          </button>
        </div>,
        document.body,
      )}
      {confirming && (
        <TrashConfirm
          keys={confirming}
          scope={scope}
          title={resolve(title, confirming.length)}
          body={resolve(body, confirming.length)}
          note={note}
          action={actionFor(confirming.length)}
          onConfirm={() => onDelete(confirming)}
          onClosed={(done) => { setConfirming(null); if (done) selection.stop(); }}
        />
      )}
    </>
  );
}

function useEscape(on: boolean, fn: () => void) {
  const latest = useRef(fn);
  latest.current = fn;
  useEffect(() => {
    if (!on) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault(); e.stopPropagation(); latest.current();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [on]);
}

const FAN = [{ dx: -2, dy: 0, r: -2.5 }, { dx: 26, dy: -10, r: 8 }, { dx: -26, dy: -5, r: -9 }] as const;
const CARD_W = 104, BIN_W = 176, BIN_H = 196, RIM_Y = 14, FLOOR_Y = 182, ABOVE_RIM = 0.44;
const FLY_OMEGA = 15, FLY_MS = 620, SINK_MS = 400, EXIT_AT = 560, EXIT_MS = 320;
const FLY_DELAY = [0, 40, 70], SINK_DELAY = [70, 35, 0], EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";
const binScale = (stage: DOMRect) => stage.width / BIN_W;
const spring = (t: number) => { const u = (FLY_OMEGA * t) / 1000; return 1 - (1 + u) * Math.exp(-u); };

interface Flight { card: HTMLElement; source: HTMLElement; home: string; rest: string; dx: number; top: number; h: number; anim?: Animation }

function cloneScaled(el: HTMLElement, w: number, h: number, k: number, extra: Partial<CSSStyleDeclaration>) {
  const copy = el.cloneNode(true) as HTMLElement;
  copy.removeAttribute("id");
  Object.assign(copy.style, { width: `${w}px`, height: `${h}px`, transform: `scale(${k})`, transformOrigin: "0 0", transition: "none", ...extra });
  return copy;
}

function buildFlight(source: HTMLElement, i: number, cx: number, rim: number, b: number, quiet: boolean): Flight {
  const art = source.querySelector<HTMLElement>(".card-frame") ?? source;
  const r = art.getBoundingClientRect();
  const cardW = CARD_W * b, k = cardW / r.width, h = r.height * k;
  const f = FAN[i], dx = f.dx * b, left = cx - cardW / 2 + dx, top = rim - ABOVE_RIM * h + f.dy * b;
  const card = Object.assign(document.createElement("div"), { className: "trash-card" });
  Object.assign(card.style, { left: `${left}px`, top: `${top}px`, width: `${cardW}px`, height: `${h}px`, borderRadius: `${(parseFloat(getComputedStyle(art).borderTopLeftRadius) || 10) * k}px` });
  const clip = Object.assign(document.createElement("div"), { className: "trash-card-art" });
  clip.append(cloneScaled(art, r.width, r.height, k, { scale: "none" }));
  card.append(clip);

  const check = source.querySelector<HTMLElement>(".select-check");
  if (check) {
    const c = check.getBoundingClientRect();
    card.append(cloneScaled(check, c.width, c.height, k, { left: `${(c.left - r.left) * k}px`, top: `${(c.top - r.top) * k}px`, right: "auto", animation: "none" }));
  }

  const ox = r.left + r.width / 2 - (left + cardW / 2), oy = r.top + r.height / 2 - (top + h / 2);
  const home = `translate(${ox.toFixed(2)}px, ${oy.toFixed(2)}px) scale(${(1 / k).toFixed(4)}) rotate(0deg)`;
  const rest = `translate(0px, 0px) scale(1) rotate(${f.r}deg)`;
  const frames: Keyframe[] = Array.from({ length: 31 }, (_, j) => {
    const p = j === 30 ? 1 : spring((FLY_MS * j) / 30), lift = 28 * 4 * p * (1 - p);
    return { offset: j / 30, transform: `translate(${(ox * (1 - p)).toFixed(2)}px, ${(oy * (1 - p) - lift).toFixed(2)}px) scale(${(1 / k + (1 - 1 / k) * p).toFixed(4)}) rotate(${(f.r * p).toFixed(2)}deg)` };
  });
  source.dataset.trashAway = "";
  const anim = quiet
    ? card.animate([{ opacity: 0, transform: rest }, { opacity: 1, transform: rest }], { duration: 200, fill: "both" })
    : card.animate(frames, { duration: FLY_MS, delay: FLY_DELAY[i], easing: "linear", fill: "both" });
  return { card, source, home, rest, dx, top, h, anim };
}

function TrashConfirm({ keys, scope, title, body, note, action, onConfirm, onClosed }: {
  keys: string[]; scope: RefObject<HTMLElement | null>; title: string; body: string; note?: string; action: string;
  onConfirm: () => void; onClosed: (confirmed: boolean) => void;
}) {
  const t = useT();
  const ids = useId();
  const root = useRef<HTMLDivElement>(null), stage = useRef<HTMLDivElement>(null), layer = useRef<HTMLDivElement>(null), cancelBtn = useRef<HTMLButtonElement>(null);
  const flights = useRef<Flight[]>([]), others = useRef<HTMLElement[]>([]), phase = useRef<"open" | "confirming" | "cancelling">("open");
  const [busy, setBusy] = useState(false);
  const fading = () => [...(root.current?.querySelectorAll<HTMLElement>("[data-trash-fade]") ?? [])];

  useLayoutEffect(() => {
    const s = stage.current?.getBoundingClientRect(), quiet = prefersReducedMotion();
    const sources = keys.map((k) => scope.current?.querySelector<HTMLElement>(`[data-trash-key="${CSS.escape(k)}"]`)).filter((el): el is HTMLElement => !!el);
    const flown = sources.slice(0, FAN.length);
    others.current = sources.slice(FAN.length);
    for (const el of others.current) el.dataset.trashAway = "fade";
    if (s && layer.current) {
      const b = binScale(s);
      flights.current = flown.map((src, i) => buildFlight(src, i, s.left + s.width / 2, s.top + RIM_Y * b, b, quiet)).reverse();
      layer.current.append(...flights.current.map((f) => f.card));
    }
    for (const el of fading()) {
      const isScrim = el.classList.contains("trash-scrim"), isBin = el.dataset.trashBin !== undefined;
      const from: Keyframe = quiet || isScrim ? { opacity: 0 } : isBin ? { opacity: 0, transform: "scale(0.9)" } : { opacity: 0, transform: "translateY(10px)", filter: "blur(8px)" };
      const to: Keyframe = quiet || isScrim ? { opacity: 1 } : isBin ? { opacity: 1, transform: "none" } : { opacity: 1, transform: "none", filter: "blur(0px)" };
      el.animate([from, to], { duration: quiet ? 150 : isScrim ? 300 : 400, delay: quiet || isScrim ? 0 : Number(el.dataset.trashFade) || 0, easing: EASE_OUT, fill: "both" });
    }
    cancelBtn.current?.focus({ preventScroll: true });
    return () => { for (const el of [...flown, ...others.current]) delete el.dataset.trashAway; for (const f of flights.current) f.card.remove(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const hold = (f: Flight) => {
    if (f.anim) { f.anim.commitStyles(); f.anim.cancel(); }
    return { transform: f.card.style.transform || f.rest, opacity: f.card.style.opacity || "1" };
  };
  const leave = (ms: number) =>
    Promise.all(fading().map((el) => {
      el.getAnimations().forEach((a) => (a.commitStyles(), a.cancel()));
      const blur = el.dataset.trashBin === undefined && !el.classList.contains("trash-scrim");
      return el.animate([{ opacity: 0, ...(blur && { filter: "blur(8px)" }) }], { duration: ms, easing: "cubic-bezier(0.4, 0, 0.2, 1)", fill: "forwards" }).finished;
    }));

  const finish = (confirming: boolean) => {
    if (phase.current !== "open") return;
    phase.current = confirming ? "confirming" : "cancelling";
    setBusy(true);
    const quiet = prefersReducedMotion();
    if (!confirming) {
      for (const el of others.current) delete el.dataset.trashAway;
      const back = flights.current.map((f) => {
        const from = hold(f);
        f.anim = quiet
          ? f.card.animate([from, { opacity: 0 }], { duration: 150, fill: "forwards" })
          : f.card.animate([from, { transform: f.home, opacity: 1 }], { duration: 440, easing: "cubic-bezier(0.32, 0.72, 0, 1)", fill: "forwards" });
        return f.anim.finished.then(() => {
          f.source.style.transition = "none"; delete f.source.dataset.trashAway; void getComputedStyle(f.source).opacity; f.source.style.removeProperty("transition");
        });
      });
      return void Promise.all([...back, leave(quiet ? 150 : 280)]).then(() => onClosed(false));
    }
    const s = stage.current?.getBoundingClientRect(), n = flights.current.length;
    flights.current.forEach((f, j) => {
      const from = hold(f), sink = s ? s.top + FLOOR_Y * binScale(s) - f.h - f.top : 120;
      f.anim = quiet
        ? f.card.animate([from, { opacity: 0 }], { duration: 160, fill: "forwards" })
        : f.card.animate(
            [{ ...from, offset: 0 }, { opacity: 1, offset: 0.55 }, { transform: `translate(${-f.dx}px, ${sink.toFixed(2)}px) scale(0.96) rotate(0deg)`, opacity: 0, offset: 1 }],
            { duration: SINK_MS, delay: SINK_DELAY[n - 1 - j], easing: "cubic-bezier(0.5, 0, 0.75, 0)", fill: "forwards" },
          );
    });
    if (!quiet) {
      for (const el of root.current?.querySelectorAll<HTMLElement>("[data-trash-bin]") ?? []) {
        el.animate([{ transform: "none" }, { transform: "scale(1.035, 0.955)", offset: 0.3 }, { transform: "scale(0.99, 1.01)", offset: 0.65 }, { transform: "none" }], { duration: 420, delay: 300, easing: "ease-out", composite: "add" });
      }
    }
    window.setTimeout(() => { onConfirm(); void leave(quiet ? 150 : EXIT_MS).then(() => onClosed(true)); }, quiet ? 180 : EXIT_AT);
  };

  useEscape(true, () => finish(false));
  return createPortal(
    <div
      ref={root} className="trash-root" role="alertdialog" aria-modal="true" aria-labelledby={`${ids}-t`} aria-describedby={`${ids}-d`} data-busy={busy || undefined}
      onKeyDown={(e) => {
        if (e.key !== "Tab") return;
        const buttons = [...e.currentTarget.querySelectorAll<HTMLButtonElement>(".trash-actions button")];
        e.preventDefault();
        buttons[(buttons.indexOf(document.activeElement as HTMLButtonElement) + (e.shiftKey ? -1 : 1) + buttons.length) % buttons.length]?.focus();
      }}
    >
      <div className="trash-scrim" data-trash-fade="0" />
      <div className="trash-sheet">
        <div className="trash-head" data-trash-fade="60">
          <Trash size={22} className="trash-icon" />
          <h2 className="trash-title" id={`${ids}-t`}>{title}</h2>
          <p className="trash-body" id={`${ids}-d`}>{body}</p>
        </div>
        <BinStage stageRef={stage} id={ids} />
        <div className="trash-actions" data-trash-fade="110">
          <button type="button" className="trash-go" onClick={() => finish(true)}>{action}</button>
          <button type="button" className="trash-cancel" ref={cancelBtn} onClick={() => finish(false)}>{t("common.cancel")}</button>
        </div>
        {note && <p className="trash-note" data-trash-fade="160">{note}</p>}
      </div>
      <div className="trash-cards" ref={layer} aria-hidden />
    </div>,
    document.body,
  );
}

const RIM = { cx: 88, cy: 14, rx: 86, ry: 12 };
const BIN_FRONT = "M2 14 A86 12 0 0 0 174 14 L159.6 166 C158.8 177 152.5 182.6 142 184 Q88 191 34 184 C23.5 182.6 17.2 177 16.4 166 Z";
const BIN_ROUND_STOPS: [number, string][] = [[0, "--bin-side"], [0.16, "--bin-clear"], [0.38, "--bin-light"], [0.62, "--bin-clear"], [0.86, "--bin-clear"], [1, "--bin-side"]];
const BIN_DEPTH_STOPS: [number, string][] = [[0, "--bin-under-lip"], [0.09, "--bin-clear"], [0.72, "--bin-clear"], [1, "--bin-foot"]];
const stops = (list: [number, string][]) => list.map(([offset, color]) => <stop key={`${offset}:${color}`} offset={offset} style={{ stopColor: `var(${color})` }} />);

function BinStage({ stageRef, id }: { stageRef: RefObject<HTMLDivElement | null>; id: string }) {
  const frontClip = `trash-front-${id.replace(/[^\w-]/g, "")}`;
  return (
    <div className="trash-stage" ref={stageRef}>
      <svg className="trash-clip" width="0" height="0" aria-hidden>
        <clipPath id={frontClip} clipPathUnits="objectBoundingBox"><path d={BIN_FRONT} transform={`scale(${1 / BIN_W} ${1 / BIN_H})`} /></clipPath>
      </svg>
      <svg className="trash-bin-back" data-trash-fade="140" data-trash-bin viewBox="0 0 176 196" aria-hidden>
        <defs>
          <linearGradient id={`${id}-in`} x1="0" y1="0" x2="0" y2="1">{stops([[0, "--bin-in-far"], [1, "--bin-in-near"]])}</linearGradient>
          <filter id={`${id}-soft`} x="-30%" y="-300%" width="160%" height="700%"><feGaussianBlur stdDeviation="6" /></filter>
        </defs>
        <ellipse cx="88" cy="189" rx="62" ry="5" style={{ fill: "var(--bin-floor)" }} filter={`url(#${id}-soft)`} />
        <ellipse {...RIM} fill={`url(#${id}-in)`} />
        <path d={`M2 ${RIM.cy} A86 12 0 0 1 174 ${RIM.cy}`} fill="none" style={{ stroke: "var(--bin-lip)" }} strokeWidth="2.25" />
      </svg>
      <div className="trash-bin-front" data-trash-fade="140" data-trash-bin style={{ clipPath: `url(#${frontClip})` }}>
        <svg viewBox="0 0 176 196" aria-hidden>
          <defs>
            <linearGradient id={`${id}-round`} x1="0" y1="0" x2="1" y2="0">{stops(BIN_ROUND_STOPS)}</linearGradient>
            <linearGradient id={`${id}-depth`} x1="0" y1="0" x2="0" y2="1">{stops(BIN_DEPTH_STOPS)}</linearGradient>
          </defs>
          <path d={BIN_FRONT} style={{ fill: "var(--bin-body)" }} />
          <path d={BIN_FRONT} fill={`url(#${id}-round)`} />
          <path d={BIN_FRONT} fill={`url(#${id}-depth)`} />
          <path d={BIN_FRONT} fill="none" style={{ stroke: "var(--bin-edge)" }} strokeWidth="1" />
          <path d={`M3.5 ${RIM.cy + 2.6} A84.5 11.4 0 0 0 172.5 ${RIM.cy + 2.6}`} fill="none" style={{ stroke: "var(--bin-under-lip)" }} strokeWidth="2" />
          <path d={`M2 ${RIM.cy} A86 12 0 0 0 174 ${RIM.cy}`} fill="none" style={{ stroke: "var(--bin-lip)" }} strokeWidth="2.75" strokeLinecap="round" />
        </svg>
      </div>
    </div>
  );
}
