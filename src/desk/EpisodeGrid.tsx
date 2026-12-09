import { QueryClientContext } from "@tanstack/react-query";
import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { Toggle } from "@ui-sdk/react/toggle";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent as ReactFormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { cardMenu } from "../components/CardMenu";
import { Pause, Trash } from "../components/icons";
import { Img } from "../components/Img";
import { episodeTiming } from "../components/shared/title/titleModel";
import { Tip } from "../components/ui/Tooltip";
import type { EpisodeFlags } from "../lib/anime";
import {
  buildRestoreRows,
  computeBingeEstimate,
  episodesUpTo,
  formatBingeMinutes,
  formatMarkUpToLabel,
  parseRuntimeMinutes,
  rememberEpisodeBatchUndo,
} from "../lib/anime/bingePlan";
import { isReleased } from "../lib/format";
import { useT } from "../lib/i18n";
import {
  batchFraction,
  batchKey,
  cancelBatch,
  downloadBatch,
  episodeEntry,
  markWatched,
  pauseBatch,
  removeDownloads,
  resumeBatch,
  useBatch,
  useDownloads,
  watchedFraction,
  type Download,
  type DownloadState,
} from "../lib/library";
import {
  beginPaintDrag,
  clearSelection,
  EMPTY_SELECTION,
  isSelecting,
  pruneSelection,
  selectAllSelectable,
  selectRange,
  selectUnwatched,
  summarizeSelection,
  toggleEpisode,
  updatePaintDrag,
  type EpisodeSelectionState,
  type PaintDragSession,
  type SelectableEpisode,
} from "../lib/library/episodeSelection";
import { loadCoordinator, prefetchStreams, TIER } from "../lib/net";
import { isSettingsOpen } from "../lib/settings";
import type { EpisodeLayout, Meta, Progress, Video } from "../lib/types";
import { cardArtUrl, dismissDepth, sizedArt } from "../lib/ui";
import { SCROLLER_SELECTOR } from "../lib/ui/viewport";
import { useVerticalWindow } from "../lib/ui/windowing";
import { IconCheck, IconClose, IconDownload, IconPlay } from "../phone/icons";
import { EpisodeBatchUndoToast } from "./EpisodeBatchUndoToast";

const WINDOW_THRESHOLD = 100;
const JUMP_HIGHLIGHT_MS = 1_200;
const JUMP_MISS_MS = 420;
const JUMP_HINT_MS = 2_400;
const EMPTY_DOWNLOADS: readonly Download[] = [];
const ESCAPE_OVERLAY_TARGET =
  '[role="menu"], [role="listbox"], [role="dialog"]:not(.dk-dlg-frame), [data-slot="menu-popup"], [data-slot="popover-content"], .shud-dialog, .cmdp-dialog, .dk-cmd-panel, .dk-pick-dlg, .t3s, .dk-ws-layer, .dk-ratings-overlay, .dk-list';
const ESCAPE_OPEN_OVERLAY =
  '[role="menu"]:not([hidden]), [role="dialog"]:not(.dk-dlg-frame):not([hidden]):not([data-closed]), [data-slot="menu-popup"]:not([hidden]), [data-slot="popover-content"]:not([hidden]), .shud-dialog:not([hidden]), .cmdp-dialog:not([hidden]), .dk-cmd-panel:not([hidden]), .dk-pick-dlg:not([hidden]), .t3s:not([hidden]):not([data-closed]), .dk-ws-layer:not([hidden]), .dk-ratings-overlay:not([hidden]), .dk-list:not([hidden])';

function findTileButton(root: HTMLElement | null, id: string): HTMLButtonElement | null {
  if (!root) return null;
  const tiles = root.querySelectorAll<HTMLButtonElement>("button.dk-epg-tile[data-ep-id]");
  for (let i = 0; i < tiles.length; i++) {
    if (tiles[i].dataset.epId === id) return tiles[i];
  }
  return null;
}

function colsForDialogWidth(width: number): number {
  if (width <= 0) return 10;
  if (width <= 400) return 5;
  if (width <= 560) return 6;
  if (width <= 760) return 8;
  return 10;
}

interface TilePayload {
  video: Video;
  number: number;
  flag?: EpisodeFlags;
  progress?: Progress;
  s: ReturnType<typeof episodeTiming>;
  isUpNext: boolean;
  downloaded: boolean;
  downloading: boolean;
  fallbackStill?: string;
}

export interface EpisodeGridProps {
  meta?: Meta;
  episodes: readonly Video[];
  totalCount?: number;
  watchedTotal?: number;
  numbers?: Map<string, number>;
  progress: Map<string, Progress>;
  upNextId?: string;
  upNextNumber?: number;
  onJumpUpNext?: () => void;
  flagFor?: (v: Video) => EpisodeFlags | undefined;
  fallbackBg?: string;
  runtime?: string;
  isPlayable?: (v: Video) => boolean;
  onPlay: (v: Video) => void;
}

interface PendingDrag {
  pointerId: number;
  startId: string;
  shiftKey: boolean;
  additive: boolean;
  session: PaintDragSession | null;
  lastId: string;
}

const GRID_CELLS = [
  [2.5, 2.5, 1], [7.9, 2.5, 0.7], [13.3, 2.5, 0.45],
  [2.5, 7.9, 0.7], [7.9, 7.9, 1], [13.3, 7.9, 0.7],
  [2.5, 13.3, 0.45], [7.9, 13.3, 0.7], [13.3, 13.3, 1],
] as const;

/** Episode layout switcher: Side by side (`row`), Listed (`list`), and Compact grid (`grid`) when `allowGrid`. */
export const EpisodeLayoutSwitch = memo(function EpisodeLayoutSwitch({
  value,
  allowGrid,
  onChange,
}: {
  value: EpisodeLayout;
  allowGrid: boolean;
  onChange: (next: EpisodeLayout) => void;
}) {
  const t = useT();
  const effective: EpisodeLayout = value === "grid" && !allowGrid ? "row" : value;
  return (
    <SegmentedControl className="dk-eps-radios" aria-label={t("detail.episode.layout")} value={effective} onValueChange={(next) => { if (next === "row" || next === "list" || next === "grid") onChange(next); }}>
      <SegmentedControlIndicator className="dk-eps-seg-ind" />
      <Tip content={t("detail.episode.sideBySide")} side="top">
        <SegmentedControlItem value="row" className="dk-eps-seg-btn" aria-label={t("detail.episode.sideBySide")}>
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden><rect x="2" y="5" width="7" height="10" rx="2" fill="currentColor" /><rect x="11" y="5" width="7" height="10" rx="2" fill="currentColor" opacity="0.55" /></svg>
        </SegmentedControlItem>
      </Tip>
      <Tip content={t("detail.episode.listed")} side="top">
        <SegmentedControlItem value="list" className="dk-eps-seg-btn" aria-label={t("detail.episode.listed")}>
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden><rect x="2" y="3.5" width="16" height="5.5" rx="1.8" fill="currentColor" /><rect x="2" y="11" width="16" height="5.5" rx="1.8" fill="currentColor" opacity="0.55" /></svg>
        </SegmentedControlItem>
      </Tip>
      {allowGrid && (
        <Tip content={t("detail.episode.compactGrid")} side="top">
          <SegmentedControlItem value="grid" className="dk-eps-seg-btn" aria-label={t("detail.episode.compactGrid")}>
            <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden>{GRID_CELLS.map(([x, y, o], i) => <rect key={i} x={x} y={y} width="4.2" height="4.2" rx="1.2" fill="currentColor" opacity={o === 1 ? undefined : o} />)}</svg>
          </SegmentedControlItem>
        </Tip>
      )}
    </SegmentedControl>
  );
});

