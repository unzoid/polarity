import "../styles/detail.css";
import "./title-family.css";
import { Dialog, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Tip } from "../components/ui/Tooltip";
import { memo, useLayoutEffect, useRef } from "react";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import type { Entry } from "../lib/router";
import { IconBack, IconClose } from "../phone/icons";
import { liveOrigin, type Origin } from "../phone/origin";
import { contentScale, easeOutSamples, ghostFrame, lerpRect, play, ramp, reduced, samples, type Rect } from "./motion";
import { AnimeView, TitleView } from "./TitleView";

/** Snappy compositor-only timings for opening and closing the dialog on desktop. */
const DESK_OPEN_MS = 260;
const DESK_OPEN_OMEGA = 24;
const DESK_CLOSE_MS = 190;
const DESK_CLOSE_TAU = 44;
const DESK_SAMPLES = 24;
const FALLBACK_EASE = "cubic-bezier(0.22, 1, 0.36, 1)";
const CLOSE_EASE = "cubic-bezier(0.23, 1, 0.32, 1)";

const rectOf = (el: Element): Rect => {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, w: r.width, h: r.height };
};

/** Compositor-only transform moving/scaling the dialog box from `S` to `r` (no main-thread `borderRadius`). */
function boxTransform(r: Rect, S: Rect) {
  const sx = r.w / S.w;
  const sy = r.h / S.h;
  return `translate3d(${(r.x - S.x).toFixed(2)}px, ${(r.y - S.y).toFixed(2)}px, 0) scale(${sx.toFixed(5)}, ${sy.toFixed(5)})`;
}

/**
 * A run of titles in one dialog (a title, and those opened from its More Like This): the top one shows, the ones under
 * it keep their place for Back. The whole dialog sheet (backdrop, logo, and body together) expands as one unified card
 * out of the poster that opened it and contracts back into it on close, or rises cleanly when opened without an origin.
 */
