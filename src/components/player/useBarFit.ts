import { useLayoutEffect, useRef, useState, type RefObject } from "react";

export type BarFit = { labels: boolean; slider: boolean; more: boolean };
export const FULL_FIT: BarFit = { labels: true, slider: true, more: false };
export const TITLE_ROOM = 400;
export const ACTION_SPACE = 8;

export type TopWidths = {
  room: number;
  gaps: number;
  back: number;
  title: number;
  end: number;
  slider: number;
  movable: number;
};

export function fitTop(w: TopWidths): Pick<BarFit, "slider" | "more"> {
  const want = Math.min(w.title, TITLE_ROOM);
  const free = (end: number) => w.room - w.gaps - w.back - end;
  if (free(w.end) >= want) return { slider: true, more: false };
  if (free(w.end - w.slider) >= want || w.movable <= 0) return { slider: false, more: false };
  return { slider: false, more: true };
}

export const fitLabels = (widths: number[], room: number): boolean =>
  widths.reduce((a, b) => a + b, 0) + Math.max(0, widths.length - 1) * ACTION_SPACE <= room;

const px = (v: string) => parseFloat(v) || 0;
const ICON_W = 44;
const innerWidth = (el: HTMLElement) => {
  const s = getComputedStyle(el);
  return el.clientWidth - px(s.paddingLeft) - px(s.paddingRight);
};

export function useBarFit(
  top: RefObject<HTMLElement | null>,
  actions: RefObject<HTMLElement | null>,
  movable: number,
  enabled: boolean,
  signature: string,
  moreStays = false,
  fitActions = enabled,
): BarFit {
  const [fit, setFit] = useState(FULL_FIT);
  const latest = useRef({ fit, movable });
  latest.current = { fit, movable };
  const sliderWidth = useRef(100);

  useLayoutEffect(() => {
    if (!enabled && !fitActions) { setFit(FULL_FIT); return; }
    const measure = () => {
      const bar = top.current;
      const row = actions.current;
      const { fit: now, movable } = latest.current;
      const next = { ...now };

      if (enabled && bar) {
        const back = bar.querySelector<HTMLElement>(":scope > .player-back");
        const end = bar.querySelector<HTMLElement>(".player-top-end");
        const cluster = bar.querySelector<HTMLElement>(".player-top-actions");
        if (back && end && cluster) {
          const gap = px(getComputedStyle(cluster).columnGap);
          const slider = bar.querySelector<HTMLElement>(".player-volume-slider");
          if (slider && now.slider) sliderWidth.current = slider.offsetWidth + gap;
          const sliderW = slider ? sliderWidth.current : 0;
          const moreButton = now.more && !moreStays ? (bar.querySelector<HTMLElement>(".player-more")?.offsetWidth ?? 0) + gap : 0;
          const backW = back.offsetWidth + px(getComputedStyle(back).marginLeft);
          const icon = cluster.querySelector<HTMLElement>(".player-icon")?.offsetWidth ?? ICON_W;
          const movableW = movable * (icon + gap);
          const title = Math.max(0, ...Array.from(bar.querySelectorAll<HTMLElement>(".player-heading > *"), (el) => el.scrollWidth));
          const s = getComputedStyle(bar);
          Object.assign(next, fitTop({
            room: innerWidth(bar), gaps: 2 * px(s.columnGap), back: backW, title,
            end: end.offsetWidth + (now.slider ? 0 : sliderW) + (now.more ? movableW - moreButton : 0),
            slider: sliderW, movable: movable ? movableW - (moreStays ? 0 : icon + gap) : 0,
          }));
        }
      } else if (!enabled) {
        next.slider = true;
        next.more = false;
      }

      if (fitActions && row) {
        const widths = Array.from(row.querySelectorAll<HTMLElement>(":scope > .player-action"), (b) => {
          const label = b.querySelector<HTMLElement>(":scope > span");
          return now.labels || !label ? b.offsetWidth : b.offsetWidth + label.scrollWidth + px(getComputedStyle(b).columnGap);
        });
        next.labels = fitLabels(widths, innerWidth(row));
      } else if (!fitActions) {
        next.labels = true;
      }

      if (next.labels !== now.labels || next.slider !== now.slider || next.more !== now.more) setFit(next);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    if (enabled && top.current) observer.observe(top.current);
    if (fitActions && actions.current) observer.observe(actions.current);
    void document.fonts?.ready.then(measure);
    return () => observer.disconnect();
  }, [top, actions, enabled, fitActions, signature, fit, moreStays]);

  return enabled || fitActions ? fit : FULL_FIT;
}
