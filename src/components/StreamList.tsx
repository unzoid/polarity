import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AlertCircle, Check, Filters, Info, Instant, Puzzle, Reset } from "./icons";
import { useNavigation } from "../lib/router";
import { openSettings, type PageId } from "../lib/settings";
import { useMeta, usePartialStreams, useStreams } from "../lib/net";
import { runtimeSeconds } from "../lib/format";
import { airedAt, NO_TORRENT_ENGINE, READY_CHECKS, readinessNote, sourceKey, sourceRow, useReadiness, useSourceFilters, useTitleSettings, wantedTitleOf } from "../lib/playback";
import { featuredMatchSummary, sourceBadges } from "../lib/playback/sources";
import { torrentsPlayHere } from "../lib/platform";
import type { ContentType, RankedStream, Readiness } from "../lib/types";
import { SourceFilterBar } from "./SourceFilters";
import { Button } from "./ui/Button";
import { errorMessage } from "../lib/errors";
import { Skeleton } from "./ui/Skeleton";
import { createTooltipController, Tooltip, TooltipArrow, TooltipContent, TooltipTrigger } from "./ui/Tooltip";
import { TvSourceMenu, useSourceInfo, useSourceRowPress } from "./SourceInfo";
import { useTvMode } from "../tv/tvMode";

/**
 * Sources for one video, with the filters on top (add-on, resolution,
 * language, size, tags) and the sort. Sorted by best match, the top pick
 * stands out above the rest; any other sort is one plain list.
 */
/** Initial source rows rendered when opening the drawer; additional batches load seamlessly as you scroll. */
const INITIAL_SOURCES = 24;
const SOURCES_STEP = 24;

