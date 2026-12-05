import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { AlertCircle, Check, Filters, Info, Instant, Puzzle, Reset } from "../icons";
import { useSourceInfo, useSourceRowPress } from "../SourceInfo";
import { createTooltipController, Tooltip, TooltipArrow, TooltipContent, TooltipTrigger } from "../ui/Tooltip";
import { useTvMode } from "../../tv/tvMode";
import { errorMessage } from "../../lib/errors";
import { runtimeSeconds } from "../../lib/format";
import { titleOfVideo } from "../../lib/library";
import { useMeta, usePartialStreams, useStreams } from "../../lib/net";
import {
  airedAt,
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

export const INITIAL_SOURCES = 24;
export const SOURCES_STEP = 24;

export const streamKey = (s: RankedStream | { stream: RankedStream["stream"] }) => sourceKey(s.stream);

export function useSourcesController({
  type,
  videoId,
  onPick,
  tv = false,
  includeBest = false,
  scrollRef,
  paginate = true,
}: {
  type: ContentType;
  videoId: string;
  onPick: (s: RankedStream) => void;
  tv?: boolean;
  includeBest?: boolean;
  scrollRef?: RefObject<HTMLDivElement | null>;
  paginate?: boolean;
}) {
  const whole = useStreams(type, videoId);
  const partial = usePartialStreams(type, videoId);
  const { isError, error } = whole;
  const data = whole.data ?? (whole.isLoading && partial?.streams.length ? partial : undefined);
  const isLoading = whole.isLoading && !data;

  const { settings } = useTitleSettings(type, videoId);
  const baseId = useMemo(() => titleOfVideo(videoId), [videoId]);
  const { data: meta } = useMeta(type, baseId);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const runtimeSec = useMemo(() => runtimeSeconds(meta?.runtime), [meta?.runtime]);
  const aired = useMemo(() => airedAt(meta, videoId), [meta, videoId]);
  const f = useSourceFilters(data?.streams, settings, undefined, runtimeSec, aired, meta?.details?.originalLanguage, wantedTitle);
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
  const infoRef = useRef({ info, f, includeBest });
  infoRef.current = { info, f, includeBest };
  const showInfo = useCallback((s: RankedStream, anchor: HTMLElement) => {
    const { info: curInfo, f: curF, includeBest: withBest } = infoRef.current;
    curInfo.show(
      s,
      sourceRow(s).title,
      { filter: curF.filter, sort: curF.sort, match: curF.match(s), wrongTitle: curF.wrongTitle(s), ...(withBest ? { best: curF.bestMatch } : {}) },
      anchor,
    );
  }, []);

  const [visible, setVisible] = useState(INITIAL_SOURCES);
  const moreRef = useRef<HTMLDivElement>(null);
  const flt = f.filter;
  const filterSig = `${videoId}|${f.sort}|${flt.res ?? ""}|${flt.addon ?? ""}|${flt.lang ?? ""}|${flt.source ?? ""}|${flt.size ? `${flt.size[0]}-${flt.size[1]}` : ""}|${flt.tags.join(",")}`;
  useEffect(() => {
    setVisible(INITIAL_SOURCES);
    scrollRef?.current?.scrollTo({ top: 0 });
  }, [filterSig, scrollRef]);

  const totalCount = f.view.length;
  const remaining = Math.max(0, totalCount - visible);
  useEffect(() => {
    const node = moreRef.current;
    if (!paginate || !node || remaining <= 0 || typeof IntersectionObserver === "undefined") return;
    const root = scrollRef ? scrollRef.current : (node.closest<HTMLElement>(".sheet-body") ?? null);
    const io = new IntersectionObserver(
      (entries) => entries.some((e) => e.isIntersecting) && setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)),
      { root, rootMargin: "260px 0px" },
    );
    io.observe(node);
    return () => io.disconnect();
  }, [paginate, remaining, totalCount, visible, scrollRef]);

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
    let budget = visible;
    const best = matched > 0 ? view[pickAt]?.r : undefined;
    const showBest = grouped && !!best && budget > 0;
    if (showBest) budget--;

    const visibleRest: RankedStream[] = [];
    const visibleFlat: RankedStream[] = [];
    if (grouped) {
      for (let i = 0; i < matched && budget > 0; i++) {
        if (i === pickAt) continue;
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
      otherHeading = hasOtherEp && hasWrongTitle ? "Other Episodes & Titles" : hasWrongTitle ? "Other Titles" : "Other Episodes";
    }

    const bestSummary = showBest && best ? featuredMatchSummary(f.match(best)) : null;
    return { best, showBest, bestSummary, visibleRest, visibleFlat, visibleOthers, visibleOtherEpisodes, otherHeading };
  }, [f.view, f.matched, f.otherEpisodes, f.match, f.wrongTitle, grouped, pickAt, visible]);

  const loadMore = useCallback(() => setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)), [totalCount]);

  return {
    whole, data, isLoading, isError, error, hidden: data?.hidden ?? 0, f, ready, info, handlePick, showInfo, moreRef,
    grouped, ...sliced, remaining, loadMore,
  };
}

