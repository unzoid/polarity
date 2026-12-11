import { useQueryClient } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent, type ReactNode, type RefObject } from "react";
import { AlertCircle, Check, Filters, Info, Instant, LastUsed, Puzzle, Reset } from "../icons";
import { useSourceInfo, useSourceRowPress } from "../SourceInfo";
import { createTooltipController, Tooltip, TooltipArrow, TooltipContent, TooltipTrigger } from "../ui/Tooltip";
import { useTvMode } from "../../tv/tvMode";
import { errorMessage } from "../../lib/errors";
import { runtimeSeconds } from "../../lib/format";
import { t, useLocale, useT } from "../../lib/i18n";
import { titleOfVideo } from "../../lib/library";
import { refreshStreams, useMeta, usePartialStreams, useProgress, useStreams } from "../../lib/net";
import {
  airedAt,
  lastUsedInfoValue,
  lastUsedLabel,
  lastUsedSource,
  NO_TORRENT_ENGINE,
  READY_CHECKS,
  readinessNote,
  sourceKey,
  sourceRow,
  useReadiness,
  useSourceFilters,
  useTitleSettings,
  wantedTitleOf,
} from "../../lib/playback";
import { featuredMatchSummary, sourceBadges } from "../../lib/playback/sources";
import { torrentsPlayHere } from "../../lib/platform";
import type { PageId } from "../../lib/settings";
import type { ContentType, RankedStream, Readiness } from "../../lib/types";
import { observeResize, SCROLLER_SELECTOR } from "../../lib/ui/viewport";

export const INITIAL_SOURCES = 24;
export const SOURCES_STEP = 24;
export const VIRTUALIZE_SOURCES_THRESHOLD = 40;
const SOURCE_SCROLLER_SELECTOR = `.ph-src-scroll, .sheet-body, .tv-scroll, ${SCROLLER_SELECTOR}`;

export const streamKey = (s: RankedStream | { stream: RankedStream["stream"] }) => sourceKey(s.stream);

/** Collision-free React row key incorporating stream identity, addon, requestId, and duplicate disambiguator. */
export function streamRowKey(s: RankedStream, occurrence = 0): string {
  const base = sourceKey(s.stream);
  const id = `${base}\0${s.addon}\0${s.requestId ?? ""}`;
  return occurrence > 0 ? `${id}\0${occurrence}` : id;
}

