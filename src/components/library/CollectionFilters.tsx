import { useCallback, useDeferredValue, useMemo, useState, type ReactNode } from "react";
import { useT, type TranslateFn } from "../../lib/i18n";
import { Dropdown } from "../Dropdown";
import { EmptyState } from "../ui/EmptyState";
import { SearchField } from "../ui/SearchField";
import {
  activeParts,
  arrangeLibrary,
  decadeOptions,
  genreOptions,
  hidingParts,
  KIND_OPTIONS,
  needsFacts,
  readLibraryView,
  saveLibraryView,
  sortsOf,
  statusesOf,
  type FilterPart,
  type KindFilter,
  type LibraryCollectionName,
  type LibraryEntry,
  type LibraryFilters,
  type LibrarySort,
  type LibraryView,
  type StatusFilter,
} from "../../lib/library";

const ANY = "*";

export function libraryKindLabel(t: TranslateFn, kind: KindFilter): string {
  if (kind === "movie") return t("library.filter.movies");
  if (kind === "series") return t("library.filter.shows");
  return t("library.filter.all");
}

export function libraryStatusLabel(t: TranslateFn, status: StatusFilter): string {
  if (status === "unstarted") return t("library.filter.statusUnstarted");
  if (status === "progress") return t("library.filter.statusProgress");
  if (status === "watched") return t("library.filter.statusWatched");
  return t("library.filter.statusAny");
}

export function librarySortLabel(t: TranslateFn, sort: LibrarySort): string {
  if (sort === "added") return t("library.filter.sortAdded");
  if (sort === "title") return t("library.filter.sortTitle");
  if (sort === "year") return t("library.filter.sortYear");
  if (sort === "watched") return t("library.filter.sortWatched");
  return t("library.filter.sortRating");
}