export type SourcesController = ReturnType<typeof useSourcesController>;

export function sourcesEmptyInfo(
  ctrl: SourcesController, tv: boolean, iconSize: number, showSettings: (page: PageId) => void,
): { message: string; actions: { label: string; icon: ReactNode; muted?: boolean; onClick: () => void }[] } | null {
  const { whole, data, isError, error, hidden } = ctrl;
  const retry = { label: "Try Again", icon: <Reset size={iconSize} />, onClick: () => void whole.refetch() };
  const addons = (muted = false) => ({ label: "Manage Add-ons", icon: <Puzzle size={iconSize} />, muted, onClick: () => showSettings("addons") });
  if (isError) return { message: `Couldn't load sources: ${errorMessage(error)}`, actions: [retry] };
  if (!data || data.streams.length) return null;
  if (hidden) {
    return {
      message: `All ${hidden} sources are hidden by your source filters.`,
      actions: [{ label: "Source Filters", icon: <Filters size={iconSize} />, onClick: () => showSettings("sources") }],
    };
  }
  if (data.failed.length > 0) {
    return { message: "Your add-ons didn't respond in time.", actions: tv ? [retry] : [retry, addons(true)] };
  }
  return {
    message: tv ? "No sources found. Manage stream add-ons in desktop mode, or try again." : "No sources found.",
    actions: [tv ? retry : addons()],
  };
}

type InfoTipController = ReturnType<typeof createTooltipController<string>>;

