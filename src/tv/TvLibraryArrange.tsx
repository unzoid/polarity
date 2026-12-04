import { useState } from "react";
import { KIND_OPTIONS, readLibraryView, saveLibraryView, SORT_LABELS, sortsOf, STATUS_LABELS, statusesOf, type LibraryView } from "../lib/library";
import { TvRail } from "./TvRails";

export function useTvLibraryView() {
  const [view, setView] = useState<LibraryView>(() => readLibraryView("saved", undefined, "tv"));
  const update = (patch: Partial<LibraryView>) => setView((v) => { const next = { ...v, ...patch }; saveLibraryView("tv", next); return next; });
  return [view, update] as const;
}

const next = <T,>(list: readonly T[], current: T) => list[(list.indexOf(current) + 1) % list.length];

export function TvArrangeRail({ view, onChange, nothing }: { view: LibraryView; onChange: (patch: Partial<LibraryView>) => void; nothing: boolean }) {
  const pills: [string, () => void][] = [
    [`Show: ${KIND_OPTIONS.find((o) => o.value === view.kind)!.label}`, () => onChange({ kind: next(KIND_OPTIONS.map((o) => o.value), view.kind) })],
    [`Status: ${STATUS_LABELS[view.status]}`, () => onChange({ status: next(statusesOf("saved"), view.status) })],
    [`Sort: ${SORT_LABELS[view.sort]}`, () => onChange({ sort: next(sortsOf("saved"), view.sort) })],
  ];
  return (
    <TvRail title="Arrange" note={nothing ? "Nothing saved or watched matches these filters" : undefined}>
      {pills.map(([label, click]) => <button key={label.split(":")[0]} className="tv-pill tv-arrange-pill" onClick={click}>{label}</button>)}
      {(view.kind !== "all" || view.status !== "any") && (
        <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ kind: "all", status: "any" })}>Clear Filters</button>
      )}
    </TvRail>
  );
}