/** Compact numbered episode grid with hover preview tooltip, filters, Shift-range multi-select, and batch actions. */
export const EpisodeGrid = memo(function EpisodeGrid(props: EpisodeGridProps) {
  const qc = useContext(QueryClientContext);
  return qc ? <EpisodeGridWithDownloads {...props} /> : <EpisodeGridInner {...props} downloads={EMPTY_DOWNLOADS} />;
});

function EpisodeGridWithDownloads(props: EpisodeGridProps) {
  const { data } = useDownloads();
  return <EpisodeGridInner {...props} downloads={data ?? EMPTY_DOWNLOADS} />;
}

function EpisodeGridInner({
  meta,
  episodes,
  totalCount,
  watchedTotal = 0,
  numbers,
  progress,
  upNextId,
  upNextNumber,
  onJumpUpNext,
  flagFor,
  fallbackBg,
  runtime,
  isPlayable,
  onPlay,
  downloads,
}: EpisodeGridProps & { downloads: readonly Download[] }) {
  const tr = useT();
  const [reversed, setReversed] = useState(false);
  const [hideFiller, setHideFiller] = useState(false);
  const [hideWatched, setHideWatched] = useState(false);
  const [selection, setSelection] = useState<EpisodeSelectionState>(EMPTY_SELECTION);
  const [shiftHeld, setShiftHeld] = useState(false);
  const [dragPainting, setDragPainting] = useState(false);
  const [activeBatchKey, setActiveBatchKey] = useState<string | null>(null);
  const [busyWatched, setBusyWatched] = useState(false);
  const [busyRemove, setBusyRemove] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [jumpValue, setJumpValue] = useState("");
  const [jumpMiss, setJumpMiss] = useState(false);
  const [jumpHint, setJumpHint] = useState<string | null>(null);
  const [jumpedId, setJumpedId] = useState<string | null>(null);
  const [jumpTarget, setJumpTarget] = useState<{ id: string; index: number; seq: number } | null>(null);

  const gridRootRef = useRef<HTMLDivElement>(null);
  const jumpInputRef = useRef<HTMLInputElement>(null);
  const jumpSeqRef = useRef(0);
  const jumpHighlightTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const jumpMissTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const jumpHintTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const feedbackTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingDragRef = useRef<PendingDrag | null>(null);
  const suppressClickRef = useRef(false);
  const suppressTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dragCleanupRef = useRef<(() => void) | null>(null);
  const prefetchTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const prefetchIdRef = useRef<string | null>(null);

  const fallbackStill = fallbackBg ?? cardArtUrl(meta?.background, "landscape");

  const downloadStateById = useMemo(() => {
    const map = new Map<string, DownloadState>();
    for (let i = 0; i < downloads.length; i++) map.set(downloads[i].id, downloads[i].state);
    return map;
  }, [downloads]);

  const { tiles, fillerCount, recapCount, watchedInSlice, upcomingCount, downloadedInSlice, playableCount } = useMemo(() => {
    let fillers = 0, recaps = 0, watchedCount = 0, upcoming = 0, downloadedCount = 0, playable = 0;
    const built: TilePayload[] = episodes.map((video) => {
      const p = progress.get(video.id);
      const s = episodeTiming(video, p, { runtime, isPlayable });
      const flag = flagFor?.(video);
      const dlState = downloadStateById.get(video.id);
      const downloaded = dlState === "done";
      const downloading = dlState === "downloading" || dlState === "paused";
      if (flag?.filler) fillers++;
      if (flag?.recap) recaps++;
      if (s.watched) watchedCount++;
      if (s.unreleased) upcoming++;
      else playable++;
      if (downloaded) downloadedCount++;
      return {
        video,
        number: numbers?.get(video.id) ?? video.episode,
        flag,
        progress: p,
        s,
        isUpNext: video.id === upNextId,
        downloaded,
        downloading,
        fallbackStill,
      };
    });
    return {
      tiles: built,
      fillerCount: fillers,
      recapCount: recaps,
      watchedInSlice: watchedCount,
      upcomingCount: upcoming,
      downloadedInSlice: downloadedCount,
      playableCount: playable,
    };
  }, [episodes, numbers, progress, flagFor, isPlayable, upNextId, fallbackStill, runtime, downloadStateById]);

  const visible = useMemo(() => {
    let out = tiles;
    if (hideFiller && fillerCount > 0) out = out.filter((t) => !t.flag?.filler);
    if (hideWatched && watchedInSlice > 0) out = out.filter((t) => !t.s.watched);
    return reversed ? [...out].reverse() : out;
  }, [tiles, hideFiller, fillerCount, hideWatched, watchedInSlice, reversed]);

  const selectableVisible: readonly SelectableEpisode[] = useMemo(
    () => visible.map((t) => ({ id: t.video.id, selectable: !t.s.unreleased, watched: t.s.watched, downloaded: t.downloaded })),
    [visible],
  );

  // Prune any selected IDs whenever visible selectable episodes change (filters, watched state, or season swap).
  useEffect(() => {
    const valid = new Set<string>();
    for (let i = 0; i < selectableVisible.length; i++) {
      if (selectableVisible[i].selectable) valid.add(selectableVisible[i].id);
    }
    setSelection((prev) => pruneSelection(prev, valid));
  }, [selectableVisible]);

  // Clear stale jumpTarget whenever the visible episode list changes so resizes never scroll to an old index.
  useEffect(() => {
    setJumpTarget(null);
  }, [visible]);

  const selecting = isSelecting(selection);
  const summary = useMemo(
    () => summarizeSelection(selection.selected, selectableVisible),
    [selection.selected, selectableVisible],
  );

  const selectedTiles = useMemo(
    () => (selection.selected.size === 0 ? [] : visible.filter((t) => !t.s.unreleased && selection.selected.has(t.video.id))),
    [visible, selection.selected],
  );
  const downloadableSelected = useMemo(
    () => selectedTiles.filter((t) => !t.downloaded && !t.downloading),
    [selectedTiles],
  );
  const downloadedSelectedIds = useMemo(
    () => selectedTiles.filter((t) => t.downloaded).map((t) => t.video.id),
    [selectedTiles],
  );

  const activeBatch = useBatch(activeBatchKey ?? "");
  const runningBatch =
    activeBatch && (activeBatch.state === "running" || activeBatch.state === "paused")
      ? { ...activeBatch, state: activeBatch.state }
      : null;
  const batchRunning = runningBatch !== null;

  const showFeedback = useCallback((msg: string) => {
    if (feedbackTimerRef.current) clearTimeout(feedbackTimerRef.current);
    setFeedback(msg);
    feedbackTimerRef.current = setTimeout(() => {
      feedbackTimerRef.current = null;
      setFeedback(null);
    }, 2400);
  }, []);

  const prevBatchStateRef = useRef<string | undefined>(undefined);
  useEffect(() => {
    const prev = prevBatchStateRef.current;
    prevBatchStateRef.current = activeBatch?.state;
    if (activeBatch && prev && prev !== activeBatch.state && activeBatch.state === "finished") {
      if (activeBatch.failed > 0 && activeBatch.done === 0) {
        showFeedback(tr("detail.episode.downloadsFailedFeedback", { count: activeBatch.failed }));
      } else if (activeBatch.failed > 0) {
        showFeedback(tr("detail.episode.downloadedPartialFeedback", { done: activeBatch.done, failed: activeBatch.failed }));
      } else if (activeBatch.done > 0) {
        showFeedback(tr("detail.episode.downloadedCountFeedback", { count: activeBatch.done }));
      }
    }
  }, [activeBatch, showFeedback, tr]);

  useEffect(() => {
    return () => {
      if (feedbackTimerRef.current) clearTimeout(feedbackTimerRef.current);
      if (suppressTimerRef.current) clearTimeout(suppressTimerRef.current);
      if (jumpHighlightTimerRef.current) clearTimeout(jumpHighlightTimerRef.current);
      if (jumpMissTimerRef.current) clearTimeout(jumpMissTimerRef.current);
      if (jumpHintTimerRef.current) clearTimeout(jumpHintTimerRef.current);
      if (prefetchTimerRef.current) clearTimeout(prefetchTimerRef.current);
      dragCleanupRef.current?.();
    };
  }, []);

  // Track Shift key globally so text selection is suppressed immediately on hold.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => { if (e.key === "Shift") setShiftHeld(true); };
    const onKeyUp = (e: KeyboardEvent) => { if (e.key === "Shift") setShiftHeld(false); };
    const onBlur = () => setShiftHeld(false);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, []);

  // Escape exits selection mode in capture phase before the parent TitleDialog can close,
  // unless another higher overlay (menu, popover, palette, HUD, picker, settings) or stacked title covers it.
  useEffect(() => {
    if (!selecting) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || e.isComposing) return;
      if (gridRootRef.current?.closest("[inert]")) return;
      if (dismissDepth() > 0 || isSettingsOpen()) return;
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)) return;
      if (target?.closest?.(ESCAPE_OVERLAY_TARGET)) return;
      if (document.querySelector(ESCAPE_OPEN_OVERLAY)) return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      setSelection(EMPTY_SELECTION);
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [selecting]);

  // Refs for stable event callbacks so EpisodeTile memoization holds across 1,000+ tiles.
  const episodesRef = useRef(episodes);
  episodesRef.current = episodes;
  const progressRef = useRef(progress);
  progressRef.current = progress;
  const numbersRef = useRef(numbers);
  numbersRef.current = numbers;
  const isPlayableRef = useRef(isPlayable);
  isPlayableRef.current = isPlayable;
  const hideFillerRef = useRef(hideFiller);
  hideFillerRef.current = hideFiller;
  const flagForRef = useRef(flagFor);
  flagForRef.current = flagFor;
  const visibleRef = useRef(visible);
  visibleRef.current = visible;
  const selectableVisibleRef = useRef(selectableVisible);
  selectableVisibleRef.current = selectableVisible;
  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const onPlayRef = useRef(onPlay);
  onPlayRef.current = onPlay;

  const advanceDrag = useCallback((targetId: string) => {
    const pending = pendingDragRef.current;
    if (!pending) return;
    if (!pending.session) {
      if (targetId === pending.startId) return;
      const started = beginPaintDrag(selectionRef.current, pending.startId, selectableVisibleRef.current, {
        additive: pending.shiftKey ? pending.additive : true,
        toggleMode: !pending.shiftKey,
      });
      if (!started) return;
      pending.session = started.drag;
      pending.lastId = targetId;
      setDragPainting(true);
      setSelection(updatePaintDrag(started.state, started.drag, targetId, selectableVisibleRef.current));
      return;
    }
    if (pending.lastId === targetId) return;
    pending.lastId = targetId;
    setSelection((prev) => updatePaintDrag(prev, pending.session!, targetId, selectableVisibleRef.current));
  }, []);

  const finishPendingDrag = useCallback((pointerId: number, suppressClick: boolean) => {
    const pending = pendingDragRef.current;
    if (!pending || pointerId !== pending.pointerId) return;
    dragCleanupRef.current?.();
    if (pending.session) {
      if (suppressClick) {
        suppressClickRef.current = true;
        if (suppressTimerRef.current) clearTimeout(suppressTimerRef.current);
        suppressTimerRef.current = setTimeout(() => {
          suppressClickRef.current = false;
          suppressTimerRef.current = null;
        }, 80);
      }
      setDragPainting(false);
    }
    pendingDragRef.current = null;
  }, []);

  const warmEpisodeStreams = useCallback((videoId: string) => {
    if (loadCoordinator.shouldShed(TIER.bestEffort)) return;
    void prefetchStreams("series", videoId).catch(() => {});
  }, []);

  const scheduleEpisodePrefetch = useCallback((videoId: string) => {
    if (prefetchIdRef.current === videoId && prefetchTimerRef.current) return;
    if (prefetchTimerRef.current) clearTimeout(prefetchTimerRef.current);
    prefetchIdRef.current = videoId;
    prefetchTimerRef.current = setTimeout(() => {
      prefetchTimerRef.current = null;
      warmEpisodeStreams(videoId);
    }, 90);
  }, [warmEpisodeStreams]);

  const cancelEpisodePrefetch = useCallback(() => {
    if (prefetchTimerRef.current) {
      clearTimeout(prefetchTimerRef.current);
      prefetchTimerRef.current = null;
    }
    prefetchIdRef.current = null;
  }, []);

  const handleTilePointerDown = useCallback(
    (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => {
      if (tile.s.unreleased || e.button !== 0) return;
      const curSelecting = isSelecting(selectionRef.current);
      const ctrlOnly = (e.ctrlKey || e.metaKey) && !e.shiftKey;
      if (!e.shiftKey && !curSelecting && !ctrlOnly && e.pointerType !== "touch") {
        cancelEpisodePrefetch();
        warmEpisodeStreams(tile.video.id);
      }
      if (e.shiftKey) e.preventDefault();
      if ((!e.shiftKey && !curSelecting) || ctrlOnly) return;

      dragCleanupRef.current?.();
      const pid = e.pointerId ?? 0;
      pendingDragRef.current = {
        pointerId: pid,
        startId: tile.video.id,
        shiftKey: e.shiftKey,
        additive: e.ctrlKey || e.metaKey,
        session: null,
        lastId: tile.video.id,
      };

      const finish = (ev: PointerEvent) => {
        finishPendingDrag(ev.pointerId ?? 0, true);
      };

      const onMove = (ev: PointerEvent) => {
        const pending = pendingDragRef.current;
        if (!pending || (ev.pointerId ?? 0) !== pending.pointerId) return;
        if ((ev.buttons & 1) === 0) {
          finishPendingDrag(ev.pointerId ?? 0, false);
          return;
        }
        let hit: HTMLElement | null = null;
        if (typeof document.elementFromPoint === "function") {
          hit = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-ep-id]") ?? null;
        }
        if (!hit && ev.target instanceof Element) {
          hit = ev.target.closest<HTMLElement>("[data-ep-id]");
        }
        if (hit?.dataset.epId && !hit.hasAttribute("data-unreleased")) {
          advanceDrag(hit.dataset.epId);
        }
      };

      const cleanup = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", finish);
        window.removeEventListener("pointercancel", finish);
        dragCleanupRef.current = null;
      };

      dragCleanupRef.current = cleanup;
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", finish);
      window.addEventListener("pointercancel", finish);
    },
    [advanceDrag, finishPendingDrag, cancelEpisodePrefetch, warmEpisodeStreams],
  );

  const handleTilePointerEnter = useCallback(
    (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => {
      const pending = pendingDragRef.current;
      if (pending && pending.pointerId === (e.pointerId ?? 0)) {
        if ((e.buttons & 1) === 0) {
          finishPendingDrag(e.pointerId ?? 0, false);
          return;
        }
        if (tile.s.unreleased) return;
        advanceDrag(tile.video.id);
        return;
      }
      if (!tile.s.unreleased && !isSelecting(selectionRef.current)) {
        scheduleEpisodePrefetch(tile.video.id);
      }
    },
    [advanceDrag, finishPendingDrag, scheduleEpisodePrefetch],
  );

  const handleTileFocus = useCallback((tile: TilePayload) => {
    if (!tile.s.unreleased && !isSelecting(selectionRef.current)) {
      scheduleEpisodePrefetch(tile.video.id);
    }
  }, [scheduleEpisodePrefetch]);

  const handleTileClick = useCallback((e: ReactMouseEvent<HTMLButtonElement>, tile: TilePayload) => {
    if (tile.s.unreleased) return;
    if (suppressClickRef.current) {
      suppressClickRef.current = false;
      if (suppressTimerRef.current) {
        clearTimeout(suppressTimerRef.current);
        suppressTimerRef.current = null;
      }
      e.preventDefault();
      return;
    }
    if (e.shiftKey) {
      e.preventDefault();
      setSelection((prev) => selectRange(prev, tile.video.id, selectableVisibleRef.current, { additive: e.ctrlKey || e.metaKey }));
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      setSelection((prev) => toggleEpisode(prev, tile.video.id, selectableVisibleRef.current));
      return;
    }
    if (isSelecting(selectionRef.current)) {
      e.preventDefault();
      setSelection((prev) => toggleEpisode(prev, tile.video.id, selectableVisibleRef.current));
      return;
    }
    onPlayRef.current(tile.video);
  }, []);

  const handleMarkUpToHere = useCallback(
    async (tile: TilePayload) => {
      if (!meta) return;
      const plan = episodesUpTo(episodesRef.current, tile.video.id, progressRef.current, {
        isPlayable: isPlayableRef.current,
        numbers: numbersRef.current,
        hideFiller: hideFillerRef.current,
        flagFor: flagForRef.current,
      });
      if (plan.episodes.length === 0) return;
      const entries = plan.episodes.map((v) => episodeEntry(meta, v, progressRef.current.get(v.id)));
      const restoreRows = buildRestoreRows(meta, plan.snapshots);
      await markWatched(entries, true);
      rememberEpisodeBatchUndo({
        metaId: meta.id,
        metaName: meta.name,
        count: entries.length,
        targetEpisodeNumber: tile.number,
        restoreRows,
      });
    },
    [meta],
  );

  // Single delegated context-menu handler instead of allocating 100-1,100 closures + episodeEntry objects per render.
  const handleContextMenu = useCallback(
    (e: ReactMouseEvent<HTMLElement>) => {
      if (!meta) return;
      const cell = (e.target as Element | null)?.closest<HTMLElement>("[data-ep-idx]");
      if (!cell) return;
      const tile = visibleRef.current[Number(cell.dataset.epIdx)];
      if (!tile || tile.s.unreleased) return;
      const evt =
        !e.clientX && !e.clientY
          ? ({
              ...e,
              currentTarget: cell,
              preventDefault: () => e.preventDefault(),
              stopPropagation: () => e.stopPropagation(),
            } as ReactMouseEvent<HTMLElement>)
          : e;
      const plan = episodesUpTo(episodesRef.current, tile.video.id, progressRef.current, {
        isPlayable: isPlayableRef.current,
        numbers: numbersRef.current,
        hideFiller: hideFillerRef.current,
        flagFor: flagForRef.current,
      });
      const markUpToOpts =
        plan.hasEarlierUnwatched && plan.episodes.length > 0
          ? {
              markUpToLabel: formatMarkUpToLabel(plan.firstSliceNumber, tile.number),
              onMarkUpToHere: () => {
                void handleMarkUpToHere(tile);
              },
            }
          : undefined;
      cardMenu(meta, episodeEntry(meta, tile.video, tile.progress), { episode: true, ...markUpToOpts }).onContextMenu(evt);
    },
    [meta, handleMarkUpToHere],
  );

  const handleToggleSelectMode = useCallback((pressed: boolean) => {
    setSelection((prev) => (pressed ? { ...prev, active: true } : EMPTY_SELECTION));
  }, []);

  const handleBatchDownload = useCallback(() => {
    if (!meta || downloadableSelected.length === 0) return;
    const key = batchKey(meta.id, `pick-${Date.now()}`);
    setActiveBatchKey(key);
    void downloadBatch(key, meta, downloadableSelected.map((t) => t.video));
  }, [meta, downloadableSelected]);

  const handleBatchWatched = useCallback(async () => {
    if (!meta || selectedTiles.length === 0 || busyWatched) return;
    const markAsWatched = summary.unwatchedCount > 0;
    setBusyWatched(true);
    try {
      const entries = selectedTiles.map((t) => episodeEntry(meta, t.video, t.progress));
      await markWatched(entries, markAsWatched);
      showFeedback(
        markAsWatched
          ? tr("detail.episode.markedCountWatched", { count: entries.length })
          : tr("detail.episode.markedCountUnwatched", { count: entries.length }),
      );
    } finally {
      setBusyWatched(false);
    }
  }, [meta, selectedTiles, busyWatched, summary.unwatchedCount, showFeedback, tr]);

  const handleBatchRemoveDownloads = useCallback(async () => {
    if (downloadedSelectedIds.length === 0 || busyRemove) return;
    setBusyRemove(true);
    try {
      const count = downloadedSelectedIds.length;
      await removeDownloads(downloadedSelectedIds);
      showFeedback(tr("detail.episode.removedDownloadsFeedback", { count }));
    } finally {
      setBusyRemove(false);
    }
  }, [downloadedSelectedIds, busyRemove, showFeedback, tr]);

  const triggerJumpMiss = useCallback((hint: string) => {
    if (jumpMissTimerRef.current) clearTimeout(jumpMissTimerRef.current);
    if (jumpHintTimerRef.current) clearTimeout(jumpHintTimerRef.current);
    setJumpMiss(true);
    setJumpHint(hint);
    jumpMissTimerRef.current = setTimeout(() => {
      jumpMissTimerRef.current = null;
      setJumpMiss(false);
    }, JUMP_MISS_MS);
    jumpHintTimerRef.current = setTimeout(() => {
      jumpHintTimerRef.current = null;
      setJumpHint(null);
    }, JUMP_HINT_MS);
  }, []);

  const scheduleJumpHighlightClear = useCallback((id: string) => {
    if (jumpHighlightTimerRef.current) clearTimeout(jumpHighlightTimerRef.current);
    setJumpedId(id);
    jumpHighlightTimerRef.current = setTimeout(() => {
      jumpHighlightTimerRef.current = null;
      setJumpedId((cur) => (cur === id ? null : cur));
    }, JUMP_HIGHLIGHT_MS);
  }, []);

  const handleJumpFocused = useCallback(
    (id: string) => {
      scheduleJumpHighlightClear(id);
      setJumpTarget(null);
    },
    [scheduleJumpHighlightClear],
  );

  const handleJumpSubmit = useCallback(
    (e: ReactFormEvent<HTMLFormElement>) => {
      e.preventDefault();
      const raw = jumpValue.trim();
      if (!raw) return;
      const targetNum = Number.parseInt(raw, 10);
      if (!Number.isFinite(targetNum) || targetNum <= 0) {
        triggerJumpMiss(tr("detail.episode.jumpInvalid"));
        return;
      }
      const list = visibleRef.current;
      let idx = list.findIndex((t) => t.number === targetNum);
      if (idx < 0) idx = list.findIndex((t) => t.video.episode === targetNum);
      if (idx < 0) {
        const hiddenByFilter = tiles.some((t) => t.number === targetNum || t.video.episode === targetNum);
        triggerJumpMiss(
          hiddenByFilter
            ? tr("detail.episode.jumpHiddenByFilter", { episode: targetNum })
            : tr("detail.episode.jumpNotInRange", { episode: targetNum }),
        );
        return;
      }
      const found = list[idx];
      setJumpMiss(false);
      setJumpHint(null);
      scheduleJumpHighlightClear(found.video.id);

      if (list.length <= WINDOW_THRESHOLD) {
        setJumpTarget(null);
        const btn = findTileButton(gridRootRef.current, found.video.id);
        if (btn) {
          btn.scrollIntoView?.({ block: "center", behavior: "smooth" });
          btn.focus({ preventScroll: true });
        }
      } else {
        const seq = ++jumpSeqRef.current;
        setJumpTarget({ id: found.video.id, index: idx, seq });
      }
    },
    [jumpValue, tiles, triggerJumpMiss, scheduleJumpHighlightClear, tr],
  );

  const handleJumpKeyDown = useCallback((e: ReactKeyboardEvent<HTMLInputElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    e.nativeEvent.stopPropagation();
    e.nativeEvent.stopImmediatePropagation?.();
    setJumpValue("");
    setJumpMiss(false);
    setJumpHint(null);
    e.currentTarget.blur();
  }, []);

  const total = totalCount ?? episodes.length;
  const pct = total > 0 ? Math.min(100, Math.round((watchedTotal / total) * 100)) : 0;
  const showJumpInput = visible.length > 50 || total > 100;
  const minutesPerEpisode = useMemo(
    () => parseRuntimeMinutes(runtime) || parseRuntimeMinutes(meta?.runtime),
    [runtime, meta?.runtime],
  );
  const binge = useMemo(
    () => computeBingeEstimate(episodes, progress, { minutesPerEpisode, hideFiller, flagFor, isPlayable }),
    [episodes, progress, minutesPerEpisode, hideFiller, flagFor, isPlayable],
  );
  const upNextInSlice = !!upNextId && tiles.some((t) => t.isUpNext);
  const upNextProg = upNextId ? progress.get(upNextId) : undefined;
  const upNextFrac = upNextProg && upNextProg.duration > 0 ? upNextProg.position / upNextProg.duration : 0;
  const activeLabel = upNextFrac > 0 && upNextFrac < watchedFraction() ? tr("detail.episode.watching") : tr("player.upNext");
  const legend = [
    upNextInSlice && { kind: "next", text: activeLabel },
    watchedInSlice > 0 && { kind: "watched", text: tr("detail.episode.watched") },
    downloadedInSlice > 0 && { kind: "downloaded", text: tr("detail.downloaded") },
    fillerCount > 0 && { kind: "filler", text: tr("detail.episode.fillerCount", { count: fillerCount }) },
    recapCount > 0 && { kind: "recap", text: tr("detail.episode.recapCount", { count: recapCount }) },
    upcomingCount > 0 && { kind: "upcoming", text: tr("anime.upcoming") },
  ].filter((x): x is { kind: string; text: string } => !!x);

  const showDock = selecting || batchRunning;
  const markAsWatched = summary.unwatchedCount > 0;
  const downloadDisabled = summary.count === 0 || !meta || downloadableSelected.length === 0;
  const downloadTip = !meta
    ? tr("detail.episode.downloadsUnavailable")
    : summary.count === 0
      ? tr("detail.episode.selectToDownload")
      : downloadableSelected.length === 0
        ? tr("detail.episode.downloadedAllAlready")
        : tr("detail.episode.downloadCountTip", { count: downloadableSelected.length });
  const watchedDisabled = summary.count === 0 || !meta || busyWatched;
  const watchedTip = !meta
    ? tr("detail.episode.watchStatusUnavailable")
    : summary.count === 0
      ? tr("detail.episode.selectFirst")
      : markAsWatched
        ? tr("detail.episode.markCountWatchedTip", { count: summary.count })
        : tr("detail.episode.markCountUnwatchedTip", { count: summary.count });

  return (
    <div
      ref={gridRootRef}
      className="dk-epg"
      data-selecting={selecting || undefined}
      data-shift={shiftHeld || undefined}
      data-dragging={dragPainting || undefined}
    >
      <div className="dk-epg-head">
        <div className="dk-epg-summary">
          {watchedTotal > 0 ? (
            <>
              <span className="dk-epg-stat tabular">{tr("detail.episode.watchedProgress", { watched: watchedTotal, total })}</span>
              <span className="dk-epg-bar" aria-hidden><i style={{ transform: `scaleX(${pct / 100})` }} /></span>
            </>
          ) : <span className="dk-epg-stat tabular">{tr("detail.episode.countLower", { count: total })}</span>}
          {binge.remainingEpisodes > 0 && minutesPerEpisode > 0 && (
            <span className="dk-epg-binge tabular" data-testid="binge-estimate">
              <span className="dk-epg-binge-sep" aria-hidden>·</span>
              <span>{tr("detail.episode.bingeTimeLeft", { time: formatBingeMinutes(binge.remainingMinutes) })}</span>
              {hideFiller && binge.fillerSkippedCount > 0 && binge.fillerMinutesSaved > 0 && (
                <span className="dk-epg-binge-saved" data-testid="binge-filler-saved">
                  <span className="dk-epg-binge-sep" aria-hidden>·</span>
                  <span>{tr("detail.episode.bingeFillerSaved", { time: formatBingeMinutes(binge.fillerMinutesSaved) })}</span>
                </span>
              )}
            </span>
          )}
          {onJumpUpNext && upNextNumber != null && !upNextInSlice && (
            <button type="button" className="dk-epg-jump" onClick={onJumpUpNext}><IconPlay size={10} /><span>{tr("detail.episode.jumpToUpNext", { label: activeLabel, episode: upNextNumber })}</span></button>
          )}
        </div>
        <div className="dk-epg-tools">
          {showJumpInput && (
            <form
              className="dk-epg-goto"
              data-miss={jumpMiss || undefined}
              onSubmit={handleJumpSubmit}
            >
              <span className="dk-epg-goto-hash" aria-hidden>#</span>
              <input
                ref={jumpInputRef}
                type="text"
                inputMode="numeric"
                pattern="[0-9]*"
                className="dk-epg-goto-input tabular"
                placeholder={tr("detail.episode.jumpPlaceholder")}
                aria-label={tr("detail.episode.jumpAria")}
                value={jumpValue}
                onChange={(e) => {
                  const clean = e.target.value.replace(/[^\d]/g, "").slice(0, 5);
                  setJumpValue(clean);
                  if (jumpMiss) setJumpMiss(false);
                  if (jumpHint) setJumpHint(null);
                }}
                onKeyDown={handleJumpKeyDown}
              />
            </form>
          )}
          {jumpHint && (
            <span className="dk-epg-goto-hint" role="status" aria-live="polite">
              {jumpHint}
            </span>
          )}
          {playableCount > 0 && (
            <Tip content={tr("detail.episode.selectTip")} side="top">
              <Toggle
                className="dk-epg-toggle"
                pressed={selecting}
                onPressedChange={handleToggleSelectMode}
                aria-label={selecting ? tr("detail.episode.exitSelectionAria") : tr("detail.episode.selectEpisodes")}
              >
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
                  <rect x="2.5" y="2.5" width="11" height="11" rx="3" />
                  <path d="M5.4 8.1l1.8 1.8 3.4-3.6" />
                </svg>
                <span>{tr("detail.episode.select")}</span>
              </Toggle>
            </Tip>
          )}
          {fillerCount > 0 && (
            <Toggle className="dk-epg-toggle" pressed={hideFiller} onPressedChange={setHideFiller} aria-label={hideFiller ? tr("detail.episode.showFillerAria") : tr("detail.episode.hideFillerAria")}>
              <span className="dk-epg-dot" data-kind="filler" aria-hidden /><span>{hideFiller ? tr("detail.episode.fillerHidden") : tr("detail.episode.hideFiller")}</span>
            </Toggle>
          )}
          {watchedInSlice > 0 && (
            <Tip content={hideWatched ? tr("detail.episode.showWatchedAria") : tr("detail.episode.hideWatchedAria")} side="top">
              <Toggle className="dk-epg-toggle" pressed={hideWatched} onPressedChange={setHideWatched} aria-label={hideWatched ? tr("detail.episode.showWatchedAria") : tr("detail.episode.hideWatchedAria")}>
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
                  <path d="M2 8s2.4-4 6-4 6 4 6 4-2.4 4-6 4-6-4-6-4z" />{hideWatched ? <path d="M2.5 2.5l11 11" /> : <circle cx="8" cy="8" r="1.8" />}
                </svg>
                <span>{hideWatched ? tr("detail.episode.unwatched") : tr("detail.episode.hideWatched")}</span>
              </Toggle>
            </Tip>
          )}
          <Tip content={reversed ? tr("detail.episode.oldestFirst") : tr("detail.episode.newestFirst")} side="top">
            <Toggle className="dk-epg-toggle dk-epg-toggle-ico" pressed={reversed} onPressedChange={setReversed} aria-label={reversed ? tr("detail.episode.sortAsc") : tr("detail.episode.sortDesc")}>
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden><path d="M5 3v10M2.8 5.2L5 3l2.2 2.2M11 13V3M8.8 10.8L11 13l2.2-2.2" /></svg>
            </Toggle>
          </Tip>
        </div>
      </div>

      {visible.length === 0 ? (
        <p className="dk-t-empty">{tr("detail.episode.noFilterMatch")}</p>
      ) : (
        <Tooltip delay={200} closeDelay={60} type="description" disabled={dragPainting || shiftHeld}>
          {visible.length > WINDOW_THRESHOLD ? (
            <VirtualizedTileGrid
              visible={visible}
              selected={selection.selected}
              selecting={selecting}
              jumpedId={jumpedId}
              jumpTarget={jumpTarget}
              onJumpFocused={handleJumpFocused}
              onTileClick={handleTileClick}
              onTilePointerDown={handleTilePointerDown}
              onTilePointerEnter={handleTilePointerEnter}
              onTilePointerLeave={cancelEpisodePrefetch}
              onTileFocus={handleTileFocus}
              onContextMenu={handleContextMenu}
            />
          ) : (
            <ol className="dk-epg-grid" aria-label={tr("detail.episodes")} onContextMenu={handleContextMenu}>
              {visible.map((tile, idx) => (
                <EpisodeTile
                  key={tile.video.id}
                  index={idx}
                  tile={tile}
                  selected={selection.selected.has(tile.video.id)}
                  selecting={selecting}
                  jumped={jumpedId === tile.video.id}
                  onTileClick={handleTileClick}
                  onTilePointerDown={handleTilePointerDown}
                  onTilePointerEnter={handleTilePointerEnter}
                  onTilePointerLeave={cancelEpisodePrefetch}
                  onTileFocus={handleTileFocus}
                />
              ))}
            </ol>
          )}
          <TooltipContent<TilePayload> className="dk-epg-tip scheme-dark" side="top" sideOffset={8} collisionPadding={14}>
            {({ payload }) => (payload ? <EpisodeTilePreview payload={payload} /> : null)}
          </TooltipContent>
        </Tooltip>
      )}

      {legend.length > 0 && (
        <div className="dk-epg-legend" aria-hidden>
          {legend.map((k) => (
            <span key={k.kind} className="dk-epg-key"><i className="dk-epg-swatch" data-kind={k.kind} />{k.text}</span>
          ))}
        </div>
      )}

      {showDock && (
        <div className="dk-epg-dock-wrap">
          <div className="dk-epg-dock" role="toolbar" aria-label={tr("detail.episode.batchActions")}>
            <div className="dk-epg-dock-meta">
              <span className="dk-epg-dock-count tabular" aria-live="polite">
                {feedback ?? (summary.count > 0 ? tr("browse.continue.selectedCount", { count: summary.count }) : tr("detail.episode.selectEpisodes"))}
              </span>
              {selecting && (
                <>
                  <span className="dk-epg-dock-sep" aria-hidden />
                  <div className="dk-epg-dock-picks">
                    <button
                      type="button"
                      className="dk-epg-pick"
                      disabled={summary.unwatchedVisibleCount === 0}
                      onClick={() => setSelection((prev) => selectUnwatched(prev, selectableVisible))}
                    >
                      {tr("detail.episode.unwatched")}
                    </button>
                    {!summary.allVisibleSelected && (
                      <button
                        type="button"
                        className="dk-epg-pick"
                        disabled={summary.selectableVisibleCount === 0}
                        onClick={() => setSelection((prev) => selectAllSelectable(prev, selectableVisible))}
                      >
                        {tr("browse.all")}
                      </button>
                    )}
                    {summary.count > 0 && (
                      <button
                        type="button"
                        className="dk-epg-pick"
                        onClick={() => setSelection(clearSelection({ keepActive: true }))}
                      >
                        {tr("common.none")}
                      </button>
                    )}
                  </div>
                </>
              )}
            </div>

            <div className="dk-epg-dock-actions">
              {runningBatch && activeBatchKey ? (
                <BatchDockProgress batchKeyId={activeBatchKey} state={runningBatch.state} done={runningBatch.done} failed={runningBatch.failed} total={runningBatch.total} fraction={batchFraction(runningBatch)} />
              ) : (
                <Tip content={downloadTip} side="top">
                  <span className="dk-epg-tip-wrap">
                    <button
                      type="button"
                      className="dk-epg-act dk-epg-act-primary"
                      disabled={downloadDisabled}
                      onClick={handleBatchDownload}
                    >
                      <IconDownload size={14} stroke={2} />
                      <span>
                        {downloadableSelected.length > 0 && downloadableSelected.length < summary.count
                          ? tr("detail.episode.downloadCountBtn", { count: downloadableSelected.length })
                          : tr("detail.download")}
                      </span>
                    </button>
                  </span>
                </Tip>
              )}

              {selecting && (
                <Tip content={watchedTip} side="top">
                  <span className="dk-epg-tip-wrap">
                    <button
                      type="button"
                      className="dk-epg-act"
                      disabled={watchedDisabled}
                      onClick={() => void handleBatchWatched()}
                    >
                      <IconCheck size={14} stroke={2.4} />
                      <span>{markAsWatched ? tr("detail.episode.markBatchWatched") : tr("detail.episode.markBatchUnwatched")}</span>
                    </button>
                  </span>
                </Tip>
              )}

              {selecting && downloadedSelectedIds.length > 0 && (
                <Tip content={tr("detail.episode.removeDownloadsTip", { count: downloadedSelectedIds.length })} side="top">
                  <button
                    type="button"
                    className="dk-epg-act dk-epg-act-danger"
                    disabled={busyRemove}
                    onClick={() => void handleBatchRemoveDownloads()}
                  >
                    <Trash size={14} />
                    <span>{tr("detail.episode.removeDownloads")}</span>
                  </button>
                </Tip>
              )}

              {selecting && (
                <Tip content={tr("detail.episode.exitSelection")} shortcut="Esc" side="top">
                  <button
                    type="button"
                    className="dk-epg-act dk-epg-act-ghost"
                    aria-label={tr("detail.episode.doneSelecting")}
                    onClick={() => setSelection(EMPTY_SELECTION)}
                  >
                    <span>{tr("common.done")}</span>
                  </button>
                </Tip>
              )}
            </div>
          </div>
        </div>
      )}

      <EpisodeBatchUndoToast />
    </div>
  );
}

