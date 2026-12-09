import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { episodeState, watchedFraction } from "../../lib/library";
import { airLabel, formatRemaining, shortRuntime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import type { Meta, Progress, Video } from "../../lib/types";
import { DownloadButton } from "../DownloadButton";
import { buttonClass } from "../ui/Button";
import { Check, Play } from "../icons";
import { RowPaddle } from "../Row";
import { Img } from "../Img";
import { StillPlaceholder } from "../StillPlaceholder";
import { prefersReducedMotion } from "../../lib/ui";

type Edges = { start: boolean; end: boolean };
const edgesOf = (el: HTMLElement): Edges => ({ start: el.scrollLeft < 4, end: el.scrollLeft + el.clientWidth > el.scrollWidth - 4 });
const sameEdges = (was: Edges, now: Edges) => (was.start === now.start && was.end === now.end ? was : now);

export const railInset = (rail: HTMLElement) => parseFloat(getComputedStyle(rail).scrollPaddingLeft) || 0;

function reveal(rail: HTMLElement, card: HTMLElement) {
  const inset = railInset(rail);
  const left = card.offsetLeft - inset;
  const right = card.offsetLeft + card.offsetWidth + inset;
  const to = left < rail.scrollLeft ? left : right > rail.scrollLeft + rail.clientWidth ? right - rail.clientWidth : null;
  if (to !== null) rail.scrollTo({ left: to, behavior: prefersReducedMotion() ? "auto" : "smooth" });
}

export function EpisodeRail({
  meta, episodes, playing, progress, still, onPlay, numbers,
}: {
  numbers?: Map<string, number>;
  meta: Meta;
  episodes: Video[];
  playing: string;
  progress: Map<string, Progress>;
  still: (v: Video) => string | undefined;
  onPlay: (id: string) => void;
}) {
  const t = useT();
  const rail = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState<Edges>({ start: true, end: true });
  const season = episodes[0]?.id;

  useLayoutEffect(() => {
    const el = rail.current;
    if (!el) return;
    const card = el.querySelector<HTMLElement>('[aria-current="true"]');
    el.scrollLeft = card ? card.offsetLeft - railInset(el) : 0;
    setEdges((e) => sameEdges(e, edgesOf(el)));
  }, [season, playing]);

  const shown = episodes.length > 0;
  useEffect(() => {
    const el = rail.current;
    if (!el) return;
    const update = () => setEdges((e) => sameEdges(e, edgesOf(el)));
    const wheel = (e: WheelEvent) => {
      if (e.ctrlKey || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
      const unit = e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 40 : e.deltaMode === WheelEvent.DOM_DELTA_PAGE ? el.clientWidth : 1;
      e.preventDefault();
      el.scrollLeft += e.deltaY * unit;
    };
    const focus = (e: FocusEvent) => {
      const card = (e.target as Element).closest<HTMLElement>(".episode-rail-card");
      if (card) reveal(el, card);
    };
    update();
    el.addEventListener("scroll", update, { passive: true });
    el.addEventListener("wheel", wheel, { passive: false });
    el.addEventListener("focusin", focus);
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => {
      el.removeEventListener("scroll", update);
      el.removeEventListener("wheel", wheel);
      el.removeEventListener("focusin", focus);
      ro.disconnect();
    };
  }, [shown]);

  const page = (dir: 1 | -1) =>
    rail.current?.scrollBy({ left: dir * rail.current.clientWidth * 0.85, behavior: prefersReducedMotion() ? "auto" : "smooth" });

  if (!episodes.length) return <p className="options-empty">{t("player.episodes.noneInSeason")}</p>;

  return (
    <div className="row-viewport episode-rail-viewport" data-start={edges.start} data-end={edges.end}>
      <RowPaddle dir="prev" onPage={page} />
      <RowPaddle dir="next" onPage={page} />
      <div className="episode-rail" ref={rail}>
        {episodes.map((v) => {
          const p = progress.get(v.id);
          const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
          const current = v.id === playing;
          const num = numbers?.get(v.id) ?? v.episode;
          const length = inProgress && p ? formatRemaining(p.position, p.duration) : shortRuntime(meta.runtime);
          const img = still(v);
          return (
            <article key={v.id} className="episode-rail-card" aria-current={current || undefined} data-unwatched={!watched}>
              <button
                className="episode-rail-main"
                disabled={!openable}
                aria-disabled={current || undefined}
                onClick={() => !current && onPlay(v.id)}
                aria-label={current ? t("player.episodes.itemAriaPlaying", { number: num ?? 0, title: v.title }) : t("player.episodes.itemAria", { number: num ?? 0, title: v.title })}
              >
                <span className="episode-rail-still">
                  {img ? <Img src={img} alt="" /> : <StillPlaceholder />}
                  {!current && openable && <span className="episode-rail-play" aria-hidden><Play size={20} fill="currentColor" strokeWidth={0} /></span>}
                  {current && <span className="episode-rail-now t-micro">{t("player.sources.playing")}</span>}
                  {watched && !current && <span className="episode-rail-watched" aria-label={t("player.episodes.watched")}><Check size={12} strokeWidth={3} /></span>}
                  {!watched && fraction > 0 && (
                    <span className="progress-track" aria-hidden>
                      <span className="progress-fill" style={{ transform: `scaleX(${fraction})` }} />
                    </span>
                  )}
                </span>
                <span className="episode-rail-title">{num}. {v.title}</span>
              </button>
              {openable && <DownloadButton item={meta} video={v} className={buttonClass("plain", true, "episode-rail-download pressable")} size={20} />}
              <p className="episode-rail-meta t-callout tabular">{released ? length : airLabel(v)}</p>
              {v.overview && <p className="episode-rail-overview t-callout">{v.overview}</p>}
            </article>
          );
        })}
      </div>
    </div>
  );
}