export function useSourcesController({
  type,
  metaId,
  videoId,
  onPick,
  tv = false,
  includeBest = false,
  scrollRef,
  paginate = true,
}: {
  type: ContentType;
  metaId?: string;
  videoId: string;
  onPick: (s: RankedStream) => void;
  tv?: boolean;
  includeBest?: boolean;
  scrollRef?: RefObject<HTMLDivElement | null>;
  paginate?: boolean;
}) {
  const tr = useT();
  const { locale } = useLocale();
  const qc = useQueryClient();
  const whole = useStreams(type, videoId);
  const partial = usePartialStreams(type, videoId);
  const { isError, error } = whole;
  const staleRefetch = whole.isFetching && (whole.isStale || !whole.data?.streams.length);
  const freshWhole = staleRefetch ? undefined : whole.data;
  const data = freshWhole ?? (whole.isFetching && partial?.streams.length ? partial : undefined);
  const isLoading = (whole.isLoading || staleRefetch) && !data;
  const retry = useCallback(() => void refreshStreams(qc, type, videoId), [qc, type, videoId]);

  const { settings } = useTitleSettings(type, videoId);
  const baseId = useMemo(() => metaId ?? titleOfVideo(videoId), [metaId, videoId]);
  const { data: meta } = useMeta(type, baseId);
  const { data: progress } = useProgress(baseId);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const runtimeSec = useMemo(() => runtimeSeconds(meta?.runtime), [meta?.runtime]);
  const aired = useMemo(() => airedAt(meta, videoId), [meta, videoId]);
  const f = useSourceFilters(data?.streams, settings, undefined, runtimeSec, aired, meta?.details?.originalLanguage, wantedTitle);
  const orderedStreams = useMemo(() => f.view.map((x) => x.r), [f.view]);
  const lastUsed = useMemo(
    () => lastUsedSource(progress, { type, metaId: baseId, videoId }, orderedStreams, (r) => !r.otherEpisode && !f.wrongTitle(r)),
    [progress, type, baseId, videoId, orderedStreams, f.wrongTitle],
  );
  const lastUsedText = useMemo(() => (lastUsed ? lastUsedLabel(lastUsed, videoId) : undefined), [lastUsed, videoId, locale]);
  const readyTargets = useMemo(() => {
    const n = Math.min(f.matched, READY_CHECKS);
    const out: RankedStream[] = new Array(n);
    for (let i = 0; i < n; i++) out[i] = f.view[i].r;
    return out;
  }, [f.view, f.matched]);
  const ready = useReadiness(readyTargets);
  const info = useSourceInfo(tv);

  const onPickRef = useRef(onPick);
  onPickRef.current = onPick;
  const handlePick = useCallback((s: RankedStream) => onPickRef.current(s), []);
  const infoRef = useRef({ info, f, includeBest, lastUsed, videoId, tr });
  infoRef.current = { info, f, includeBest, lastUsed, videoId, tr };
  const showInfo = useCallback((s: RankedStream, anchor: HTMLElement) => {
    const { info: curInfo, f: curF, includeBest: withBest, lastUsed: curLastUsed, videoId: curVideoId, tr: curTr } = infoRef.current;
    const matchedLastUsed = curLastUsed && !s.otherEpisode && !curF.wrongTitle(s) && streamKey(s) === curLastUsed.key ? curLastUsed : undefined;
    curInfo.show(
      s,
      sourceRow(s).title,
      {
        filter: curF.filter,
        sort: curF.sort,
        match: curF.match(s),
        wrongTitle: curF.wrongTitle(s),
        ...(withBest ? { best: curF.bestMatch } : {}),
        ...(matchedLastUsed ? { lastUsed: { label: curTr("player.sources.lastUsed"), value: lastUsedInfoValue(matchedLastUsed, curVideoId) } } : {}),
      },
      anchor,
    );
  }, []);

  const [visible, setVisible] = useState(INITIAL_SOURCES);
  const moreRef = useRef<HTMLDivElement>(null);
  const flt = f.filter;
  const filterSig = `${videoId}|${f.sort}|${flt.res ?? ""}|${flt.addon ?? ""}|${flt.lang ?? ""}|${flt.source ?? ""}|${flt.size ? `${flt.size[0]}-${flt.size[1]}` : ""}|${flt.tags.join(",")}`;
  useEffect(() => {
    setVisible(INITIAL_SOURCES);
    scrollRef?.current?.scrollTo?.({ top: 0 });
  }, [filterSig, scrollRef]);

  const totalCount = f.view.length;
  const virtualize = paginate && totalCount > VIRTUALIZE_SOURCES_THRESHOLD;
  const remaining = virtualize ? 0 : Math.max(0, totalCount - visible);
  const hasMore = remaining > 0;
  useEffect(() => {
    const node = moreRef.current;
    if (!paginate || virtualize || !node || !hasMore || typeof IntersectionObserver === "undefined") return;
    const root = scrollRef ? scrollRef.current : (node.closest<HTMLElement>(".sheet-body") ?? null);
    const io = new IntersectionObserver(
      (entries) => entries.some((e) => e.isIntersecting) && setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)),
      { root, rootMargin: "260px 0px" },
    );
    io.observe(node);
    return () => io.disconnect();
  }, [paginate, virtualize, hasMore, totalCount, scrollRef]);

  const grouped = f.sort === "best";
  // Scan f.view directly without allocating a full N-element copy.
  const pickAt = useMemo(() => {
    if (!grouped || f.matched === 0) return 0;
    for (let i = 0; i < f.matched; i++) {
      if (ready.get(streamKey(f.view[i].r))?.state !== "notReady") return i;
    }
    return 0;
  }, [grouped, f.view, f.matched, ready]);

  // Budget only the currently visible rows directly from f.view (O(visible) instead of O(N) array copies).
  const sliced = useMemo(() => {
    const view = f.view;
    const matched = f.matched;
    const otherEpStart = f.otherEpisodes;
    let budget = virtualize ? view.length : visible;
    const best = matched > 0 ? view[pickAt]?.r : undefined;
    const showBest = grouped && !!best && budget > 0;
    if (showBest) budget--;

    const visibleRest: RankedStream[] = [];
    const visibleFlat: RankedStream[] = [];
    if (grouped) {
      let liftedIdx = -1;
      if (lastUsed && budget > 0) {
        for (let i = 0; i < matched; i++) {
          if (i === pickAt) continue;
          const r = view[i].r;
          if (streamKey(r) !== lastUsed.key) continue;
          const isUnplayable = !!r.stream.infoHash && !torrentsPlayHere;
          if (!isUnplayable && ready.get(lastUsed.key)?.state !== "notReady") {
            liftedIdx = i;
            visibleRest.push(r);
            budget--;
          }
          break;
        }
      }
      for (let i = 0; i < matched && budget > 0; i++) {
        if (i === pickAt || i === liftedIdx) continue;
        visibleRest.push(view[i].r);
        budget--;
      }
    } else {
      const end = Math.min(matched, budget);
      for (let i = 0; i < end; i++) visibleFlat.push(view[i].r);
      budget = Math.max(0, budget - end);
    }

    const visibleOthers: RankedStream[] = [];
    for (let i = matched; i < otherEpStart && budget > 0; i++) {
      visibleOthers.push(view[i].r);
      budget--;
    }

    const visibleOtherEpisodes: RankedStream[] = [];
    for (let i = otherEpStart; i < view.length && budget > 0; i++) {
      visibleOtherEpisodes.push(view[i].r);
      budget--;
    }

    let otherHeading = "";
    if (visibleOtherEpisodes.length > 0) {
      let hasOtherEp = false;
      let hasWrongTitle = false;
      for (let i = otherEpStart; i < view.length; i++) {
        const s = view[i].r;
        if (!hasOtherEp && s.otherEpisode) hasOtherEp = true;
        if (!hasWrongTitle && f.wrongTitle(s)) hasWrongTitle = true;
        if (hasOtherEp && hasWrongTitle) break;
      }
      otherHeading = hasOtherEp && hasWrongTitle ? tr("player.sources.otherEpisodesAndTitles") : hasWrongTitle ? tr("player.sources.otherTitles") : tr("player.sources.otherEpisodes");
    }

    const bestSummary = showBest && best ? featuredMatchSummary(f.match(best)) : null;
    return { best, showBest, bestSummary, visibleRest, visibleFlat, visibleOthers, visibleOtherEpisodes, otherHeading };
  }, [f.view, f.matched, f.otherEpisodes, f.match, f.wrongTitle, grouped, pickAt, visible, virtualize, tr, lastUsed, ready]);

  const loadMore = useCallback(() => setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)), [totalCount]);

  return {
    whole, data, isLoading, isError, error, hidden: data?.hidden ?? 0, f, ready, info, handlePick, showInfo, moreRef,
    grouped, ...sliced, remaining, loadMore, retry, virtualize, scrollRef, lastUsed, lastUsedText,
  };
}

