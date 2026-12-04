import "../styles/detail.css";
import { memo, startTransition, useCallback, useLayoutEffect, useRef, useState } from "react";
import { freezeMovingScrollers, playCardClose, playCardOpen, reduced, unpose, useAnimationTracker, useSheetDragDismiss, useStackedEntryTransition, type Rect } from "../components/shared/title/cardMotion";
import type { Entry } from "../lib/router";
import { CLOSE_MS, CLOSE_TAU } from "./motion";
import { liveOrigin, type Origin } from "./origin";
import { SheetSettled } from "./sheetSettled";
import { AnimeBody, TitleBody } from "./TitleBody";

const DIM = 0.8;
const SNAP_EASE = "cubic-bezier(0.23, 1, 0.32, 1)";

/** A run of titles in one phone sheet with card-origin zoom and pull-to-dismiss gesture. */
export function TitleSheet({
  entries, leaving, playing = false, origin, z, onGone, onClose, onBack,
}: {
  entries: Entry[]; leaving: boolean; playing?: boolean; origin?: Origin; z: number;
  onGone: () => void; onClose: () => void; onBack: () => void;
}) {
  const layer = useRef<HTMLDivElement>(null), scrim = useRef<HTMLDivElement>(null), sheet = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLImageElement>(null), content = useRef<HTMLDivElement>(null), surface = useRef<HTMLDivElement>(null);
  const dragged = useRef<Rect | null>(null), openedAt = useRef(0), { running, stop, track } = useAnimationTracker();
  const top = entries[entries.length - 1], [built, setBuilt] = useState(() => reduced()), [settled, setSettled] = useState(() => reduced());
  const latest = useRef({ onClose, onBack });
  useLayoutEffect(() => { latest.current = { onClose, onBack }; });
  const close = useCallback(() => latest.current.onClose(), []), back = useCallback(() => latest.current.onBack(), []);
  const rest = (): Rect => { const el = sheet.current!; return { x: 0, y: el.offsetTop, w: el.offsetWidth, h: el.offsetHeight }; };
  const els = (el: HTMLElement) => ({ box: el, content: content.current, surface: surface.current, ghost: ghost.current, scrim: scrim.current });

  useLayoutEffect(() => {
    const el = sheet.current;
    if (!el || reduced()) return;
    const list = playCardOpen(els(el), { from: origin, rest: rest(), phoneDim: DIM });
    track(...list);
    openedAt.current = performance.now();

    let go = true;
    const build = () => { if (go) startTransition(() => setBuilt(true)); go = false; };
    let frame = requestAnimationFrame(() => { frame = 0; window.setTimeout(build, 0); });
    const fallback = window.setTimeout(build, 200);
    const moves = list.filter((a) => a.id !== "hold");
    void Promise.allSettled(moves.map((a) => a.finished)).then(() => {
      moves.forEach((a) => a.cancel());
      running.current = running.current.filter((a) => !moves.includes(a));
      startTransition(() => setSettled(true));
    });
    return () => { go = false; cancelAnimationFrame(frame); window.clearTimeout(fallback); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useLayoutEffect(() => {
    if (!built || reduced() || leaving || !openedAt.current) return;
    const t = performance.now() - openedAt.current, held = running.current.filter((a) => a.id === "hold");
    const fade = (el: Element | null, from: number, to: number, at: number, ms: number) =>
      el?.animate([{ opacity: from }, { opacity: to }], { duration: ms, delay: Math.max(0, at - t), easing: "linear", fill: "both" });
    const list = [fade(content.current, 0, 1, origin ? 190 : 0, origin ? 190 : 160), origin ? fade(surface.current, 1, 0, 250, 180) : undefined, origin?.src ? fade(ghost.current, 1, 0, 120, 120) : undefined].filter((a): a is Animation => !!a);
    held.forEach((a) => a.cancel());
    running.current = running.current.filter((a) => !held.includes(a)).concat(list);
    for (const a of list) void a.finished.then(() => { a.cancel(); running.current = running.current.filter((x) => x !== a); }).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [built]);

  useLayoutEffect(() => {
    if (!leaving) return;
    const el = sheet.current;
    if (!el) return onGone();
    const S = rest(), from = dragged.current ?? S;
    dragged.current = null; stop();
    unpose(el, content.current, surface.current, ghost.current, scrim.current);
    el.querySelectorAll("video").forEach((v) => v.pause());
    if (reduced()) return onGone();
    const to = liveOrigin(origin), thaw = freezeMovingScrollers(to?.el);
    if (to) to.el!.style.visibility = "hidden";
    const list = playCardClose(els(el), { fromRect: from, to, rest: S, ms: CLOSE_MS, tau: CLOSE_TAU, scrimFrom: DIM, scrimEndMs: 200, contentEndMs: 150, surfaceEndMs: 120, ghostFade: [40, 170] });
    track(...list);
    void Promise.allSettled(list.map((a) => a.finished)).then(() => { if (to?.el) to.el.style.visibility = ""; thaw(); onGone(); });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);

  useStackedEntryTransition(content, top.key, { keyframes: [{ opacity: 0 }, { opacity: 0, offset: 0.3 }, { opacity: 1 }], duration: 280, easing: SNAP_EASE, scrollChild: ".ps-scroll" });
  useSheetDragDismiss(sheet, scrim, leaving, dragged, stop, close, DIM);

  return (
    <div className="ps-layer" ref={layer} style={{ zIndex: z }} data-leaving={leaving || undefined}>
      {leaving && <div className="ps-catch" aria-hidden />}
      <div className="ps-scrim" ref={scrim} onClick={close} aria-hidden />
      <div className="ps-sheet" ref={sheet} role="dialog" aria-modal aria-label={(top.route.name === "detail" && top.route.preview?.name) || "Title"} data-anime={top.route.name === "anime-detail" || undefined}>
        <div className="ps-surface" ref={surface} aria-hidden />
        <div className="ps-content" ref={content}>
          <SheetSettled.Provider value={settled}>
            {built && entries.map((e, i) => <SheetPage key={e.key} entry={e} isTop={e === top} active={e === top && !playing} onClose={close} onBack={i > 0 ? back : undefined} />)}
          </SheetSettled.Provider>
        </div>
        {origin?.src && <img className="ps-ghost" ref={ghost} src={origin.src} alt="" aria-hidden decoding="sync" style={{ width: origin.w, height: origin.h }} />}
      </div>
    </div>
  );
}

const SheetPage = memo(function SheetPage({ entry, isTop, active, onClose, onBack }: { entry: Entry; isTop: boolean; active: boolean; onClose: () => void; onBack?: () => void }) {
  const r = entry.route;
  return (
    <div className="ps-page" data-entry={entry.key} data-top={isTop || undefined} inert={!isTop || undefined}>
      {r.name === "detail" && <TitleBody type={r.type} id={r.id} preview={r.preview} episode={r.episode} season={r.season} top={active} onClose={onClose} onBack={onBack} />}
      {r.name === "anime-detail" && <AnimeBody id={r.id} preview={r.preview} top={active} onClose={onClose} onBack={onBack} />}
    </div>
  );
});
