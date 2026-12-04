import { memo, useCallback, useEffect, useLayoutEffect, useRef, type FocusEvent, type MouseEvent } from "react";
import type { EpisodeLayout, MetaPreview, Progress, Video } from "../../lib/types";
import { prefersReducedMotion, upNextMove } from "../../lib/ui";
import { Row } from "../Row";
import { WINDOW_AHEAD, WINDOW_FIRST, WINDOW_WHOLE, useWindowRange } from "../shared/title/titleModel";
import { EpisodeCard } from "./EpisodeCard";

/** Season episode shelf (row or vertical list) with incremental slot windowing and up-next scrolling. */
export const EpisodeShelf = memo(function EpisodeShelf({
  layout = "row", episodes, progress, runtime, stillFallback, upNextId, onPlay, onSources, menu, item, numbers,
}: {
  numbers?: Map<string, number>; item?: MetaPreview; layout?: EpisodeLayout; episodes: Video[];
  progress: Map<string, Progress>; runtime?: string; stillFallback?: string; upNextId?: string;
  onPlay: (v: Video) => void; onSources: (v: Video) => void; menu?: (v: Video) => { onContextMenu: (e: MouseEvent<HTMLElement>) => void };
}) {
  const shelf = useRef<HTMLDivElement>(null), shown = useRef("");
  const handlersRef = useRef({ onPlay, onSources, menu });
  handlersRef.current = { onPlay, onSources, menu };
  const stablePlay = useCallback((v: Video) => handlersRef.current.onPlay(v), []);
  const stableSources = useCallback((v: Video) => handlersRef.current.onSources(v), []);
  const stableContextMenu = useCallback((v: Video, e: MouseEvent<HTMLElement>) => {
    handlersRef.current.menu?.(v).onContextMenu(e);
  }, []);
  const hasMenu = !!menu;
  const list = `${layout}|${episodes.length}|${episodes[0]?.id}|${episodes.at(-1)?.id}`;

  useLayoutEffect(() => {
    const scroller = shelf.current?.querySelector<HTMLElement>(".row-scroller");
    if (!scroller) return;
    const el = upNextId ? scroller.querySelector<HTMLElement>(`[data-video="${CSS.escape(upNextId)}"]`) : null;
    const pad = parseFloat(getComputedStyle(scroller).paddingLeft);
    const newList = shown.current !== list;
    shown.current = list;
    const move = upNextMove({ newList, card: el && { left: el.offsetLeft, width: el.offsetWidth }, view: { left: scroller.scrollLeft + pad, width: scroller.clientWidth - 2 * pad } });
    const left = el ? el.offsetLeft - pad : 0;
    if (move === "jump") scroller.scrollLeft = left;
    else if (move === "smooth") scroller.scrollTo({ left, behavior: prefersReducedMotion() ? "instant" : "smooth" });
  }, [list, upNextId]);

  const anchor = Math.max(0, upNextId ? episodes.findIndex((v) => v.id === upNextId) : 0);
  const { from, to, grow } = useWindowRange(list, episodes.length, () => {
    if (episodes.length <= WINDOW_WHOLE) return [0, episodes.length];
    if (layout === "list") return [0, Math.min(episodes.length, anchor + WINDOW_FIRST)];
    const start = Math.max(0, Math.min(anchor - 4, episodes.length - WINDOW_FIRST));
    return [start, start + WINDOW_FIRST];
  });

  useEffect(() => {
    const root = shelf.current;
    if (!root || (from === 0 && to >= episodes.length)) return;
    const row = layout !== "list";
    const io = new IntersectionObserver(
      (entries) => { for (const e of entries) if (e.isIntersecting) grow(Number((e.target as HTMLElement).dataset.slot)); },
      row ? { root: root.querySelector(".row-scroller"), rootMargin: "0px 100%" } : { root: root.closest(".scroll"), rootMargin: "100% 0px" },
    );
    const watch = new Set<number>();
    if (from > 0) { watch.add(from - 1); for (let i = 0; i < from - 1; i += WINDOW_AHEAD) watch.add(i); }
    if (to < episodes.length) { watch.add(to); for (let i = to + WINDOW_AHEAD; i < episodes.length; i += WINDOW_AHEAD) watch.add(i); watch.add(episodes.length - 1); }
    const track = row ? root.querySelector(".row-scroller") : root;
    if (track) for (const idx of watch) { const slot = track.children[idx]; if (slot?.hasAttribute("data-slot")) io.observe(slot); }
    return () => io.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shelf, list, from, to, episodes.length, layout]);

  const focused = useCallback(
    (e: FocusEvent) => {
      const card = (e.target as HTMLElement).closest<HTMLElement>(".episode-card");
      const raw = card?.dataset.slot;
      const at = raw !== undefined ? Number(raw) : -1;
      if (at >= 0 && (at < from + 3 || at >= to - 3)) grow(at);
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [from, to, list, episodes.length],
  );

  const cards = episodes.map((v, i) => i < from || i >= to
    ? <div key={v.id} className="episode-slot" data-layout={layout} data-video={v.id} data-slot={i} aria-hidden />
    : <EpisodeCard key={v.id} layout={layout} video={v} number={numbers?.get(v.id)} progress={progress.get(v.id)} runtime={runtime} stillFallback={stillFallback} upNext={v.id === upNextId} onPlay={stablePlay} onSources={stableSources} onContextMenu={hasMenu ? stableContextMenu : undefined} slotIndex={i} item={item} />);

  return layout === "list"
    ? <div ref={shelf} className="episode-list" onFocus={focused}>{cards}</div>
    : <div ref={shelf} onFocus={focused}><Row shape="episode" placed>{cards}</Row></div>;
});