export function StreamList({
  type,
  videoId,
  currentKey,
  onPick,
  tv = false,
}: {
  type: ContentType;
  videoId: string;
  currentKey?: string;
  onPick: (s: RankedStream) => void;
  /** TV mode: filters as chip rows a remote can reach. */
  tv?: boolean;
}) {
  const { tab } = useNavigation();
  // Desktop settings are the overlay over this page; TV has its own settings screen (no "addons" page on TV).
  const showSettings = (page: PageId) => (tv ? tab({ name: "settings", page }) : openSettings(page));
  const whole = useStreams(type, videoId);
  // While add-ons are still answering, the sources so far: the list fills in as each one does.
  const partial = usePartialStreams(type, videoId);
  const { isError, error } = whole;
  const data = whole.data ?? (whole.isLoading && partial?.streams.length ? partial : undefined);
  const isLoading = whole.isLoading && !data;
  // An anime's languages (default filter, Best Match) are Settings → Anime's (#235).
  const { settings } = useTitleSettings(type, videoId);
  // The title's length, for Best Match's bitrates: its meta is usually already loaded (the page behind this list).
  const baseId = useMemo(() => videoId.replace(/:\d+:\d+$/, ""), [videoId]);
  const { data: meta } = useMeta(type, baseId);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const runtimeSec = useMemo(() => runtimeSeconds(meta?.runtime), [meta?.runtime]);
  const aired = useMemo(() => airedAt(meta, videoId), [meta, videoId]);
  const f = useSourceFilters(data?.streams, settings, undefined, runtimeSec, aired, meta?.details?.originalLanguage, wantedTitle);
  // The first few sources in view get a look ahead of time (#21).
  const readyTargets = useMemo(() => {
    const n = Math.min(f.matched, READY_CHECKS);
    const out: RankedStream[] = new Array(n);
    for (let i = 0; i < n; i++) out[i] = f.view[i].r;
    return out;
  }, [f.view, f.matched]);
  const ready = useReadiness(readyTargets);
  // A source's "i" panel (#229); on TV, the row's menu that leads to it.
  const info = useSourceInfo(tv);
  const tvMode = useTvMode();
  const [infoTip] = useState(() => createTooltipController<string>());
  const [menu, setMenu] = useState<{ s: RankedStream; anchor: HTMLElement } | null>(null);
  const onPickRef = useRef(onPick);
  onPickRef.current = onPick;
  const handlePick = useCallback((s: RankedStream) => onPickRef.current(s), []);
  const infoRef = useRef({ info, f });
  infoRef.current = { info, f };
  const showInfo = useCallback(
    (s: RankedStream, anchor: HTMLElement) =>
      infoRef.current.info.show(
        s,
        sourceRow(s).title,
        {
          filter: infoRef.current.f.filter,
          sort: infoRef.current.f.sort,
          match: infoRef.current.f.match(s),
          wrongTitle: infoRef.current.f.wrongTitle(s),
          best: infoRef.current.f.bestMatch,
        },
        anchor,
      ),
    [],
  );
  const openMenu = useCallback((s: RankedStream, anchor: HTMLElement) => setMenu({ s, anchor }), []);
  // Cap initial DOM rows to keep opening the Sources drawer instant even when add-ons return 200+ streams;
  // scrolling near the bottom automatically appends the next batch via IntersectionObserver.
  const [visible, setVisible] = useState(INITIAL_SOURCES);
  const moreRef = useRef<HTMLDivElement>(null);
  const flt = f.filter;
  const filterSig = `${videoId}|${f.sort}|${flt.res ?? ""}|${flt.addon ?? ""}|${flt.lang ?? ""}|${flt.source ?? ""}|${flt.size ? `${flt.size[0]}-${flt.size[1]}` : ""}|${flt.tags.join(",")}`;
  useEffect(() => setVisible(INITIAL_SOURCES), [filterSig]);
  const totalCount = f.view.length;
  const remaining = Math.max(0, totalCount - visible);
  useEffect(() => {
    const node = moreRef.current;
    if (!node || remaining <= 0 || typeof IntersectionObserver === "undefined") return;
    const root = node.closest<HTMLElement>(".sheet-body") ?? null;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setVisible((n) => Math.min(totalCount, n + SOURCES_STEP));
      },
      { root, rootMargin: "260px 0px" },
    );
    io.observe(node);
    return () => io.disconnect();
  }, [remaining, totalCount, visible]);

  const grouped = f.sort === "best";
  // Don't feature a known-dead source as Best Match when a working source exists right below it.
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

    let otherEpisodesLabel = "";
    if (visibleOtherEpisodes.length > 0) {
      let hasOtherEp = false;
      let hasWrongTitle = false;
      for (let i = otherEpStart; i < view.length; i++) {
        const s = view[i].r;
        if (!hasOtherEp && s.otherEpisode) hasOtherEp = true;
        if (!hasWrongTitle && f.wrongTitle(s)) hasWrongTitle = true;
        if (hasOtherEp && hasWrongTitle) break;
      }
      otherEpisodesLabel =
        hasOtherEp && hasWrongTitle ? "Other Episodes & Titles" : hasWrongTitle ? "Other Titles" : "Other Episodes";
    }

    const bestSummary = showBest && best ? featuredMatchSummary(f.match(best)) : null;
    return { best, showBest, bestSummary, visibleRest, visibleFlat, visibleOthers, visibleOtherEpisodes, otherEpisodesLabel };
  }, [f.view, f.matched, f.otherEpisodes, f.match, f.wrongTitle, grouped, pickAt, visible]);

  const showMore = useCallback(() => setVisible((n) => Math.min(totalCount, n + SOURCES_STEP)), [totalCount]);

  if (isLoading) {
    return (
      <div className="stream-list" aria-busy="true" aria-label="Loading sources">
        {Array.from({ length: 5 }, (_, i) => (
          <div key={i} className="stream-skeleton-row" data-featured={i === 0 || undefined} aria-hidden>
            <Skeleton className="stream-skeleton-lead" />
            <div className="stream-skeleton-text">
              <div className="stream-skeleton-main">
                <Skeleton shape="line" width={i === 0 ? "5.5rem" : "4.5rem"} height="0.95rem" />
                <Skeleton className="stream-skeleton-badge" />
                {i < 2 && <Skeleton className="stream-skeleton-badge" />}
              </div>
              <Skeleton shape="line" width={i % 2 === 0 ? "62%" : "48%"} height="0.75rem" />
            </div>
            <Skeleton shape="line" width="3.25rem" height="0.85rem" />
          </div>
        ))}
      </div>
    );
  }
  if (isError) {
    return (
      <div className="stream-empty">
        <p className="t-body muted">Couldn't load sources: {errorMessage(error)}</p>
        <Button variant="glass" onClick={() => void whole.refetch()}>
          <Reset size={18} />
          Try Again
        </Button>
      </div>
    );
  }
  if (!data) return null;

  const hidden = data.hidden ?? 0;
  if (!data.streams.length) {
    const timedOut = !hidden && data.failed.length > 0;
    return (
      <div className="stream-empty">
        <p className="t-body muted">
          {hidden
            ? `All ${hidden} sources are hidden by your source filters.`
            : timedOut
              ? "Your add-ons didn't respond in time."
              : tv
                ? "No sources found. Manage stream add-ons in desktop mode, or try again."
                : "No sources found."}
        </p>
        <div className="stream-empty-actions">
          {hidden ? (
            <Button variant="glass" onClick={() => showSettings("sources")}>
              <Filters size={18} />
              Source Filters
            </Button>
          ) : timedOut ? (
            <>
              <Button variant="glass" onClick={() => void whole.refetch()}>
                <Reset size={18} />
                Try Again
              </Button>
              {!tv && (
                <Button variant="plain" onClick={() => showSettings("addons")}>
                  <Puzzle size={18} />
                  Manage Add-ons
                </Button>
              )}
            </>
          ) : tv ? (
            <Button variant="glass" onClick={() => void whole.refetch()}>
              <Reset size={18} />
              Try Again
            </Button>
          ) : (
            <Button variant="glass" onClick={() => showSettings("addons")}>
              <Puzzle size={18} />
              Manage Add-ons
            </Button>
          )}
        </div>
      </div>
    );
  }

  const { best, showBest, bestSummary, visibleRest, visibleFlat, visibleOthers, visibleOtherEpisodes, otherEpisodesLabel } = sliced;
  const rowMenu = tv ? openMenu : undefined;
  const rowInfoTip = !tv && !tvMode ? infoTip : undefined;
  const renderRow = (s: RankedStream, featured = false, matchSummary: string | null = null) => {
    const key = streamKey(s);
    return (
      <StreamRow
        key={key}
        s={s}
        featured={featured || undefined}
        matchSummary={matchSummary}
        current={currentKey === key}
        readiness={ready.get(key)}
        onPick={handlePick}
        onInfo={showInfo}
        onMenu={rowMenu}
        infoTip={rowInfoTip}
      />
    );
  };

  return (
    <div className="stream-list">
      <SourceFilterBar f={f} tv={tv} />

      {f.matched === 0 && (
        <div className="stream-empty">
          <p className="t-body muted">No sources match these filters.</p>
          <Button variant="glass" onClick={f.clear}>
            Clear Filters
          </Button>
        </div>
      )}

      {/* Sorted by best match, the top pick is set apart; the quality control
          above already sorts by picture, so the rest is one plain list. */}
      {showBest && best && (
        <>
          <div className="stream-group-label t-micro faint">Best Match</div>
          {renderRow(best, true, bestSummary)}
          {visibleRest.length > 0 && <div className="stream-group-label t-micro faint">More Sources</div>}
          {visibleRest.map((s) => renderRow(s))}
        </>
      )}
      {!grouped && visibleFlat.map((s) => renderRow(s))}
      {visibleOthers.length > 0 && (
        <>
          <div className="stream-group-label t-micro faint">Other Sources</div>
          {visibleOthers.map((s) => renderRow(s))}
        </>
      )}

      {visibleOtherEpisodes.length > 0 && (
        <>
          <div className="stream-group-label t-micro faint">{otherEpisodesLabel}</div>
          {visibleOtherEpisodes.map((s) => renderRow(s))}
        </>
      )}

      {remaining > 0 && (
        <div ref={moreRef} className="stream-more">
          <Button variant="plain" size="sm" onClick={showMore}>
            Show more ({remaining} left)
          </Button>
        </div>
      )}

      <div className="stream-footer" aria-live="polite">
        {!!data.waiting?.length && (
          <p className="stream-status t-caption" role="status">
            <span className="stream-status-dot" aria-hidden />
            <span>Asking {data.waiting.join(", ")}…</span>
          </p>
        )}
        {hidden > 0 && <p className="stream-failed t-caption faint">{hidden} more hidden by Settings → Sources</p>}
        {data.failed.length > 0 && (
          <p className="stream-failed t-caption faint">
            <AlertCircle size={12} /> No response from {data.failed.join(", ")}
          </p>
        )}
      </div>
      {rowInfoTip && (
        <Tooltip controller={rowInfoTip} delay={450}>
          <TooltipContent<string> className="ui-tip" side="left" sideOffset={7} collisionPadding={10} arrowPadding={8}>
            {({ payload }) =>
              payload ? (
                <>
                  <TooltipArrow className="ui-tip-arrow" />
                  <span className="ui-tip-text">{payload}</span>
                </>
              ) : null
            }
          </TooltipContent>
        </Tooltip>
      )}
      {menu && (
        <TvSourceMenu
          anchor={menu.anchor}
          onClose={() => {
            setMenu(null);
            menu.anchor.focus({ preventScroll: true });
          }}
          onInfo={() => {
            setMenu(null);
            showInfo(menu.s, menu.anchor);
          }}
          onPlay={() => {
            setMenu(null);
            onPick(menu.s);
          }}
        />
      )}
      {info.panel}
    </div>
  );
}

