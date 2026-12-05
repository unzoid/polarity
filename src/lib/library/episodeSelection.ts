/**
 * Pure episode-grid selection state and range/toggle/paint-drag helpers.
 * Operates on an ordered list of visible episodes so Shift-ranges and drag-paints
 * always follow the user's active filter and sort order while skipping unreleased tiles.
 */

export interface SelectableEpisode {
  readonly id: string;
  readonly selectable: boolean;
  readonly watched?: boolean;
  readonly downloaded?: boolean;
}

export interface EpisodeSelectionState {
  readonly selected: ReadonlySet<string>;
  readonly anchorId: string | null;
  readonly active: boolean;
}

export interface PaintDragSession {
  readonly anchorId: string;
  readonly mode: "add" | "remove";
  readonly base: ReadonlySet<string>;
}

export interface SelectionSummary {
  readonly count: number;
  readonly unwatchedCount: number;
  readonly watchedCount: number;
  readonly downloadedCount: number;
  readonly downloadableCount: number;
  readonly allVisibleSelected: boolean;
  readonly selectableVisibleCount: number;
  readonly unwatchedVisibleCount: number;
}

export const EMPTY_SELECTION: EpisodeSelectionState = Object.freeze({
  selected: new Set<string>(),
  anchorId: null,
  active: false,
});

export function createSelectionState(
  initial?: Partial<{ selected: Iterable<string>; anchorId: string | null; active: boolean }>,
): EpisodeSelectionState {
  return {
    selected: new Set(initial?.selected ?? []),
    anchorId: initial?.anchorId ?? null,
    active: initial?.active ?? false,
  };
}

/** True whenever explicit selection mode is on or at least one episode is selected. */
export function isSelecting(state: EpisodeSelectionState): boolean {
  return state.active || state.selected.size > 0;
}

function indexById(items: readonly SelectableEpisode[], id: string | null): number {
  if (!id) return -1;
  for (let i = 0; i < items.length; i++) {
    if (items[i].id === id) return i;
  }
  return -1;
}

/** Toggles a single selectable episode in/out of selection and moves the anchor to it. */
export function toggleEpisode(
  state: EpisodeSelectionState,
  id: string,
  items: readonly SelectableEpisode[],
): EpisodeSelectionState {
  const idx = indexById(items, id);
  if (idx < 0 || !items[idx].selectable) return state;
  const next = new Set(state.selected);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  return {
    selected: next,
    anchorId: id,
    active: state.active,
  };
}

/**
 * Selects the contiguous range between `state.anchorId` and `targetId` in `items` order,
 * skipping unreleased/unselectable tiles. Preserves existing selection when `additive` is true.
 * If no valid anchor exists in `items`, selects `targetId` and establishes it as the anchor.
 */
export function selectRange(
  state: EpisodeSelectionState,
  targetId: string,
  items: readonly SelectableEpisode[],
  opts?: { additive?: boolean },
): EpisodeSelectionState {
  const targetIdx = indexById(items, targetId);
  if (targetIdx < 0 || !items[targetIdx].selectable) return state;

  const anchorIdx = indexById(items, state.anchorId);
  const next = opts?.additive ? new Set(state.selected) : new Set<string>();

  if (anchorIdx < 0) {
    next.add(targetId);
    return {
      selected: next,
      anchorId: targetId,
      active: state.active,
    };
  }

  const lo = Math.min(anchorIdx, targetIdx);
  const hi = Math.max(anchorIdx, targetIdx);
  for (let i = lo; i <= hi; i++) {
    if (items[i].selectable) next.add(items[i].id);
  }

  return {
    selected: next,
    anchorId: state.anchorId,
    active: state.active,
  };
}

/**
 * Starts a pointer drag-paint session from `startId`.
 * When `toggleMode` is true and `startId` is already selected, drags paint removal;
 * otherwise drags paint selection onto `base` (either existing selection when `additive`
 * is true, or an empty set for a fresh Shift-drag).
 */
export function beginPaintDrag(
  state: EpisodeSelectionState,
  startId: string,
  items: readonly SelectableEpisode[],
  opts?: { additive?: boolean; toggleMode?: boolean },
): { state: EpisodeSelectionState; drag: PaintDragSession } | null {
  const startIdx = indexById(items, startId);
  if (startIdx < 0 || !items[startIdx].selectable) return null;

  const alreadySelected = state.selected.has(startId);
  const mode: "add" | "remove" = opts?.toggleMode && alreadySelected ? "remove" : "add";
  const base = opts?.additive || mode === "remove" ? new Set(state.selected) : new Set<string>();
  const drag: PaintDragSession = { anchorId: startId, mode, base };
  const next = new Set(base);
  if (mode === "add") next.add(startId);
  else next.delete(startId);

  return {
    drag,
    state: {
      selected: next,
      anchorId: startId,
      active: state.active,
    },
  };
}