export type SourcesController = ReturnType<typeof useSourcesController>;

export function sourcesEmptyInfo(
  ctrl: SourcesController, tv: boolean, iconSize: number, showSettings: (page: PageId) => void,
): { message: string; actions: { label: string; icon: ReactNode; muted?: boolean; onClick: () => void }[] } | null {
  const { data, isError, error, hidden, retry: onRetry } = ctrl;
  const retry = { label: t("common.tryAgain"), icon: <Reset size={iconSize} />, onClick: onRetry };
  const addons = (muted = false) => ({ label: t("player.sources.manageAddons"), icon: <Puzzle size={iconSize} />, muted, onClick: () => showSettings("addons") });
  if (isError) return { message: t("player.sources.loadFailed", { error: errorMessage(error) }), actions: [retry] };
  if (!data || data.streams.length) return null;
  if (hidden) {
    return {
      message: t("player.sources.allHidden", { count: hidden }),
      actions: [{ label: t("player.sources.filtersTitle"), icon: <Filters size={iconSize} />, onClick: () => showSettings("sources") }],
    };
  }
  if (data.failed.length > 0) {
    return { message: t("player.sources.addonsTimedOut"), actions: tv ? [retry] : [retry, addons(true)] };
  }
  return {
    message: tv ? t("player.sources.noneFoundTv") : t("player.sources.noneFound"),
    actions: tv ? [retry] : [retry, addons(true)],
  };
}