export const TitleDialog = memo(function TitleDialog({
  entries,
  leaving,
  suspended = false,
  origin,
  z,
  onGone,
  onClose,
  onBack,
}: {
  entries: Entry[];
  leaving: boolean;
  suspended?: boolean;
  origin?: Origin;
  z: number;
  onGone: () => void;
  onClose: () => void;
  onBack: () => void;
}) {
  const layer = useRef<HTMLDivElement>(null);
  const scrim = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const buttons = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLDivElement>(null);
  const ghostImg = useRef<HTMLImageElement>(null);
  const running = useRef<Animation[]>([]);
  const restRect = useRef<Rect | null>(null);
  const top = entries[entries.length - 1];
  const stage = () => document.querySelector<HTMLElement>(".dk-stage");

  const stop = () => {
    running.current.forEach((a) => a.cancel());
    running.current = [];
  };
  const track = (...list: (Animation | undefined)[]) => {
    for (const a of list) if (a) running.current.push(a);
  };

  // Opening: expand the entire dialog sheet (backdrop + content together) out of the clicked card.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // Read layout strictly BEFORE any DOM attribute/style write to prevent forced synchronous layout.
    const S = rectOf(el);
    restRect.current = S;
    const page = stage();
    page?.setAttribute("data-recede", "");
    const cleanupRecede = () => {
      const p = stage();
      if (p && !document.querySelector(".dk-layer:not([data-leaving])")) p.removeAttribute("data-recede");
    };
    if (reduced()) return cleanupRecede;

    const from = origin && origin.w > 0 && origin.h > 0 && S.w > 0 && S.h > 0 ? origin : undefined;
    if (from) {
      const frames = samples(DESK_OPEN_OMEGA, DESK_OPEN_MS, DESK_SAMPLES);
      const P: Rect = { x: from.x, y: from.y, w: from.w, h: from.h };
      track(
        play(
          el,
          frames.map(({ offset, p }) => ({
            offset,
            transform: boxTransform(lerpRect(P, S, p), S),
          })),
          DESK_OPEN_MS,
        ),
        play(
          content.current,
          frames.map(({ offset, t, p }) => ({
            offset,
            opacity: ramp(t, 40, 140, 0, 1),
            transform: contentScale(lerpRect(P, S, p), S),
          })),
          DESK_OPEN_MS,
        ),
        play(
          buttons.current,
          frames.map(({ offset, t, p }) => ({
            offset,
            opacity: ramp(t, 90, 180, 0, 1),
            transform: contentScale(lerpRect(P, S, p), S),
          })),
          DESK_OPEN_MS,
        ),
        play(
          surface.current,
          frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 90, 180, 1, 0) })),
          DESK_OPEN_MS,
        ),
        from.src
          ? play(
              ghost.current,
              frames.map(({ offset, t, p }) => ({
                offset,
                opacity: ramp(t, 35, 130, 1, 0),
                transform: ghostFrame(lerpRect(P, S, p), S, P),
              })),
              DESK_OPEN_MS,
            )
          : undefined,
        play(
          scrim.current,
          frames.map(({ offset, p }) => ({ offset, opacity: Math.min(1, p * 1.35) })),
          DESK_OPEN_MS,
        ),
      );
    } else {
      track(
        scrim.current?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 180, easing: "ease-out", fill: "forwards" }),
        el.animate(
          [
            { opacity: 0, transform: "translate3d(0, 16px, 0) scale(0.97)" },
            { opacity: 1, transform: "translate3d(0, 0, 0) scale(1)" },
          ],
          { duration: 220, easing: FALLBACK_EASE, fill: "forwards" },
        ),
      );
    }

    const all = running.current;
    void Promise.all(all.map((a) => a.finished))
      .then(() => {
        // Done: hand back cleanly to CSS so no lingering transform stacking context stays at rest.
        all.forEach((a) => a.cancel());
        running.current = [];
      })
      .catch(() => {});

    return () => {
      stop();
      cleanupRecede();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Closing: contract the unified dialog back into its card slot (surviving mid-open interruption).
  useLayoutEffect(() => {
    if (!leaving) return;
    const el = box.current;
    if (!el) return onGone();
    const isReduced = reduced();
    // Perform ALL layout/style reads BEFORE any DOM write or animation cancellation to avoid forced reflows.
    const currentRect = rectOf(el);
    const currentOpacity = parseFloat(getComputedStyle(scrim.current ?? el).opacity) || 1;
    const to = isReduced ? undefined : liveOrigin(origin);
    stop();
    const S = restRect.current ?? currentRect;
    const fromRect = currentRect.w > 0 && currentRect.h > 0 ? currentRect : S;
    const page = stage();
    if (page && !document.querySelector(".dk-layer:not([data-leaving])")) page.removeAttribute("data-recede");
    if (isReduced) return onGone();

    const anims: (Animation | undefined)[] = [];
    if (to && to.w > 0 && to.h > 0 && S.w > 0 && S.h > 0) {
      to.el!.style.visibility = "hidden";
      if (ghost.current) {
        ghost.current.style.width = `${to.w}px`;
        ghost.current.style.height = `${to.h}px`;
      }
      if (ghostImg.current) {
        if (to.src && ghostImg.current.src !== to.src) ghostImg.current.src = to.src;
        ghostImg.current.style.objectPosition = to.objectPosition ?? "";
      }
      const frames = easeOutSamples(DESK_CLOSE_TAU, DESK_CLOSE_MS, DESK_SAMPLES);
      const P: Rect = { x: to.x, y: to.y, w: to.w, h: to.h };
      anims.push(
        play(
          el,
          frames.map(({ offset, p }) => ({
            offset,
            transform: boxTransform(lerpRect(fromRect, P, p), S),
          })),
          DESK_CLOSE_MS,
        ),
        play(
          content.current,
          frames.map(({ offset, t, p }) => ({
            offset,
            opacity: ramp(t, 0, 75, 1, 0),
            transform: contentScale(lerpRect(fromRect, P, p), S),
          })),
          DESK_CLOSE_MS,
        ),
        play(
          buttons.current,
          frames.map(({ offset, t, p }) => ({
            offset,
            opacity: ramp(t, 0, 50, 1, 0),
            transform: contentScale(lerpRect(fromRect, P, p), S),
          })),
          DESK_CLOSE_MS,
        ),
        play(
          surface.current,
          frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 70, 0, 1) })),
          DESK_CLOSE_MS,
        ),
        to.src
          ? play(
              ghost.current,
              frames.map(({ offset, t, p }) => ({
                offset,
                opacity: ramp(t, 15, 90, 0, 1),
                transform: ghostFrame(lerpRect(fromRect, P, p), S, P),
              })),
              DESK_CLOSE_MS,
            )
          : undefined,
        play(
          scrim.current,
          frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 150, currentOpacity, 0) })),
          DESK_CLOSE_MS,
        ),
      );
    } else {
      anims.push(
        el.animate(
          [
            { opacity: 1, transform: "translate3d(0, 0, 0) scale(1)" },
            { opacity: 0, transform: "translate3d(0, 14px, 0) scale(0.97)" },
          ],
          { duration: 170, easing: CLOSE_EASE, fill: "forwards" },
        ),
        scrim.current?.animate([{ opacity: currentOpacity }, { opacity: 0 }], { duration: 170, easing: CLOSE_EASE, fill: "forwards" }),
      );
    }

    const list = anims.filter((a): a is Animation => !!a);
    void Promise.all(list.map((a) => a.finished))
      .catch(() => {})
      .then(() => {
        if (to?.el) {
          // The card is back in its row: its own logo, shade and progress fade in over the art the dialog left.
          const overlays = [
            ...to.el.querySelectorAll<HTMLElement>(".dk-cw-shade, .dk-cw-brand, .dk-cw-foot, .dk-lc-shade, .dk-lc-body, .dk-bb-shade, .dk-bb-body, .dk-progress"),
          ];
          to.el.style.visibility = "";
          for (const o of overlays) {
            const isShade = /-shade\b|dk-progress/.test(o.className);
            o.animate(
              isShade
                ? [{ opacity: 0 }, { opacity: 1 }]
                : [{ opacity: 0, transform: "translate3d(0, 5px, 0)" }, { opacity: 1, transform: "translate3d(0, 0, 0)" }],
              { duration: 180, easing: FALLBACK_EASE },
            );
          }
        }
        onGone();
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);

  // A title opened from another, or Back to it: crisp compositor-only fade + subtle rise, at its top.
  const shownKey = useRef(top.key);
  useLayoutEffect(() => {
    if (shownKey.current === top.key) return;
    shownKey.current = top.key;
    const pageEl = content.current?.querySelector<HTMLElement>(`[data-entry="${top.key}"]`);
    pageEl?.animate(
      [
        { opacity: 0, transform: "translate3d(0, 8px, 0)" },
        { opacity: 1, transform: "translate3d(0, 0, 0)" },
      ],
      { duration: reduced() ? 1 : 200, easing: FALLBACK_EASE },
    );
    content.current?.scrollTo({ top: 0 });
  }, [top.key]);

  const name = (top.route.name === "detail" && top.route.preview?.name) || "Title";
  const stacked = entries.length > 1;
  const close = (
    <Tip content="Close" shortcut="Esc" side="bottom">
      <DialogClose className="dk-round" aria-label="Close">
        <IconClose size={20} stroke={2.2} />
      </DialogClose>
    </Tip>
  );
  return (
    <div className="dk-layer" ref={layer} style={{ zIndex: z }} data-leaving={leaving || undefined}>
      {leaving && <div className="dk-catch" aria-hidden />}
      <div className="dk-scrim" ref={scrim} onClick={onClose} aria-hidden />
      <Dialog open={!suspended} modal={false} closeOnOutsidePress={false} onOpenChange={(open) => !open && !leaving && !suspended && onClose()}>
        <DialogContent inline keepMounted className="dk-dlg-frame" initialFocus="content">
          <DialogTitle className="dk-sr">{name}</DialogTitle>
          <div className="dk-dlg" ref={box} inert={leaving || undefined} data-anime={top.route.name === "anime-detail" || undefined} data-stack={stacked || undefined}>
            <div className="dk-dlg-surface" ref={surface} aria-hidden />
            <div className="dk-dlg-content" ref={content}>
              {entries.map((e) => {
                const r = e.route;
                const isTop = e === top;
                return (
                  <div key={e.key} className="dk-dlg-page" data-entry={e.key} data-top={isTop || undefined} inert={!isTop || undefined}>
                    <ErrorBoundary where={r.name === "anime-detail" ? "anime title" : "title"} action={{ label: "Close", onClick: onClose }}>
                      {r.name === "detail" && <TitleView type={r.type} id={r.id} preview={r.preview} episode={r.episode} season={r.season} top={isTop && !leaving} />}
                      {r.name === "anime-detail" && <AnimeView id={r.id} preview={r.preview} top={isTop && !leaving} />}
                    </ErrorBoundary>
                  </div>
                );
              })}
            </div>
            {/* Family's header: Close at the top left; deeper in, Back there and Close at the other end. */}
            <div className="dk-dlg-buttons scheme-dark" ref={buttons}>
              {stacked ? (
                <>
                  <Tip content="Back" shortcut="Esc" side="bottom">
                    <button type="button" className="dk-round" aria-label="Back" onClick={onBack}>
                      <IconBack size={20} stroke={2.2} />
                    </button>
                  </Tip>
                  <span className="dk-flex" />
                  {close}
                </>
              ) : (
                close
              )}
            </div>
            {origin && (
              <div className="dk-dlg-ghost" ref={ghost} aria-hidden style={{ width: origin.w, height: origin.h }}>
                <img
                  ref={ghostImg}
                  src={origin.src}
                  alt=""
                  decoding="async"
                  style={origin.objectPosition ? { objectPosition: origin.objectPosition } : undefined}
                />
              </div>
            )}
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
});
