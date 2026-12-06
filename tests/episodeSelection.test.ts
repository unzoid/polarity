import { describe, expect, test } from "bun:test";
import {
  beginPaintDrag,
  clearSelection,
  createSelectionState,
  EMPTY_SELECTION,
  invertSelection,
  isSelecting,
  pruneSelection,
  selectAllSelectable,
  selectRange,
  selectUnwatched,
  summarizeSelection,
  toggleEpisode,
  updatePaintDrag,
  type SelectableEpisode,
} from "../src/lib/library/episodeSelection";

const makeItems = (count = 8): SelectableEpisode[] =>
  Array.from({ length: count }, (_, i) => ({
    id: `ep-${i + 1}`,
    selectable: i !== 4, // ep-5 is unreleased
    watched: i < 2, // ep-1, ep-2 watched
    downloaded: i === 1 || i === 5, // ep-2, ep-6 downloaded
  }));

const ids = (set: ReadonlySet<string>) => [...set];

describe("episodeSelection", () => {
  test("isSelecting reflects active flag or non-empty selected set", () => {
    expect(isSelecting(EMPTY_SELECTION)).toBe(false);
    expect(isSelecting(createSelectionState({ active: true }))).toBe(true);
    expect(isSelecting(createSelectionState({ selected: ["ep-1"] }))).toBe(true);
  });

  test("toggleEpisode adds/removes selectable tiles, moves anchor, and ignores unreleased", () => {
    const items = makeItems();
    const s1 = toggleEpisode(EMPTY_SELECTION, "ep-2", items);
    expect(ids(s1.selected)).toEqual(["ep-2"]);
    expect(s1.anchorId).toBe("ep-2");

    const s2 = toggleEpisode(s1, "ep-4", items);
    expect(ids(s2.selected)).toEqual(["ep-2", "ep-4"]);
    expect(s2.anchorId).toBe("ep-4");

    // Unreleased ep-5 is ignored
    const s3 = toggleEpisode(s2, "ep-5", items);
    expect(s3).toBe(s2);

    // Toggling ep-2 off removes only ep-2
    const s4 = toggleEpisode(s2, "ep-2", items);
    expect(ids(s4.selected)).toEqual(["ep-4"]);
    expect(s4.anchorId).toBe("ep-2");
  });

  test("selectRange handles initial click, forward/backward ranges, replacement, additive mode, and unreleased skipping", () => {
    const items = makeItems();

    // First Shift+Click with no anchor selects target and establishes anchor
    const s1 = selectRange(EMPTY_SELECTION, "ep-3", items);
    expect(ids(s1.selected)).toEqual(["ep-3"]);
    expect(s1.anchorId).toBe("ep-3");

    // Forward range ep-3..ep-7 skips unreleased ep-5 and preserves anchor ep-3
    const s2 = selectRange(s1, "ep-7", items);
    expect(ids(s2.selected)).toEqual(["ep-3", "ep-4", "ep-6", "ep-7"]);
    expect(s2.anchorId).toBe("ep-3");

    // Retargeting backward from anchor ep-3 -> ep-1 replaces cleanly like Finder/Linear
    const s3 = selectRange(s2, "ep-1", items);
    expect(ids(s3.selected)).toEqual(["ep-1", "ep-2", "ep-3"]);
    expect(s3.anchorId).toBe("ep-3");

    // Additive range (Shift+Ctrl+Click) preserves existing selection outside new range
    const withAnchor = toggleEpisode(s3, "ep-6", items); // selected: 1,2,3,6; anchor: 6
    const s4 = selectRange(withAnchor, "ep-8", items, { additive: true });
    expect(ids(s4.selected)).toEqual(["ep-1", "ep-2", "ep-3", "ep-6", "ep-7", "ep-8"]);

    // Shift+Click on unreleased tile is a no-op
    expect(selectRange(s4, "ep-5", items)).toBe(s4);
  });

  test("selectRange follows reversed and filtered visible order", () => {
    const items = makeItems();
    // Filtered (remove ep-3, ep-4) and reversed: 8, 7, 6, 5(unreleased), 2, 1
    const visible = [items[7], items[6], items[5], items[4], items[1], items[0]];

    const s1 = selectRange(EMPTY_SELECTION, "ep-7", visible);
    const s2 = selectRange(s1, "ep-2", visible);
    expect(ids(s2.selected)).toEqual(["ep-7", "ep-6", "ep-2"]);

    // If previous anchor is filtered out of visible, Shift+Click establishes target as new anchor
    const s3 = selectRange(createSelectionState({ selected: ["ep-3"], anchorId: "ep-3" }), "ep-6", visible);
    expect(ids(s3.selected)).toEqual(["ep-6"]);
    expect(s3.anchorId).toBe("ep-6");
  });

  test("paint-drag paints forward/backward, shrinks back on reverse, skips unreleased, and supports removal mode", () => {
    const items = makeItems();

    // Unreleased start cannot begin drag
    expect(beginPaintDrag(EMPTY_SELECTION, "ep-5", items)).toBeNull();

    // Fresh Shift-drag replaces existing selection
    const prev = createSelectionState({ selected: ["ep-1"] });
    const started = beginPaintDrag(prev, "ep-3", items, { additive: false });
    expect(started).not.toBeNull();
    expect(ids(started!.state.selected)).toEqual(["ep-3"]);

    // Drag forward across ep-5 (unreleased) to ep-7
    const forward = updatePaintDrag(started!.state, started!.drag, "ep-7", items);
    expect(ids(forward.selected)).toEqual(["ep-3", "ep-4", "ep-6", "ep-7"]);

    // Drag back to ep-4 shrinks cleanly
    const shrunk = updatePaintDrag(forward, started!.drag, "ep-4", items);
    expect(ids(shrunk.selected)).toEqual(["ep-3", "ep-4"]);

    // Drag backward past anchor to ep-1
    const back = updatePaintDrag(shrunk, started!.drag, "ep-1", items);
    expect(ids(back.selected)).toEqual(["ep-1", "ep-2", "ep-3"]);

    // In Select mode (toggleMode: true), starting on an already-selected tile paints removal
    const removeStart = beginPaintDrag(
      createSelectionState({ selected: ["ep-1", "ep-2", "ep-3", "ep-4"], active: true }),
      "ep-2",
      items,
      { additive: true, toggleMode: true },
    )!;
    expect(removeStart.drag.mode).toBe("remove");
    const removed = updatePaintDrag(removeStart.state, removeStart.drag, "ep-3", items);
    expect(ids(removed.selected)).toEqual(["ep-1", "ep-4"]);
  });

  test("selectAllSelectable, selectUnwatched, invertSelection, clearSelection, and pruneSelection", () => {
    const items = makeItems();

    const all = selectAllSelectable(EMPTY_SELECTION, items);
    expect(ids(all.selected)).toEqual(["ep-1", "ep-2", "ep-3", "ep-4", "ep-6", "ep-7", "ep-8"]);
    expect(all.active).toBe(true);

    const unwatched = selectUnwatched(EMPTY_SELECTION, items);
    expect(ids(unwatched.selected)).toEqual(["ep-3", "ep-4", "ep-6", "ep-7", "ep-8"]);

    const inverted = invertSelection(unwatched, items);
    expect(ids(inverted.selected)).toEqual(["ep-1", "ep-2"]);

    const clearedKeep = clearSelection({ keepActive: true });
    expect(clearedKeep.selected.size).toBe(0);
    expect(clearedKeep.active).toBe(true);

    const clearedExit = clearSelection();
    expect(clearedExit).toBe(EMPTY_SELECTION);

    const pruned = pruneSelection(
      createSelectionState({ selected: ["ep-1", "ep-2", "ep-99"], anchorId: "ep-99", active: true }),
      new Set(["ep-1", "ep-2"]),
    );
    expect(ids(pruned.selected)).toEqual(["ep-1", "ep-2"]);
    expect(pruned.anchorId).toBeNull();
    expect(pruned.active).toBe(true);
  });

  test("summarizeSelection reports counts across watched, downloaded, and visible slices", () => {
    const items = makeItems(); // ep-1(w), ep-2(w,dl), ep-3, ep-4, ep-5(unrel), ep-6(dl), ep-7, ep-8
    const selected = new Set(["ep-2", "ep-3", "ep-6"]);
    const summary = summarizeSelection(selected, items);
    expect(summary).toEqual({
      count: 3,
      unwatchedCount: 2,
      watchedCount: 1,
      downloadedCount: 2,
      downloadableCount: 1,
      allVisibleSelected: false,
      selectableVisibleCount: 7,
      unwatchedVisibleCount: 5,
    });

    const visibleSubset = [items[1], items[2], items[5]];
    const subSummary = summarizeSelection(selected, items, visibleSubset);
    expect(subSummary.allVisibleSelected).toBe(true);
    expect(subSummary.selectableVisibleCount).toBe(3);
  });
});