/** Updates selection as the pointer drags across tiles during an active paint-drag session. */
export function updatePaintDrag(
  state: EpisodeSelectionState,
  drag: PaintDragSession,
  currentId: string,
  items: readonly SelectableEpisode[],
): EpisodeSelectionState {
  const anchorIdx = indexById(items, drag.anchorId);
  const currentIdx = indexById(items, currentId);
  if (anchorIdx < 0 || currentIdx < 0) return state;

  const lo = Math.min(anchorIdx, currentIdx);
  const hi = Math.max(anchorIdx, currentIdx);
  const next = new Set(drag.base);
  for (let i = lo; i <= hi; i++) {
    if (!items[i].selectable) continue;
    if (drag.mode === "add") next.add(items[i].id);
    else next.delete(items[i].id);
  }

  return {
    selected: next,
    anchorId: drag.anchorId,
    active: state.active,
  };
}

/** Selects every selectable episode in `items`. */
export function selectAllSelectable(
  state: EpisodeSelectionState,
  items: readonly SelectableEpisode[],
): EpisodeSelectionState {
  const next = new Set<string>();
  let firstId: string | null = null;
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    if (!it.selectable) continue;
    if (firstId === null) firstId = it.id;
    next.add(it.id);
  }
  return {
    selected: next,
    anchorId: state.anchorId && next.has(state.anchorId) ? state.anchorId : firstId,
    active: true,
  };
}

/** Selects every unwatched, selectable episode in `items`. */
export function selectUnwatched(
  state: EpisodeSelectionState,
  items: readonly SelectableEpisode[],
): EpisodeSelectionState {
  const next = new Set<string>();
  let firstId: string | null = null;
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    if (!it.selectable || it.watched) continue;
    if (firstId === null) firstId = it.id;
    next.add(it.id);
  }
  return {
    selected: next,
    anchorId: state.anchorId && next.has(state.anchorId) ? state.anchorId : firstId,
    active: true,
  };
}

/** Inverts the selection for all selectable episodes in `items`. */
export function invertSelection(
  state: EpisodeSelectionState,
  items: readonly SelectableEpisode[],
): EpisodeSelectionState {
  const next = new Set(state.selected);
  let firstAdded: string | null = null;
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    if (!it.selectable) continue;
    if (next.has(it.id)) {
      next.delete(it.id);
    } else {
      next.add(it.id);
      if (firstAdded === null) firstAdded = it.id;
    }
  }
  return {
    selected: next,
    anchorId: state.anchorId && next.has(state.anchorId) ? state.anchorId : firstAdded,
    active: state.active || next.size > 0,
  };
}

/** Clears all selected episodes, optionally keeping selection mode active. */
export function clearSelection(opts?: { keepActive?: boolean }): EpisodeSelectionState {
  if (!opts?.keepActive) return EMPTY_SELECTION;
  return {
    selected: new Set<string>(),
    anchorId: null,
    active: true,
  };
}

/** Drops any selected IDs or anchor no longer present in `validIds`. */
export function pruneSelection(
  state: EpisodeSelectionState,
  validIds: ReadonlySet<string>,
): EpisodeSelectionState {
  let changed = false;
  for (const id of state.selected) {
    if (!validIds.has(id)) {
      changed = true;
      break;
    }
  }
  const anchorMissing = state.anchorId !== null && !validIds.has(state.anchorId);
  if (!changed && !anchorMissing) return state;

  const next = new Set<string>();
  for (const id of state.selected) {
    if (validIds.has(id)) next.add(id);
  }
  return {
    selected: next,
    anchorId: anchorMissing ? null : state.anchorId,
    active: state.active,
  };
}

/** Computes counts used by the floating batch action bar. */
export function summarizeSelection(
  selected: ReadonlySet<string>,
  allItems: readonly SelectableEpisode[],
  visibleItems: readonly SelectableEpisode[] = allItems,
): SelectionSummary {
  let count = 0;
  let unwatchedCount = 0;
  let watchedCount = 0;
  let downloadedCount = 0;
  let downloadableCount = 0;

  for (let i = 0; i < allItems.length; i++) {
    const it = allItems[i];
    if (!it.selectable || !selected.has(it.id)) continue;
    count++;
    if (it.watched) watchedCount++;
    else unwatchedCount++;
    if (it.downloaded) downloadedCount++;
    else downloadableCount++;
  }

  let selectableVisibleCount = 0;
  let selectedVisibleCount = 0;
  let unwatchedVisibleCount = 0;
  for (let i = 0; i < visibleItems.length; i++) {
    const it = visibleItems[i];
    if (!it.selectable) continue;
    selectableVisibleCount++;
    if (selected.has(it.id)) selectedVisibleCount++;
    if (!it.watched) unwatchedVisibleCount++;
  }

  return {
    count,
    unwatchedCount,
    watchedCount,
    downloadedCount,
    downloadableCount,
    allVisibleSelected: selectableVisibleCount > 0 && selectedVisibleCount === selectableVisibleCount,
    selectableVisibleCount,
    unwatchedVisibleCount,
  };
}
