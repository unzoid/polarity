import { memo, useCallback, useState } from "react";
import { KIND_OPTIONS, readLibraryView, saveLibraryView, SORT_LABELS, sortsOf, STATUS_LABELS, statusesOf, type LibraryView } from "../lib/library";
import { TvRail } from "./TvRails";

export function useTvLibraryView() {
  const [view, setView] = useState<LibraryView>(() => readLibraryView("saved", undefined, "tv"));
  const update = useCallback(
    (patch: Partial<LibraryView>) =>
      setView((v) => {
        const next = { ...v, ...patch };
        saveLibraryView("tv", next);
        return next;
      }),
    [],
  );
  return [view, update] as const;
}

const next = <T,>(list: readonly T[], current: T) => list[(list.indexOf(current) + 1) % list.length];
const KINDS = KIND_OPTIONS.map((o) => o.value);
const STATUSES = statusesOf("saved");
const SORTS = sortsOf("saved");

export const TvArrangeRail = memo(function TvArrangeRail({
  view,
  onChange,
  nothing,
}: {
  view: LibraryView;
  onChange: (patch: Partial<LibraryView>) => void;
  /** The filters hide every saved and watched title. */
  nothing: boolean;
}) {
  const filtered = view.kind !== "all" || view.status !== "any";
  return (
    <TvRail title="Arrange" note={nothing ? "Nothing saved or watched matches these filters" : undefined} shelfInfo={false}>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ kind: next(KINDS, view.kind) })}>
        Show: {KIND_OPTIONS.find((o) => o.value === view.kind)!.label}
      </button>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ status: next(STATUSES, view.status) })}>
        Status: {STATUS_LABELS[view.status]}
      </button>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ sort: next(SORTS, view.sort) })}>
        Sort: {SORT_LABELS[view.sort]}
      </button>
      {filtered && (
        <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ kind: "all", status: "any" })}>
          Clear Filters
        </button>
      )}
    </TvRail>
  );
});