type InfoTipController = ReturnType<typeof createTooltipController<string>>;

/** TV-only wrapper that attaches hold-OK / menu-key handlers without costing desktop rows hooks or closures. */
function TvStreamRowButton({
  s,
  featured,
  current,
  readyAttr,
  titleAttr,
  onPick,
  onInfo,
  onMenu,
  children,
}: {
  s: RankedStream;
  featured?: boolean;
  current?: boolean;
  readyAttr?: "yes" | "no";
  titleAttr?: string;
  onPick: (s: RankedStream) => void;
  onInfo: (s: RankedStream, anchor: HTMLElement) => void;
  onMenu: (s: RankedStream, anchor: HTMLElement) => void;
  children: ReactNode;
}) {
  const handlePick = useCallback(() => onPick(s), [onPick, s]);
  const handleInfo = useCallback((a: HTMLElement) => onInfo(s, a), [onInfo, s]);
  const handleMenu = useCallback((a: HTMLElement) => onMenu(s, a), [onMenu, s]);
  const press = useSourceRowPress({ onPick: handlePick, onInfo: handleInfo, onMenu: handleMenu });
  return (
    <button
      className="stream-row pressable"
      data-featured={featured}
      data-current={current}
      data-ready={readyAttr}
      onClick={handlePick}
      {...press}
      title={titleAttr}
    >
      {children}
    </button>
  );
}

