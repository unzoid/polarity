import "../styles/detail.css";
import "./title-family.css";
import { Dialog, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { useLayoutEffect, useRef } from "react";
import { playCardClose, playCardOpen, rectOf, reduced, useAnimationTracker, useStackedEntryTransition, type Rect } from "../components/shared/title/cardMotion";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { Tip } from "../components/ui/Tooltip";
import type { Entry } from "../lib/router";
import { IconBack, IconClose } from "../phone/icons";
import { liveOrigin, type Origin } from "../phone/origin";
import { AnimeView, TitleView } from "./TitleView";

const FALLBACK_EASE = "cubic-bezier(0.32, 0.72, 0, 1)";

/** A run of titles in one desktop dialog expanding out of the clicked card and contracting back on close. */
export function TitleDialog({
  entries, leaving, suspended = false, origin, z, onGone, onClose, onBack,
}: {
  entries: Entry[]; leaving: boolean; suspended?: boolean; origin?: Origin; z: number;
  onGone: () => void; onClose: () => void; onBack: () => void;
}) {
  const layer = useRef<HTMLDivElement>(null), scrim = useRef<HTMLDivElement>(null), box = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null), content = useRef<HTMLDivElement>(null), buttons = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLDivElement>(null), ghostImg = useRef<HTMLImageElement>(null);
  const { running, stop, track } = useAnimationTracker(), restRect = useRef<Rect | null>(null), restRadius = useRef(28);
  const top = entries[entries.length - 1];
  const stage = () => document.querySelector<HTMLElement>(".dk-stage");
  const clearRecede = () => { const p = stage(); if (p && !document.querySelector(".dk-layer:not([data-leaving])")) p.removeAttribute("data-recede"); };
  const els = (el: HTMLElement) => ({ box: el, content: content.current, surface: surface.current, ghost: ghost.current, scrim: scrim.current, buttons: buttons.current });

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    stage()?.setAttribute("data-recede", "");
    const S = rectOf(el), dlgRadius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 28;
    restRect.current = S; restRadius.current = dlgRadius;
    if (reduced()) return clearRecede;
    track(...playCardOpen(els(el), { from: origin, rest: S, desk: { dlgRadius, fallbackEase: FALLBACK_EASE } }));
    const all = running.current;
    void Promise.all(all.map((a) => a.finished)).then(() => { all.forEach((a) => a.cancel()); running.current = []; }).catch(() => {});
    return () => { stop(); clearRecede(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useLayoutEffect(() => {
    if (!leaving) return;
    const el = box.current;
    if (!el) return onGone();
    const currentRect = rectOf(el), currentOpacity = parseFloat(getComputedStyle(scrim.current ?? el).opacity) || 1;
    stop();
    const S = restRect.current ?? rectOf(el), dlgRadius = restRadius.current || parseFloat(getComputedStyle(el).borderTopLeftRadius) || 28;
    const fromRect = currentRect.w > 0 && currentRect.h > 0 ? currentRect : S;
    clearRecede();
    if (reduced()) return onGone();

    const live = liveOrigin(origin), to = live && live.w > 0 && live.h > 0 && S.w > 0 && S.h > 0 ? live : undefined;
    if (to) {
      to.el!.style.visibility = "hidden";
      if (ghost.current) { ghost.current.style.width = `${to.w}px`; ghost.current.style.height = `${to.h}px`; }
      if (ghostImg.current) { if (to.src && ghostImg.current.src !== to.src) ghostImg.current.src = to.src; ghostImg.current.style.objectPosition = to.objectPosition ?? ""; }
    }
    const list = playCardClose(els(el), { fromRect, to, rest: S, ms: 380, tau: 85, scrimFrom: currentOpacity, scrimEndMs: 240, contentEndMs: 120, surfaceEndMs: 110, ghostFade: [30, 150], desk: { dlgRadius } });
    void Promise.all(list.map((a) => a.finished)).catch(() => {}).then(() => {
      if (to?.el) {
        const overlays = [...to.el.querySelectorAll<HTMLElement>(".dk-cw-shade, .dk-cw-brand, .dk-cw-foot, .dk-lc-shade, .dk-lc-body, .dk-bb-shade, .dk-bb-body, .dk-progress")];
        to.el.style.visibility = "";
        for (const o of overlays) o.animate(/-shade\b|dk-progress/.test(o.className) ? [{ opacity: 0 }, { opacity: 1 }] : [{ opacity: 0, translate: "0 6px" }, { opacity: 1, translate: "0 0" }], { duration: 240, easing: "cubic-bezier(0.22, 1, 0.36, 1)" });
      }
      onGone();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);

  useStackedEntryTransition(content, top.key, {
    keyframes: [{ opacity: 0, filter: "blur(10px)", transform: "translateY(12px)" }, { opacity: 1, filter: "blur(0px)", transform: "translateY(0px)" }],
    duration: 420, easing: FALLBACK_EASE,
  });

  const name = (top.route.name === "detail" && top.route.preview?.name) || "Title", stacked = entries.length > 1;
  const close = <Tip content="Close" shortcut="Esc" side="bottom"><DialogClose className="dk-round" aria-label="Close"><IconClose size={20} stroke={2.2} /></DialogClose></Tip>;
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
                const r = e.route, isTop = e === top;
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
            <div className="dk-dlg-buttons scheme-dark" ref={buttons}>
              {stacked ? <><Tip content="Back" shortcut="Esc" side="bottom"><button type="button" className="dk-round" aria-label="Back" onClick={onBack}><IconBack size={20} stroke={2.2} /></button></Tip><span className="dk-flex" />{close}</> : close}
            </div>
            {origin && <div className="dk-dlg-ghost" ref={ghost} aria-hidden style={{ width: origin.w, height: origin.h }}><img ref={ghostImg} src={origin.src} alt="" decoding="sync" style={origin.objectPosition ? { objectPosition: origin.objectPosition } : undefined} /></div>}
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
