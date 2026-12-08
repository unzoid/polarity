import { memo, useCallback, useState } from "react";
import { libraryKindLabel, librarySortLabel, libraryStatusLabel } from "../components/library/CollectionFilters";
import { useT } from "../lib/i18n";
import { KIND_OPTIONS, readLibraryView, saveLibraryView, sortsOf, statusesOf, type LibraryView } from "../lib/library";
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
  const t = useT();
  const filtered = view.kind !== "all" || view.status !== "any";
  return (
    <TvRail title={t("library.arrange.title")} note={nothing ? t("library.arrange.emptyNote") : undefined} shelfInfo={false}>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ kind: next(KINDS, view.kind) })}>
        {t("library.arrange.showLabel", { label: libraryKindLabel(t, view.kind) })}
      </button>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ status: next(STATUSES, view.status) })}>
        {t("library.arrange.statusLabel", { label: libraryStatusLabel(t, view.status) })}
      </button>
      <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ sort: next(SORTS, view.sort) })}>
        {t("library.arrange.sortLabel", { label: librarySortLabel(t, view.sort) })}
      </button>
      {filtered && (
        <button className="tv-pill tv-arrange-pill" onClick={() => onChange({ kind: "all", status: "any" })}>
          {t("library.filter.clearFilters")}
        </button>
      )}
    </TvRail>
  );
});