type InfoTipController = ReturnType<typeof createTooltipController<string>>;

function PressStreamRowButton({
  s, overlay, featured, current, lastUsed, readyAttr, titleAttr, onPick, onInfo, onMenu, children,
}: {
  s: RankedStream; overlay: boolean; featured?: boolean; current?: boolean; lastUsed?: boolean; readyAttr?: "yes" | "no"; titleAttr?: string;
  onPick: (s: RankedStream) => void; onInfo: (s: RankedStream, anchor: HTMLElement) => void;
  onMenu?: (s: RankedStream, anchor: HTMLElement) => void; children: ReactNode;
}) {
  const handlePick = useCallback(() => onPick(s), [onPick, s]);
  const handleInfo = useCallback((a: HTMLElement) => onInfo(s, a), [onInfo, s]);
  const handleMenu = useCallback((a: HTMLElement) => onMenu?.(s, a), [onMenu, s]);
  const press = useSourceRowPress({ onPick: handlePick, onInfo: handleInfo, onMenu: onMenu ? handleMenu : undefined });
  return (
    <button
      type={overlay ? "button" : undefined}
      className={overlay ? "ph-src-row stream-row" : "stream-row pressable"}
      data-featured={featured || undefined}
      data-current={current || undefined}
      data-last-used={lastUsed ? "" : undefined}
      data-ready={readyAttr}
      onClick={handlePick}
      {...press}
      title={titleAttr}
    >
      {children}
    </button>
  );
}