export function FilteredCollection<T>({ collection, title, entries, children }: { collection: LibraryCollectionName; title: string; entries: LibraryEntry<T>[] | undefined; children: (items: T[] | undefined) => ReactNode }) {
  const t = useT();
  const [view, setView] = useState<LibraryView>(() => readLibraryView(collection));
  const [query, setQuery] = useState("");
  const deferred = useDeferredValue(query);
  const update = useCallback(
    (patch: Partial<LibraryView>) =>
      setView((v) => {
        const next = { ...v, ...patch };
        saveLibraryView(collection, next);
        return next;
      }),
    [collection],
  );
  const decadeLabel = useCallback((d: number) => t("library.filter.decade", { decade: String(d) }), [t]);
  const filters: LibraryFilters = useMemo(() => ({ ...view, query: deferred }), [view, deferred]);
  const arranged = useMemo(() => entries && arrangeLibrary(entries, filters), [entries, filters]);
  const genres = useMemo(() => genreOptions(entries ?? [], view.genre), [entries, view.genre]);
  const decades = useMemo(() => decadeOptions(entries ?? [], view.decade), [entries, view.decade]);
  const kindOptions = useMemo(() => KIND_OPTIONS.map((o) => ({ value: o.value, label: libraryKindLabel(t, o.value) })), [t]);
  const statusOptions = useMemo(() => statusesOf(collection).map((s) => ({ value: s, label: libraryStatusLabel(t, s) })), [collection, t]);
  const sortOptions = useMemo(() => sortsOf(collection).map((s) => ({ value: s, label: librarySortLabel(t, s) })), [collection, t]);
  const genreDropdownOptions = useMemo(
    () => (genres.length > 0 ? [{ value: ANY, label: t("library.filter.allGenres") }, ...genres.map((g) => ({ value: g, label: g }))] : null),
    [genres, t],
  );
  const decadeDropdownOptions = useMemo(
    () => (decades.length > 0 ? [{ value: ANY, label: t("library.filter.anyYear") }, ...decades.map((d) => ({ value: String(d), label: decadeLabel(d) }))] : null),
    [decades, decadeLabel, t],
  );
  const onKindChange = useCallback((kind: KindFilter) => update({ kind }), [update]);
  const onStatusChange = useCallback((status: StatusFilter) => update({ status }), [update]);
  const onGenreChange = useCallback((g: string) => update({ genre: g === ANY ? "" : g }), [update]);
  const onDecadeChange = useCallback((d: string) => update({ decade: d === ANY ? 0 : Number(d) }), [update]);
  const onSortChange = useCallback((sort: LibrarySort) => update({ sort }), [update]);
  const active = activeParts(filters);
  const clear = useCallback(() => {
    setQuery("");
    update({ kind: "all", status: "any", genre: "", decade: 0 });
  }, [update]);

  const partLabel = (part: FilterPart, f: LibraryFilters): string => {
    if (part === "kind") return libraryKindLabel(t, f.kind);
    if (part === "status") return libraryStatusLabel(t, f.status);
    if (part === "genre") return f.genre;
    if (part === "decade") return decadeLabel(f.decade);
    return t("library.filter.quotedQuery", { query: f.query.trim() });
  };
  const listed = (parts: string[]) => (parts.length < 2 ? parts.join("") : t("library.filter.listAnd", { head: parts.slice(0, -1).join(", "), last: parts[parts.length - 1] }));

  const looking = arranged && arranged.undecided > 0 && (needsFacts(view) || !!filters.query.trim());
  const empty = entries && arranged && entries.length > 0 && arranged.items.length === 0;

  return (
    <>
      <div className="library-filters" role="search" aria-label={t("library.filter.searchAndFilterAria", { title })}>
        <SearchField look="pill" className="library-search" label={t("library.filter.searchAria", { title })} placeholder={t("common.search")} value={query} onChange={setQuery} />
        {/* Filters stay quiet text until one is set, so a changed filter is the only filled control in the row. */}
        <span className="library-filter" data-set={view.kind !== "all" || undefined}>
          <Dropdown<KindFilter> label={t("library.filter.show")} value={view.kind} onChange={onKindChange} options={kindOptions} />
        </span>
        <span className="library-filter" data-set={view.status !== "any" || undefined}>
          <Dropdown<StatusFilter> label={t("library.filter.status")} value={view.status} onChange={onStatusChange} options={statusOptions} />
        </span>
        {genreDropdownOptions && (
          <span className="library-filter" data-set={!!view.genre || undefined}>
            <Dropdown label={t("library.filter.genre")} value={view.genre || ANY} onChange={onGenreChange} options={genreDropdownOptions} />
          </span>
        )}
        {decadeDropdownOptions && (
          <span className="library-filter" data-set={!!view.decade || undefined}>
            <Dropdown
              label={t("library.filter.year")}
              value={view.decade ? String(view.decade) : ANY}
              onChange={onDecadeChange}
              options={decadeDropdownOptions}
            />
          </span>
        )}
        <span className="library-filter library-sort">
          <Dropdown<LibrarySort> label={t("browse.sortBy")} value={view.sort} onChange={onSortChange} options={sortOptions} />
        </span>
      </div>
      {entries && arranged && entries.length > 0 && (
        <p className="library-filter-summary t-caption muted" aria-live="polite">
          {active.length ? t("library.filter.shownOfTotal", { shown: arranged.items.length, count: entries.length }) : t("library.itemCount", { count: entries.length })}
          {looking && ` · ${t("library.filter.stillLookingUp", { count: arranged.undecided })}`}
          {active.length > 0 && (
            <>
              {" · "}
              <button className="settings-link" onClick={clear}>{t("library.filter.clearFilters")}</button>
            </>
          )}
        </p>
      )}
      {empty ? (
        <EmptyState action={{ label: t("library.filter.clearFilters"), onClick: clear }}>
          {t("library.filter.nothingMatches", { title, filters: listed(hidingParts(entries, filters).map((p) => partLabel(p, filters))) })}
        </EmptyState>
      ) : (
        children(arranged?.items)
      )}
    </>
  );
}
