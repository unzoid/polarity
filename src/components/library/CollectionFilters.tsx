import { useCallback, useDeferredValue, useMemo, useState, type ReactNode } from "react";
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
  SORT_LABELS,
  sortsOf,
  STATUS_LABELS,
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
const decadeLabel = (d: number) => `${d}s`;
const titles = (n: number) => `${n} title${n === 1 ? "" : "s"}`;
const listed = (parts: string[]) => (parts.length < 2 ? parts.join("") : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`);

function partLabel(part: FilterPart, f: LibraryFilters): string {
  if (part === "kind") return KIND_OPTIONS.find((o) => o.value === f.kind)!.label;
  if (part === "status") return STATUS_LABELS[f.status];
  if (part === "genre") return f.genre;
  if (part === "decade") return decadeLabel(f.decade);
  return `“${f.query.trim()}”`;
}

export function FilteredCollection<T>({ collection, title, entries, children }: { collection: LibraryCollectionName; title: string; entries: LibraryEntry<T>[] | undefined; children: (items: T[] | undefined) => ReactNode }) {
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
  const filters: LibraryFilters = useMemo(() => ({ ...view, query: deferred }), [view, deferred]);
  const arranged = useMemo(() => entries && arrangeLibrary(entries, filters), [entries, filters]);
  const genres = useMemo(() => genreOptions(entries ?? [], view.genre), [entries, view.genre]);
  const decades = useMemo(() => decadeOptions(entries ?? [], view.decade), [entries, view.decade]);
  const statusOptions = useMemo(() => statusesOf(collection).map((s) => ({ value: s, label: STATUS_LABELS[s] })), [collection]);
  const sortOptions = useMemo(() => sortsOf(collection).map((s) => ({ value: s, label: SORT_LABELS[s] })), [collection]);
  const genreDropdownOptions = useMemo(
    () => (genres.length > 0 ? [{ value: ANY, label: "All Genres" }, ...genres.map((g) => ({ value: g, label: g }))] : null),
    [genres],
  );
  const decadeDropdownOptions = useMemo(
    () => (decades.length > 0 ? [{ value: ANY, label: "Any Year" }, ...decades.map((d) => ({ value: String(d), label: decadeLabel(d) }))] : null),
    [decades],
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

  const looking = arranged && arranged.undecided > 0 && (needsFacts(view) || !!filters.query.trim());
  const empty = entries && arranged && entries.length > 0 && arranged.items.length === 0;

  return (
    <>
      <div className="library-filters" role="search" aria-label={`Search and filter ${title}`}>
        <SearchField look="pill" className="library-search" label={`Search ${title}`} placeholder="Search" value={query} onChange={setQuery} />
        {/* Filters stay quiet text until one is set, so a changed filter is the only filled control in the row. */}
        <span className="library-filter" data-set={view.kind !== "all" || undefined}>
          <Dropdown<KindFilter> label="Show" value={view.kind} onChange={onKindChange} options={KIND_OPTIONS} />
        </span>
        <span className="library-filter" data-set={view.status !== "any" || undefined}>
          <Dropdown<StatusFilter> label="Status" value={view.status} onChange={onStatusChange} options={statusOptions} />
        </span>
        {genreDropdownOptions && (
          <span className="library-filter" data-set={!!view.genre || undefined}>
            <Dropdown label="Genre" value={view.genre || ANY} onChange={onGenreChange} options={genreDropdownOptions} />
          </span>
        )}
        {decadeDropdownOptions && (
          <span className="library-filter" data-set={!!view.decade || undefined}>
            <Dropdown
              label="Year"
              value={view.decade ? String(view.decade) : ANY}
              onChange={onDecadeChange}
              options={decadeDropdownOptions}
            />
          </span>
        )}
        <span className="library-filter library-sort">
          <Dropdown<LibrarySort> label="Sort by" value={view.sort} onChange={onSortChange} options={sortOptions} />
        </span>
      </div>
      {entries && arranged && entries.length > 0 && (
        <p className="library-filter-summary t-caption muted" aria-live="polite">
          {active.length ? `${arranged.items.length} of ${titles(entries.length)}` : titles(entries.length)}
          {looking && ` · Still looking up ${titles(arranged.undecided)}, shown until their details are in`}
          {active.length > 0 && (
            <>
              {" · "}
              <button className="settings-link" onClick={clear}>Clear Filters</button>
            </>
          )}
        </p>
      )}
      {empty ? (
        <EmptyState action={{ label: "Clear Filters", onClick: clear }}>
          Nothing in {title} matches {listed(hidingParts(entries, filters).map((p) => partLabel(p, filters)))}.
        </EmptyState>
      ) : (
        children(arranged?.items)
      )}
    </>
  );
}