function BatchDockProgress({
  batchKeyId,
  state,
  done,
  failed,
  total,
  fraction,
}: {
  batchKeyId: string;
  state: "running" | "paused";
  done: number;
  failed: number;
  total: number;
  fraction: number;
}) {
  const t = useT();
  const paused = state === "paused";
  const pct = Math.round(fraction * 100);
  const status = paused
    ? t("detail.episode.batchPaused", { done, total })
    : t("detail.episode.batchDownloading", { current: Math.min(done + failed + 1, total), total, percent: pct });

  return (
    <div className="dk-epg-batch" data-state={state} role="group" aria-label={t("detail.episode.batchDownloadLabel")}>
      <div className="dk-epg-batch-info">
        <span className="dk-epg-batch-status tabular" aria-live="polite">{status}</span>
        <span className="dk-epg-batch-track" aria-hidden>
          <i style={{ transform: `scaleX(${Math.max(0, Math.min(1, fraction))})` }} />
        </span>
      </div>
      <Tip content={paused ? t("detail.episode.batchResume") : t("detail.episode.batchPause")} side="top">
        <button
          type="button"
          className="dk-epg-act dk-epg-act-ico"
          aria-label={paused ? t("detail.episode.batchResume") : t("detail.episode.batchPause")}
          onClick={() => (paused ? resumeBatch(batchKeyId) : pauseBatch(batchKeyId))}
        >
          {paused ? <IconPlay size={12} /> : <Pause size={13} />}
        </button>
      </Tip>
      <Tip content={t("detail.episode.batchCancel")} side="top">
        <button
          type="button"
          className="dk-epg-act dk-epg-act-ico"
          aria-label={t("detail.episode.batchCancel")}
          onClick={() => cancelBatch(batchKeyId)}
        >
          <IconClose size={14} stroke={2.2} />
        </button>
      </Tip>
    </div>
  );
}