export const SharedStreamRow = memo(function SharedStreamRow({
  variant,
  s,
  featured,
  matchSummary,
  current,
  lastUsedLabel,
  readiness,
  onPick,
  onInfo,
  onMenu,
  infoTip,
}: {
  variant: "overlay" | "list";
  s: RankedStream;
  featured?: boolean;
  matchSummary?: string | null;
  current?: boolean;
  lastUsedLabel?: string;
  readiness?: Readiness;
  onPick: (s: RankedStream) => void;
  onInfo: (s: RankedStream, anchor: HTMLElement) => void;
  onMenu?: (s: RankedStream, anchor: HTMLElement) => void;
  infoTip?: InfoTipController;
}) {
  const tr = useT();
  const { locale } = useLocale();
  const overlay = variant === "overlay";
  const { row, badges } = useMemo(() => ({ row: sourceRow(s), badges: sourceBadges(s) }), [s, locale]);
  const unplayable = !!s.stream.infoHash && !torrentsPlayHere;
  const isReady = !unplayable && readiness?.state === "ready";
  const note = unplayable ? { short: tr("player.sources.cantPlayHere"), long: NO_TORRENT_ENGINE } : readiness && readinessNote(readiness);
  const release = s.stream.title ?? s.stream.description;
  const titleAttr = note?.long ? (release ? `${note.long}\n${release}` : note.long) : release || undefined;
  const readyAttr = isReady ? ("yes" as const) : unplayable || readiness?.state === "notReady" ? ("no" as const) : undefined;
  const ref = useRef<HTMLButtonElement>(null);
  const playingLabel = tr("player.sources.playing");
  const markedLastUsed = !current && !!lastUsedLabel;
  const detail = [current ? playingLabel : note?.short, row.detail].filter(Boolean).join(" · ");
  const tagClass = overlay ? "ph-src-tag" : "badge";

  const inner = (
    <>
      <span className={overlay ? "ph-src-lead" : "stream-lead"} aria-hidden>
        {current ? (
          <Check size={overlay ? 15 : 16} strokeWidth={2.5} />
        ) : markedLastUsed ? (
          <LastUsed size={overlay ? 15 : 16} />
        ) : isReady ? (
          <Instant size={overlay ? 14 : 15} fill="currentColor" strokeWidth={0} />
        ) : null}
      </span>
      <span className={overlay ? "ph-src-text" : "stream-text"}>
        {markedLastUsed && <span className={overlay ? "ph-src-overline" : "stream-overline"}>{lastUsedLabel}</span>}
        <span className={overlay ? "ph-src-main" : "stream-main"}>
          <span className={overlay ? "ph-src-name" : "stream-title"}>{row.title}</span>
          {badges.map((b) => <span key={b.key} className={tagClass} data-kind={b.kind}>{b.label}</span>)}
          {s.quality.lowQualitySource && <span className={`${tagClass} ${overlay ? "ph-src-tag-bad" : "badge-bad"}`}>CAM</span>}
          {s.stream.infoHash && <span className={tagClass}>{tr("player.sources.torrentBadge")}</span>}
        </span>
        {overlay ? (
          detail && <span className="ph-src-detail">{detail}</span>
        ) : (
          <span className="stream-sub t-caption">{detail}</span>
        )}
        {featured && matchSummary && <span className={overlay ? "ph-src-why" : "stream-match-pill"}>{matchSummary}</span>}
      </span>
      {row.size && <span className={`${overlay ? "ph-src-size" : "stream-size"} tabular`}>{row.size}</span>}
    </>
  );

  const handleClick = useCallback(() => onPick(s), [onPick, s]);
  const handleInfoClick = useCallback(() => onInfo(s, ref.current ?? document.body), [onInfo, s]);
  const handleContextMenu = useCallback((e: ReactMouseEvent<HTMLButtonElement>) => {
    e.preventDefault();
    e.stopPropagation();
    onInfo(s, e.currentTarget);
  }, [onInfo, s]);

  const sourceInfoLabel = tr("player.sources.infoAria");
  const infoBtn = useMemo(
    () => (
      <button className="stream-info" aria-label={sourceInfoLabel} onClick={handleInfoClick}>
        <Info size={18} />
      </button>
    ),
    [handleInfoClick, sourceInfoLabel],
  );

  if (overlay || onMenu) {
    return (
      <PressStreamRowButton s={s} overlay={overlay} featured={featured} current={current} lastUsed={markedLastUsed} readyAttr={readyAttr} titleAttr={titleAttr} onPick={onPick} onInfo={onInfo} onMenu={onMenu}>
        {inner}
      </PressStreamRowButton>
    );
  }

  return (
    <div className="stream-row-wrap">
      <button
        ref={ref}
        className="stream-row pressable"
        data-featured={featured || undefined}
        data-current={current || undefined}
        data-last-used={markedLastUsed ? "" : undefined}
        data-ready={readyAttr}
        onClick={handleClick}
        onContextMenu={handleContextMenu}
        title={titleAttr}
      >
        {inner}
      </button>
      {infoTip ? <TooltipTrigger controller={infoTip} payload={sourceInfoLabel} render={infoBtn} /> : infoBtn}
    </div>
  );
});

type FlatSourceItem =
  | { kind: "kicker"; key: string; text: string }
  | { kind: "row"; key: string; s: RankedStream; lookupKey: string; featured?: boolean; matchSummary?: string | null; isLastUsed?: boolean };

