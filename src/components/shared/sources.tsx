import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { AlertCircle, Check, Filters, Info, Instant, Puzzle, Reset } from "../icons";
import { useSourceInfo, useSourceRowPress } from "../SourceInfo";
import { Tip } from "../ui/Tooltip";
import { errorMessage } from "../../lib/errors";
import { runtimeSeconds } from "../../lib/format";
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
  const { data: meta } = useMeta(type, videoId.replace(/:\d+:\d+$/, ""));
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const f = useSourceFilters(data?.streams, settings, undefined, runtimeSeconds(meta?.runtime), airedAt(meta, videoId), meta?.details?.originalLanguage, wantedTitle);
  const ready = useReadiness(f.view.slice(0, Math.min(f.matched, READY_CHECKS)).map(({ r }) => r));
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
  const filterSig = `${videoId}|${f.sort}|${JSON.stringify(f.filter)}`;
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

  const shown = f.view.slice(0, f.matched).map(({ r }) => r);
  const others = f.view.slice(f.matched, f.otherEpisodes).map(({ r }) => r);
  const otherEpisodes = f.view.slice(f.otherEpisodes).map(({ r }) => r);
  const grouped = f.sort === "best";
  const bestIndex = grouped ? shown.findIndex((s) => ready.get(streamKey(s))?.state !== "notReady") : -1;
  const pickAt = bestIndex >= 0 ? bestIndex : 0;
  const best = shown[pickAt];
  const rest = shown.filter((_, i) => i !== pickAt);
  const bestSummary = grouped && best ? featuredMatchSummary(f.match(best)) : null;

  let budget = visible;
  const take = (arr: RankedStream[]) => {
    const out = arr.slice(0, budget);
    budget = Math.max(0, budget - out.length);
    return out;
  };
  const showBest = grouped && !!best && budget > 0;
  if (showBest) budget--;
  const visibleRest = grouped ? take(rest) : [];
  const visibleFlat = !grouped ? take(shown) : [];
  const visibleOthers = take(others);
  const visibleOtherEpisodes = take(otherEpisodes);

  const hasOtherEp = otherEpisodes.some((s) => s.otherEpisode);
  const hasWrongTitle = otherEpisodes.some((s) => !!f.wrongTitle(s));
  const otherHeading = hasOtherEp && hasWrongTitle ? "Other Episodes & Titles" : hasWrongTitle ? "Other Titles" : "Other Episodes";
  const loadMore = useCallback(() => setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)), [totalCount]);

  return {
    whole, data, isLoading, isError, error, hidden: data?.hidden ?? 0, f, ready, info, handlePick, showInfo, moreRef,
    shown, grouped, best, bestSummary, showBest, visibleRest, visibleFlat, visibleOthers, visibleOtherEpisodes, otherHeading, remaining, loadMore,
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
}) {
  const overlay = variant === "overlay";
  const row = sourceRow(s);
  const badges = sourceBadges(s);
  const unplayable = !!s.stream.infoHash && !torrentsPlayHere;
  const isReady = !unplayable && readiness?.state === "ready";
  const note = unplayable ? { short: "Can't play on this device", long: NO_TORRENT_ENGINE } : readiness && readinessNote(readiness);
  const ref = useRef<HTMLButtonElement>(null);
  const press = useSourceRowPress({ onPick: () => onPick(s), onInfo: (a) => onInfo(s, a), onMenu: onMenu ? (a) => onMenu(s, a) : undefined });
  const detail = [current ? "Playing" : note?.short, row.detail].filter(Boolean).join(" · ");
  const tagClass = overlay ? "ph-src-tag" : "badge";

  const button = (
    <button
      ref={ref}
      type={overlay ? "button" : undefined}
      className={overlay ? "ph-src-row stream-row" : "stream-row pressable"}
      data-featured={featured || undefined}
      data-current={current || undefined}
      data-ready={isReady ? "yes" : unplayable || readiness?.state === "notReady" ? "no" : undefined}
      onClick={() => onPick(s)}
      {...press}
      title={[note?.long, s.stream.title ?? s.stream.description].filter(Boolean).join("\n") || undefined}
    >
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
    </button>
  );

  if (overlay || onMenu) return button;
  return (
    <div className="stream-row-wrap">
      {button}
      <Tip content="Source info" side="left">
        <button className="stream-info" aria-label="Source info" onClick={() => onInfo(s, ref.current ?? document.body)}>
          <Info size={18} />
        </button>
      </Tip>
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
  const row = (s: RankedStream, featured?: boolean, matchSummary?: string | null) => (
    <SharedStreamRow
      key={streamKey(s)}
      variant={variant}
      s={s}
      featured={featured}
      matchSummary={matchSummary}
      current={currentKey === streamKey(s)}
      readiness={ctrl.ready.get(streamKey(s))}
      onPick={ctrl.handlePick}
      onInfo={ctrl.showInfo}
      onMenu={onMenu}
    />
  );

  return (
    <>
      {!ctrl.shown.length && emptyNoMatch}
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
    </>
  );
}