/** Row-windowed tile grid activated when filtering/searching returns >100 episodes (e.g. 1,100-ep anime). */
const VirtualizedTileGrid = memo(function VirtualizedTileGrid({
  visible,
  selected,
  selecting,
  jumpedId,
  jumpTarget,
  onJumpFocused,
  onTileClick,
  onTilePointerDown,
  onTilePointerEnter,
  onTilePointerLeave,
  onTileFocus,
  onContextMenu,
}: {
  visible: readonly TilePayload[];
  selected: ReadonlySet<string>;
  selecting: boolean;
  jumpedId: string | null;
  jumpTarget: { id: string; index: number; seq: number } | null;
  onJumpFocused: (id: string) => void;
  onTileClick: (e: ReactMouseEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerDown: (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerEnter: (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerLeave: () => void;
  onTileFocus: (tile: TilePayload) => void;
  onContextMenu: (e: ReactMouseEvent<HTMLElement>) => void;
}) {
  const t = useT();
  const rowsRef = useRef<HTMLDivElement>(null);
  const lastFocusedSeqRef = useRef(0);
  const [cols, setCols] = useState(10);
  const [hasScroller, setHasScroller] = useState(false);

  useEffect(() => {
    const el = rowsRef.current;
    if (!el) return;
    setHasScroller(!!el.closest(SCROLLER_SELECTOR));
    const host = el.closest<HTMLElement>(".dk-dlg") ?? el;
    const sync = (w: number) => {
      const next = colsForDialogWidth(w);
      setCols((prev) => (prev === next ? prev : next));
    };
    sync(host.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([entry]) => sync(entry.contentRect.width));
    ro.observe(host);
    return () => ro.disconnect();
  }, []);

  const rowCount = Math.ceil(visible.length / cols);
  const win = useVerticalWindow(rowsRef, rowCount, { estimateRowHeight: 48, overscan: 6, threshold: 10 });
  const targetRow = jumpTarget && jumpTarget.index >= 0 && jumpTarget.index < visible.length ? Math.floor(jumpTarget.index / cols) : -1;

  // Scroll the virtualized container to the jumped row when inside a scrollable dialog.
  useEffect(() => {
    if (!jumpTarget || targetRow < 0) return;
    const rowsEl = rowsRef.current;
    if (!rowsEl) return;
    const scroller = rowsEl.closest<HTMLElement>(SCROLLER_SELECTOR);
    if (!scroller) return;
    const sampleRow = rowsEl.querySelector<HTMLElement>(".dk-epg-row");
    const rowH = sampleRow && sampleRow.offsetHeight > 30 ? sampleRow.offsetHeight : 48;
    const listTop = rowsEl.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop;
    const nextTop = Math.max(0, listTop + targetRow * rowH - (scroller.clientHeight || 600) / 2 + rowH / 2);
    scroller.scrollTo?.({ top: nextTop, behavior: "smooth" });
  }, [jumpTarget, targetRow]);

  const rowIndices = useMemo(() => {
    const out: number[] = [];
    for (let r = win.start; r < win.end; r++) out.push(r);
    if (!hasScroller && targetRow >= 0 && targetRow < rowCount && (targetRow < win.start || targetRow >= win.end)) {
      out.push(targetRow);
      out.sort((a, b) => a - b);
    }
    return out;
  }, [win.start, win.end, hasScroller, targetRow, rowCount]);

  // Focus the jumped tile as soon as its row is mounted in the DOM.
  useEffect(() => {
    if (!jumpTarget || lastFocusedSeqRef.current === jumpTarget.seq) return;
    const btn = findTileButton(rowsRef.current, jumpTarget.id);
    if (!btn) return;
    lastFocusedSeqRef.current = jumpTarget.seq;
    if (!hasScroller) btn.scrollIntoView?.({ block: "center", behavior: "smooth" });
    btn.focus({ preventScroll: true });
    onJumpFocused(jumpTarget.id);
  }, [jumpTarget, rowIndices, hasScroller, onJumpFocused]);

  return (
    <div ref={rowsRef} className="dk-epg-rows" role="list" aria-label={t("detail.episodes")} onContextMenu={onContextMenu}>
      {win.topPx > 0 && <div data-spacer aria-hidden style={{ height: win.topPx }} />}
      {rowIndices.map((rowIdx) => {
        const start = rowIdx * cols;
        const end = Math.min(visible.length, start + cols);
        return (
          <ol key={rowIdx} className="dk-epg-grid dk-epg-row" role="presentation">
            {visible.slice(start, end).map((tile, offset) => (
              <EpisodeTile
                key={tile.video.id}
                index={start + offset}
                tile={tile}
                selected={selected.has(tile.video.id)}
                selecting={selecting}
                jumped={jumpedId === tile.video.id}
                onTileClick={onTileClick}
                onTilePointerDown={onTilePointerDown}
                onTilePointerEnter={onTilePointerEnter}
                onTilePointerLeave={onTilePointerLeave}
                onTileFocus={onTileFocus}
              />
            ))}
          </ol>
        );
      })}
      {win.bottomPx > 0 && <div data-spacer aria-hidden style={{ height: win.bottomPx }} />}
    </div>
  );
});

const EpisodeTile = memo(function EpisodeTile({
  index,
  tile,
  selected,
  selecting,
  jumped,
  onTileClick,
  onTilePointerDown,
  onTilePointerEnter,
  onTilePointerLeave,
  onTileFocus,
}: {
  index: number;
  tile: TilePayload;
  selected: boolean;
  selecting: boolean;
  jumped: boolean;
  onTileClick: (e: ReactMouseEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerDown: (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerEnter: (e: ReactPointerEvent<HTMLButtonElement>, tile: TilePayload) => void;
  onTilePointerLeave: () => void;
  onTileFocus: (tile: TilePayload) => void;
}) {
  const t = useT();
  const { video: v, number, flag, s, isUpNext, downloaded, downloading } = tile;
  const label = [
    selecting
      ? selected
        ? t("detail.episode.deselectEpisode", { episode: number })
        : t("detail.episode.selectEpisode", { episode: number })
      : t("detail.episode.playEpisode", { episode: number }),
    v.title?.trim(),
    flag?.filler && t("anime.filler"),
    flag?.recap && t("anime.recap"),
    s.watched && t("detail.episode.watched"),
    downloaded && t("detail.downloaded"),
    s.unreleased && t("anime.upcoming"),
  ].filter(Boolean).join(" · ");

  return (
    <li className="dk-epg-cell" data-ep-idx={index}>
      <TooltipTrigger
        payload={tile}
        className="dk-epg-tile tabular"
        aria-label={label}
        aria-pressed={selecting && !s.unreleased ? selected : undefined}
        disabled={s.unreleased}
        data-ep-id={v.id}
        data-selected={selected || undefined}
        data-jumped={jumped ? "true" : undefined}
        data-up-next={isUpNext || undefined}
        data-watched={s.watched || undefined}
        data-downloaded={downloaded || undefined}
        data-downloading={downloading || undefined}
        data-progress={s.inProgress || undefined}
        data-filler={flag?.filler || undefined}
        data-recap={flag?.recap && !flag?.filler ? true : undefined}
        data-unreleased={s.unreleased || undefined}
        onPointerDown={(e) => onTilePointerDown(e, tile)}
        onPointerEnter={(e) => onTilePointerEnter(e, tile)}
        onPointerLeave={onTilePointerLeave}
        onFocus={() => onTileFocus(tile)}
        onBlur={onTilePointerLeave}
        onClick={(e) => onTileClick(e, tile)}
      >
        {isUpNext ? <span className="dk-epg-next-num"><IconPlay size={10} /><span>{number}</span></span> : <span className="dk-epg-num">{number}</span>}
        {!flag?.filler && flag?.recap && <span className="dk-epg-tag" data-kind="recap" aria-hidden>R</span>}
        {s.watched && !isUpNext && <span className="dk-epg-check" aria-hidden><IconCheck size={9} stroke={3.2} /></span>}
        {(downloaded || downloading) && <span className="dk-epg-dl-dot" data-state={downloading ? "downloading" : "done"} aria-hidden />}
        {s.inProgress && <span className="dk-epg-tile-prog" aria-hidden><i style={{ width: `${Math.min(100, Math.round(s.fraction * 100))}%` }} /></span>}
      </TooltipTrigger>
    </li>
  );
});

function EpisodeTilePreview({ payload }: { payload: TilePayload }) {
  const t = useT();
  const { video: v, number, flag, s, downloaded, fallbackStill } = payload;
  const still = v.thumbnail ? sizedArt(v.thumbnail, "w300") : fallbackStill;
  return (
    <div className="dk-epg-preview">
      {still && (
        <div className="dk-epg-preview-still">
          <Img src={still} fallbacks={fallbackStill && still !== fallbackStill ? [fallbackStill] : undefined} alt="" loading="eager" decoding="async" />
          {s.inProgress && <span className="dk-epg-preview-prog" aria-hidden><i style={{ width: `${Math.min(100, Math.round(s.fraction * 100))}%` }} /></span>}
        </div>
      )}
      <div className="dk-epg-preview-body">
        <div className="dk-epg-preview-meta tabular">
          <span>{t("detail.episode.kickerUpper", { episode: number })}</span>
          {flag?.filler && <span className="dk-ep-badge" data-kind="filler">{t("anime.filler")}</span>}
          {flag?.recap && <span className="dk-ep-badge" data-kind="recap">{t("anime.recap")}</span>}
          {s.watched && <span className="dk-ep-badge" data-kind="watched">{t("detail.episode.watched")}</span>}
          {downloaded && <span className="dk-ep-badge" data-kind="downloaded">{t("detail.downloaded")}</span>}
          {s.unreleased && <span className="dk-ep-badge">{t("anime.upcoming")}</span>}
        </div>
        <strong className="dk-epg-preview-title">{v.title?.trim() || t("media.episodeNumber", { episode: number })}</strong>
        {(s.fullDate || s.timeLabel) && (
          <span className="dk-epg-preview-sub tabular">
            {[s.unreleased && s.fullDate ? (isReleased(v) ? s.fullDate : t("detail.comingDate", { date: s.fullDate })) : s.fullDate, !s.unreleased ? s.timeLabel : undefined].filter(Boolean).join(" · ")}
          </span>
        )}
      </div>
    </div>
  );
}