function useSourcesWindow(
  listRef: RefObject<HTMLElement | null>,
  scrollRef: RefObject<HTMLElement | null> | undefined,
  count: number,
  active: boolean,
  estimateRowHeight: number,
  overscan = 8,
) {
  const rowHRef = useRef(estimateRowHeight);
  const initEnd = active ? Math.min(count, overscan * 2 + 12) : count;
  const [range, setRange] = useState<{ start: number; end: number }>(() => ({ start: 0, end: initEnd }));
  const prevActive = useRef(active);
  if (prevActive.current !== active) {
    prevActive.current = active;
    const nextEnd = active ? Math.min(count, overscan * 2 + 12) : count;
    if (range.start !== 0 || range.end !== nextEnd) setRange({ start: 0, end: nextEnd });
  } else if (active && range.start >= count && count > 0) {
    setRange({ start: 0, end: Math.min(count, overscan * 2 + 12) });
  }

  useEffect(() => {
    if (!active) return;
    const list = listRef.current;
    if (!list) return;
    const scroller = scrollRef?.current ?? list.closest<HTMLElement>(SOURCE_SCROLLER_SELECTOR);
    if (!scroller) return;
    const rows = list.querySelectorAll<HTMLElement>(":scope > .ph-src-row, :scope > .stream-row-wrap, :scope > .stream-row");
    if (rows.length >= 4) {
      const n = Math.min(rows.length, 10);
      let sum = 0;
      for (let i = 0; i < n; i++) sum += rows[i].offsetHeight;
      if (sum / n > 30) rowHRef.current = sum / n;
    }

    let raf = 0;
    const compute = () => {
      raf = 0;
      const listTop = list.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
      const relTop = Math.max(0, scroller.scrollTop - listTop);
      const rowH = Math.max(36, rowHRef.current);
      const viewportH = scroller.clientHeight || 800;
      const visStart = Math.floor(relTop / rowH);
      const visCount = Math.ceil(viewportH / rowH);
      const start = Math.max(0, visStart - overscan);
      const end = Math.min(count, visStart + visCount + overscan);
      setRange((prev) => {
        if (prev.start === start && prev.end === end) return prev;
        if (start > 0 && end < count && Math.abs(prev.start - start) < 2 && Math.abs(prev.end - end) < 2) return prev;
        return { start, end };
      });
    };
    compute();
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(compute);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    const unobserve = observeResize(scroller, onScroll);
    return () => {
      cancelAnimationFrame(raf);
      scroller.removeEventListener("scroll", onScroll);
      unobserve();
    };
  }, [active, count, listRef, scrollRef, overscan]);

  if (!active) return { active: false, start: 0, end: count, topPx: 0, bottomPx: 0 };
  const rowH = rowHRef.current;
  const start = Math.min(range.start, count);
  const end = Math.min(range.end, count);
  return { active: true, start, end, topPx: Math.round(start * rowH), bottomPx: Math.round((count - end) * rowH) };
}