const StreamRow = memo(function StreamRow({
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
  s: RankedStream;
  featured?: boolean;
  matchSummary?: string | null;
  current?: boolean;
  /** What a look at the link ahead of time found (#21); unchecked rows look as before. */
  readiness?: Readiness;
  onPick: (s: RankedStream) => void;
  /** The source's "i" panel (#229), opened from this row. */
  onInfo: (s: RankedStream, anchor: HTMLElement) => void;
  /** TV: the row's menu (Info, Play), from holding OK or the options button. */
  onMenu?: (s: RankedStream, anchor: HTMLElement) => void;
  /** Shared tooltip controller for the desktop "i" button (avoids mounting 24–200 Tip instances). */
  infoTip?: InfoTipController;
}) {
  const { row, badges } = useMemo(() => ({ row: sourceRow(s), badges: sourceBadges(s) }), [s]);
  // No torrent engine here (iOS, #458): the row says so, whatever a check found.
  const unplayable = !!s.stream.infoHash && !torrentsPlayHere;
  const isReady = !unplayable && readiness?.state === "ready";
  const note = unplayable ? { short: "Can't play on this device", long: NO_TORRENT_ENGINE } : readiness && readinessNote(readiness);
  // The release name is for the curious: on hover, not in the row.
  const release = s.stream.title ?? s.stream.description;
  const titleAttr = note?.long ? (release ? `${note.long}\n${release}` : note.long) : release || undefined;
  const readyAttr = isReady ? ("yes" as const) : unplayable || readiness?.state === "notReady" ? ("no" as const) : undefined;
  const ref = useRef<HTMLButtonElement>(null);

  const inner = (
    <>
      <span className="stream-lead" aria-hidden>
        {current ? <Check size={16} strokeWidth={2.5} /> : isReady ? <Instant size={15} fill="currentColor" strokeWidth={0} /> : null}
      </span>
      <span className="stream-text">
        <span className="stream-main">
          <span className="stream-title">{row.title}</span>
          {badges.map((b) => (
            <span key={b.key} className="badge" data-kind={b.kind}>
              {b.label}
            </span>
          ))}
          {s.quality.lowQualitySource && <span className="badge badge-bad">CAM</span>}
          {s.stream.infoHash && <span className="badge">Torrent</span>}
        </span>
        <span className="stream-sub t-caption">
          {current ? "Playing · " : note ? `${note.short} · ` : ""}
          {row.detail}
        </span>
        {featured && matchSummary && <span className="stream-match-pill">{matchSummary}</span>}
      </span>
      {row.size && <span className="stream-size tabular">{row.size}</span>}
    </>
  );

  if (onMenu) {
    return (
      <TvStreamRowButton
        s={s}
        featured={featured}
        current={current}
        readyAttr={readyAttr}
        titleAttr={titleAttr}
        onPick={onPick}
        onInfo={onInfo}
        onMenu={onMenu}
      >
        {inner}
      </TvStreamRowButton>
    );
  }

  const infoBtn = (
    <button className="stream-info" aria-label="Source info" onClick={() => onInfo(s, ref.current ?? document.body)}>
      <Info size={18} />
    </button>
  );

  // Desktop: the "i" sits on the row's right, shown while the row is hovered or focused (sheet.css).
  return (
    <div className="stream-row-wrap">
      <button
        ref={ref}
        className="stream-row pressable"
        data-featured={featured}
        data-current={current}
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

export function streamKey(s: RankedStream | { stream: RankedStream["stream"] }) {
  return sourceKey(s.stream);
}