function PressStreamRowButton({
  s, overlay, featured, current, readyAttr, titleAttr, onPick, onInfo, onMenu, children,
}: {
  s: RankedStream; overlay: boolean; featured?: boolean; current?: boolean; readyAttr?: "yes" | "no"; titleAttr?: string;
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
  readiness?: Readiness;
  onPick: (s: RankedStream) => void;
  onInfo: (s: RankedStream, anchor: HTMLElement) => void;
  onMenu?: (s: RankedStream, anchor: HTMLElement) => void;
  infoTip?: InfoTipController;
}) {
  const overlay = variant === "overlay";
  const { row, badges } = useMemo(() => ({ row: sourceRow(s), badges: sourceBadges(s) }), [s]);
  const unplayable = !!s.stream.infoHash && !torrentsPlayHere;
  const isReady = !unplayable && readiness?.state === "ready";
  const note = unplayable ? { short: "Can't play on this device", long: NO_TORRENT_ENGINE } : readiness && readinessNote(readiness);
  const release = s.stream.title ?? s.stream.description;
  const titleAttr = note?.long ? (release ? `${note.long}\n${release}` : note.long) : release || undefined;
  const readyAttr = isReady ? ("yes" as const) : unplayable || readiness?.state === "notReady" ? ("no" as const) : undefined;
  const ref = useRef<HTMLButtonElement>(null);
  const detail = [current ? "Playing" : note?.short, row.detail].filter(Boolean).join(" · ");
  const tagClass = overlay ? "ph-src-tag" : "badge";

  const inner = (
    <>
      <span className={overlay ? "ph-src-lead" : "stream-lead"} aria-hidden>
        {current ? <Check size={overlay ? 15 : 16} strokeWidth={2.5} /> : isReady ? <Instant size={overlay ? 14 : 15} fill="currentColor" strokeWidth={0} /> : null}
      </span>
      <span className={overlay ? "ph-src-text" : "stream-text"}>
        <span className={overlay ? "ph-src-main" : "stream-main"}>
          <span className={overlay ? "ph-src-name" : "stream-title"}>{row.title}</span>
          {badges.map((b) => <span key={b.key} className={tagClass} data-kind={b.kind}>{b.label}</span>)}
          {s.quality.lowQualitySource && <span className={`${tagClass} ${overlay ? "ph-src-tag-bad" : "badge-bad"}`}>CAM</span>}
          {s.stream.infoHash && <span className={tagClass}>Torrent</span>}
        </span>
        {overlay ? (
          detail && <span className="ph-src-detail">{detail}</span>
        ) : (
          <span className="stream-sub t-caption">
            {current ? "Playing · " : note ? `${note.short} · ` : ""}
            {row.detail}
          </span>
        )}
        {featured && matchSummary && <span className={overlay ? "ph-src-why" : "stream-match-pill"}>{matchSummary}</span>}
      </span>
      {row.size && <span className={`${overlay ? "ph-src-size" : "stream-size"} tabular`}>{row.size}</span>}
    </>
  );

  if (overlay || onMenu) {
    return (
      <PressStreamRowButton s={s} overlay={overlay} featured={featured} current={current} readyAttr={readyAttr} titleAttr={titleAttr} onPick={onPick} onInfo={onInfo} onMenu={onMenu}>
        {inner}
      </PressStreamRowButton>
    );
  }

  const infoBtn = (
    <button className="stream-info" aria-label="Source info" onClick={() => onInfo(s, ref.current ?? document.body)}>
      <Info size={18} />
    </button>
  );

  return (
    <div className="stream-row-wrap">
      <button
        ref={ref}
        className="stream-row pressable"
        data-featured={featured || undefined}
        data-current={current || undefined}
        data-ready={readyAttr}
        onClick={() => onPick(s)}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
          onInfo(s, e.currentTarget);
        }}
        title={titleAttr}
      >
        {inner}
      </button>
      {infoTip ? <TooltipTrigger controller={infoTip} payload="Source info" render={infoBtn} /> : infoBtn}
    </div>
  );
});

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
  const tvMode = useTvMode();
  const [infoTip] = useState(() => createTooltipController<string>());
  const rowInfoTip = variant === "list" && !onMenu && !tvMode ? infoTip : undefined;

  const row = (s: RankedStream, featured?: boolean, matchSummary?: string | null) => {
    const key = streamKey(s);
    return (
      <SharedStreamRow
        key={key}
        variant={variant}
        s={s}
        featured={featured}
        matchSummary={matchSummary}
        current={currentKey === key}
        readiness={ctrl.ready.get(key)}
        onPick={ctrl.handlePick}
        onInfo={ctrl.showInfo}
        onMenu={onMenu}
        infoTip={rowInfoTip}
      />
    );
  };

  return (
    <>
      {ctrl.f.matched === 0 && emptyNoMatch}
      {ctrl.showBest && ctrl.best && (
        <>
          <div className={kickerClass}>Best Match</div>
          {row(ctrl.best, true, ctrl.bestSummary)}
          {ctrl.visibleRest.length > 0 && <div className={kickerClass}>More Sources</div>}
          {ctrl.visibleRest.map((s) => row(s))}
        </>
      )}
      {!ctrl.grouped && ctrl.visibleFlat.map((s) => row(s))}
      {ctrl.visibleOthers.length > 0 && (
        <>
          <div className={kickerClass}>Other Sources</div>
          {ctrl.visibleOthers.map((s) => row(s))}
        </>
      )}
      {ctrl.visibleOtherEpisodes.length > 0 && (
        <>
          <div className={kickerClass}>{ctrl.otherHeading}</div>
          {ctrl.visibleOtherEpisodes.map((s) => row(s))}
        </>
      )}
      {ctrl.remaining > 0 && <div ref={ctrl.moreRef} className={variant === "overlay" ? "ph-src-more" : "stream-more"}>{renderMore(ctrl.remaining, ctrl.loadMore)}</div>}
      <div className={footerClass} aria-live="polite">
        {!!ctrl.data?.waiting?.length && (
          <p className={statusClass} role="status">
            <span className="stream-status-dot" aria-hidden />
            <span>Asking {ctrl.data.waiting.join(", ")}…</span>
          </p>
        )}
        {ctrl.hidden > 0 && <p className={noteClass}>{ctrl.hidden} more hidden by Settings → Sources</p>}
        {!!ctrl.data?.failed.length && (
          <p className={noteClass}>
            <AlertCircle size={12} /> No response from {ctrl.data.failed.join(", ")}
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