export function StreamResultsBody({
  ctrl,
  variant,
  currentKey,
  onMenu,
  kickerClass,
  footerClass,
  statusClass,
  noteClass,
  emptyNoMatch,
  renderMore,
}: {
  ctrl: SourcesController;
  variant: "overlay" | "list";
  currentKey?: string;
  onMenu?: (s: RankedStream, anchor: HTMLElement) => void;
  kickerClass: string;
  footerClass: string;
  statusClass: string;
  noteClass: string;
  emptyNoMatch: ReactNode;
  renderMore: (remaining: number, loadMore: () => void) => ReactNode;
}) {
  const tr = useT();
  const tvMode = useTvMode();
  const [infoTip] = useState(() => createTooltipController<string>());
  const rowInfoTip = variant === "list" && !onMenu && !tvMode ? infoTip : undefined;
  const vlistRef = useRef<HTMLDivElement>(null);

  const flatItems = useMemo((): FlatSourceItem[] => {
    const out: FlatSourceItem[] = [];
    const seen = new Map<string, number>();
    let markedLastUsed = false;
    const lastUsedKey = ctrl.lastUsed?.key;
    const pushRow = (s: RankedStream, featured?: boolean, matchSummary?: string | null, eligible = true) => {
      const lookupKey = streamKey(s);
      const baseId = `${lookupKey}\0${s.addon}\0${s.requestId ?? ""}`;
      const occ = seen.get(baseId) ?? 0;
      seen.set(baseId, occ + 1);
      const isLastUsed = eligible && !markedLastUsed && !!lastUsedKey && lookupKey === lastUsedKey;
      if (isLastUsed) markedLastUsed = true;
      out.push({ kind: "row", key: streamRowKey(s, occ), s, lookupKey, featured, matchSummary, isLastUsed });
    };
    if (ctrl.showBest && ctrl.best) {
      out.push({ kind: "kicker", key: "kicker:best", text: tr("player.sources.sortBest") });
      pushRow(ctrl.best, true, ctrl.bestSummary);
      if (ctrl.visibleRest.length > 0) out.push({ kind: "kicker", key: "kicker:more", text: tr("player.sources.moreSources") });
      for (let i = 0; i < ctrl.visibleRest.length; i++) pushRow(ctrl.visibleRest[i]);
    }
    if (!ctrl.grouped) {
      for (let i = 0; i < ctrl.visibleFlat.length; i++) pushRow(ctrl.visibleFlat[i]);
    }
    if (ctrl.visibleOthers.length > 0) {
      out.push({ kind: "kicker", key: "kicker:other", text: tr("player.sources.otherSources") });
      for (let i = 0; i < ctrl.visibleOthers.length; i++) pushRow(ctrl.visibleOthers[i]);
    }
    if (ctrl.visibleOtherEpisodes.length > 0) {
      out.push({ kind: "kicker", key: "kicker:other-eps", text: ctrl.otherHeading });
      for (let i = 0; i < ctrl.visibleOtherEpisodes.length; i++) pushRow(ctrl.visibleOtherEpisodes[i], false, null, false);
    }
    return out;
  }, [ctrl.showBest, ctrl.best, ctrl.bestSummary, ctrl.visibleRest, ctrl.grouped, ctrl.visibleFlat, ctrl.visibleOthers, ctrl.visibleOtherEpisodes, ctrl.otherHeading, ctrl.lastUsed, tr]);

  const win = useSourcesWindow(vlistRef, ctrl.scrollRef, flatItems.length, ctrl.virtualize, variant === "overlay" ? 60 : 64);
  const shownItems = win.active ? flatItems.slice(win.start, win.end) : flatItems;

  const renderItem = (item: FlatSourceItem) =>
    item.kind === "kicker" ? (
      <div key={item.key} className={kickerClass}>{item.text}</div>
    ) : (
      <SharedStreamRow
        key={item.key}
        variant={variant}
        s={item.s}
        featured={item.featured}
        matchSummary={item.matchSummary}
        current={currentKey === item.lookupKey}
        lastUsedLabel={item.isLastUsed && currentKey !== item.lookupKey ? ctrl.lastUsedText : undefined}
        readiness={ctrl.ready.get(item.lookupKey)}
        onPick={ctrl.handlePick}
        onInfo={ctrl.showInfo}
        onMenu={onMenu}
        infoTip={rowInfoTip}
      />
    );

  return (
    <>
      {ctrl.f.matched === 0 && emptyNoMatch}
      {win.active ? (
        <div ref={vlistRef} className={variant === "overlay" ? "ph-src-vlist" : "stream-vlist"}>
          {win.topPx > 0 && <div data-spacer aria-hidden style={{ height: win.topPx }} />}
          {shownItems.map(renderItem)}
          {win.bottomPx > 0 && <div data-spacer aria-hidden style={{ height: win.bottomPx }} />}
        </div>
      ) : (
        shownItems.map(renderItem)
      )}
      {ctrl.remaining > 0 && <div ref={ctrl.moreRef} className={variant === "overlay" ? "ph-src-more" : "stream-more"}>{renderMore(ctrl.remaining, ctrl.loadMore)}</div>}
      <div className={footerClass} aria-live="polite">
        {!!ctrl.data?.waiting?.length && (
          <p className={statusClass} role="status">
            <span className="stream-status-dot" aria-hidden />
            <span>{tr("player.sources.askingAddons", { addons: ctrl.data.waiting.join(", ") })}</span>
          </p>
        )}
        {ctrl.hidden > 0 && <p className={noteClass}>{tr("player.sources.moreHiddenBySettings", { count: ctrl.hidden })}</p>}
        {!!ctrl.data?.failed.length && (
          <p className={noteClass}>
            <AlertCircle size={12} /> {tr("player.sources.noResponseFrom", { addons: ctrl.data.failed.join(", ") })}
          </p>
        )}
      </div>
      {rowInfoTip && (
        <Tooltip controller={rowInfoTip} delay={450}>
          <TooltipContent<string> className="ui-tip" side="left" sideOffset={7} collisionPadding={10} arrowPadding={8}>
            {({ payload }) => (payload ? <><TooltipArrow className="ui-tip-arrow" /><span className="ui-tip-text">{payload}</span></> : null)}
          </TooltipContent>
        </Tooltip>
      )}
    </>
  );
}
