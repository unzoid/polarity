import { memo, useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { DownloadButton } from "../DownloadButton";
import { AutoDownloadsNote, DownloadFolder } from "./DownloadFolder";
import { TrashLid, useConfirmDelete } from "../ConfirmDeleteButton";
import { Dropdown } from "../Dropdown";
import { Segmented } from "../Segmented";
import { StillPlaceholder } from "../StillPlaceholder";
import { Img } from "../Img";
import { ChevronDown, Download, Play, Watched } from "../icons";
import { Button, buttonClass } from "../ui/Button";
import { EmptyScene } from "../ui/EmptyScene";
import { EmptyState } from "../ui/EmptyState";
import { SearchField } from "../ui/SearchField";
import {
  DOWNLOAD_FILTERS,
  DOWNLOAD_SORTS,
  SEARCH_FROM,
  activeProgress,
  bytesOnDisk,
  downloadFraction,
  downloadsSummary,
  filterTitles,
  groupDownloads,
  isActive,
  keepOpen,
  localStream,
  readDownloadsView,
  removeDownloads,
  saveDownloadsView,
  sortTitles,
  useAllLeaving,
  useAutoDownloads,
  useDownloads,
  useDownloadsStorage,
  useLeaving,
  watchedFraction,
  watchedIds,
  watchedSet,
  type Download as DownloadRecord,
  type DownloadSeason,
  type DownloadTitle,
  type DownloadsView,
} from "../../lib/library";
import { episodeCode, formatBytes } from "../../lib/format";
import { useProgressOf } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import { useFormFactor, usePresence } from "../../lib/ui";
import { useTvMode } from "../../tv/tvMode";

const FILTER_OPTIONS = DOWNLOAD_FILTERS.map((f) => ({ id: f.value, label: f.label }));

const plural = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;
const seasonName = (s: number) => (s === 0 ? "Specials" : `Season ${s}`);

/**
 * Library → Downloads (#15): how much they take and how much room is left, what's still coming down
 * in a section of its own, then one compact row per title that opens to its episodes (by season when
 * a show spans several). Sorted, filtered and searched; whole titles, seasons, everything watched or a
 * selection deleted at once. Which titles are open, the sort and the filter are kept on this device.
 */
export function DownloadsPage() {
  const { tab } = useNavigation();
  const { data } = useDownloads();
  const all = useMemo(() => data ?? [], [data]);
  const metaIds = useMemo(() => [...new Set(all.map((d) => d.metaId))], [all]);
  const progress = useProgressOf(metaIds);
  const watched = useMemo(() => watchedSet(progress, watchedFraction()), [progress]);
  const lastWatched = useMemo(() => {
    const m = new Map<string, number>();
    for (const p of progress) m.set(p.metaId, Math.max(m.get(p.metaId) ?? 0, p.updatedAt));
    return m;
  }, [progress]);

  // A phone's page is the list and little else: no Movies / Shows / In Progress switch (what's coming down has
  // its own section at the top already), so everything shows whatever this device's last choice was.
  const phone = useFormFactor().form === "phone";
  const tv = useTvMode();
  const [stored, setView] = useState<DownloadsView>(readDownloadsView);
  const view = useMemo((): DownloadsView => (phone ? { ...stored, filter: "all" } : stored), [stored, phone]);
  const [query, setQuery] = useState("");
  const activeQuery = tv ? "" : query;
  const [selected, setSelected] = useState<Set<string> | null>(null);
  const selectBar = usePresence(selected, 220);
  const update = (patch: Partial<DownloadsView>) =>
    setView((v) => {
      const next = { ...v, ...patch };
      saveDownloadsView(next);
      return next;
    });

  const toggleOpen = useCallback(
    (key: string) =>
      setView((v) => {
        const next = { ...v, open: v.open.includes(key) ? v.open.filter((k) => k !== key) : [...v.open, key] };
        saveDownloadsView(next);
        return next;
      }),
    [],
  );
  const selection: Selection = useMemo(
    () =>
      selected && {
        has: (id: string) => selected.has(id),
        set: (ids: string[], on: boolean) =>
          setSelected((s) => {
            const next = new Set(s);
            for (const id of ids) on ? next.add(id) : next.delete(id);
            return next;
          }),
      },
    [selected],
  );

  const active = useMemo(() => all.filter(isActive), [all]);
  // The list is polled every second while something downloads; the finished titles are only grouped again when
  // they change, so their rows (memo) aren't drawn again with every poll.
  const done = useMemo(() => all.filter((d) => !isActive(d)), [all]);
  const doneKey = done.map((d) => `${d.id}:${bytesOnDisk(d)}`).join("|");
  const finished = useMemo(() => groupDownloads(done, watched, lastWatched), [doneKey, watched, lastWatched]); // done read through doneKey
  const shownTitles = useMemo(
    () => (view.filter === "active" ? [] : sortTitles(filterTitles(finished, view.filter, activeQuery), view.sort)),
    [finished, view.filter, view.sort, activeQuery],
  );
  const shownActive = useMemo(
    () =>
      groupDownloads(active, watched, lastWatched)
        .filter((t) => filterTitles([t], view.filter, activeQuery).length)
        .flatMap((t) => t.items),
    [active, watched, lastWatched, view.filter, activeQuery],
  );

  // Forget open groups and selected rows that are gone (deleted here, or elsewhere).
  const live = data !== undefined;
  useEffect(() => {
    if (!live) return;
    const open = keepOpen(view.open, finished);
    if (open.length !== view.open.length) update({ open });
    setSelected((s) => {
      if (!s || s.size === 0) return s;
      const allIds = new Set(all.map((d) => d.id));
      let dropped = false;
      for (const id of s) {
        if (!allIds.has(id)) {
          dropped = true;
          break;
        }
      }
      if (!dropped) return s;
      const next = new Set<string>();
      for (const id of s) if (allIds.has(id)) next.add(id);
      return next;
    });
    // Runs when the list changes; `view.open` is read, not watched.
  }, [all, finished, live]);

  const openSet = useMemo(() => new Set(view.open), [view.open]);

  if (data?.length === 0) {
    return (
      <EmptyScene art="box" title="No downloads yet" action={{ label: "Find Something to Watch", onClick: () => tab({ name: "home" }) }}>
        Download a movie or an episode with <Download size={15} className="inline-icon" /> on its page to watch it without a connection.
      </EmptyScene>
    );
  }
  if (!data) return null;

  const allWatched = watchedIds(done, watched);
  const shownIds = [...shownActive, ...shownTitles.flatMap((t) => t.items)].map((d) => d.id);

  return (
    <div className="downloads" data-selecting={selected ? "" : undefined}>
      <StorageSummary list={all} />
      <div className="downloads-toolbar" data-nav-row data-nav-group>
        {!phone && (
          <Segmented
            label="Show"
            options={FILTER_OPTIONS}
            value={view.filter}
            onChange={(filter) => update({ filter })}
          />
        )}
        {!tv && finished.length + new Set(active.map((d) => d.metaId)).size > SEARCH_FROM && (
          <SearchField look="pill" label="Search downloads" placeholder="Search" value={query} onChange={setQuery} className="downloads-search" />
        )}
        {tv ? (
          <Button
            className="downloads-sort-cycle"
            aria-label={`Sort by: ${DOWNLOAD_SORTS.find((s) => s.value === view.sort)?.label ?? "Recently Downloaded"}`}
            onClick={() => {
              const idx = DOWNLOAD_SORTS.findIndex((s) => s.value === view.sort);
              update({ sort: DOWNLOAD_SORTS[(idx + 1) % DOWNLOAD_SORTS.length].value });
            }}
          >
            Sort: {DOWNLOAD_SORTS.find((s) => s.value === view.sort)?.label ?? "Recently Downloaded"}
          </Button>
        ) : (
          <Dropdown label="Sort by" value={view.sort} onChange={(sort) => update({ sort })} options={DOWNLOAD_SORTS} />
        )}
        <span className="downloads-toolbar-gap" />
        {!selected && allWatched.length > 0 && <BulkDelete ids={allWatched} label={`Delete All Watched (${allWatched.length})`} />}
        <Button
          variant={selected ? "primary" : "plain"}
          className="downloads-select"
          onClick={() => setSelected(selected ? null : new Set())}
          aria-pressed={!!selected}
        >
          {selected ? "Done" : "Select"}
        </Button>
      </div>

      {shownActive.length > 0 && <ActiveSection list={shownActive} selection={selection} />}

      {shownTitles.length > 0 && (
        <section className="downloads-library" aria-label="Downloaded">
          {shownActive.length > 0 && <h2 className="downloads-heading t-title3">Downloaded</h2>}
          <div className="downloads-panel">
            {shownTitles.map((t) => {
              const titleOpen = openSet.has(t.key);
              const openSeasons =
                titleOpen && t.seasons.length
                  ? t.seasons
                      .filter((s) => openSet.has(s.key))
                      .map((s) => s.key)
                      .join("|")
                  : "";
              return (
                <TitleGroup
                  key={t.key}
                  title={t}
                  watched={watched}
                  isOpen={titleOpen}
                  openSeasons={openSeasons}
                  onToggle={toggleOpen}
                  selection={selection}
                />
              );
            })}
          </div>
        </section>
      )}
      {!shownActive.length && !shownTitles.length && (
        <EmptyState>{view.filter === "active" && !activeQuery ? "Nothing is downloading." : "No downloads match."}</EmptyState>
      )}

      {/* While selecting, the actions float over the list at the bottom of the window, as in Photos. */}
      {selectBar.shown && (
        <div
          className="downloads-selectbar"
          role="region"
          aria-label="Selection"
          data-leaving={selectBar.leaving || undefined}
          data-nav-row={!selectBar.leaving || undefined}
        >
          <Button
            disabled={selectBar.leaving}
            onClick={() => setSelected(selectBar.shown!.size === shownIds.length ? new Set() : new Set(shownIds))}
          >
            {selectBar.shown.size === shownIds.length && shownIds.length ? "Select None" : "Select All"}
          </Button>
          <span className="downloads-selectbar-count t-callout tabular" aria-live="polite">
            {selectBar.shown.size ? `${selectBar.shown.size} selected` : "Select downloads"}
          </span>
          <BulkDelete
            ids={[...selectBar.shown]}
            label="Delete"
            disabled={selectBar.leaving || !selectBar.shown.size}
            onDone={() => setSelected(new Set())}
          />
        </div>
      )}
    </div>
  );
}

type Selection = { has: (id: string) => boolean; set: (ids: string[], on: boolean) => void } | null;

/** "23 downloads · 41.7 GB · 112 GB free", and the folder they're in. */
function StorageSummary({ list }: { list: DownloadRecord[] }) {
  const { data: storage } = useDownloadsStorage();
  const { count, bytes } = downloadsSummary(list);
  const parts = [plural(count, "download"), formatBytes(bytes), storage?.free != null ? `${formatBytes(storage.free)} free` : null];
  return (
    <div className="downloads-summary">
      <p className="t-headline tabular">{parts.filter(Boolean).join(" · ")}</p>
      {/* A phone's app keeps its files in its own container: a path there is nothing anyone can go to (Android
          offers an SD card instead, iOS nothing). */}
      <DownloadFolder storage={storage} />
      <AutoDownloadsNote />
    </div>
  );
}

/** Downloading, paused and failed, above the rest, with how far they've come together. */
function ActiveSection({ list, selection }: { list: DownloadRecord[]; selection: Selection }) {
  const f = activeProgress(list);
  const moving = list.filter((d) => d.state === "downloading").length;
  return (
    <section className="downloads-active" aria-label="In progress">
      <div className="downloads-active-head">
        <h2 className="downloads-heading t-title3">{moving ? `Downloading ${moving} of ${list.length}` : "In Progress"}</h2>
        {f != null && (
          <span
            className="downloads-active-bar"
            role="progressbar"
            aria-label="Overall progress"
            aria-valuenow={Math.round(f * 100)}
            aria-valuemin={0}
            aria-valuemax={100}
          >
            <span style={{ transform: `scaleX(${f})` }} />
          </span>
        )}
      </div>
      <ul className="download-rows downloads-panel">
        {list.map((d) => (
          <DownloadRow key={d.id} d={d} series={d.type === "series"} watched={false} selection={selection} showTitle />
        ))}
      </ul>
    </section>
  );
}

/**
 * One title, one compact row: its poster, its name and "12 episodes · 14.2 GB · 4 unwatched". A movie
 * plays from it; a show opens to its episodes (by season when it spans several) with its deletes on top.
 * Opening and closing fold the rows in and out through a 0fr ↔ 1fr grid row, as a delete does.
 */
const TitleGroup = memo(function TitleGroup({
  title,
  watched,
  isOpen,
  openSeasons,
  onToggle,
  selection,
}: {
  title: DownloadTitle;
  watched: Set<string>;
  isOpen: boolean;
  openSeasons: string;
  onToggle: (key: string) => void;
  selection: Selection;
}) {
  const ids = useMemo(() => title.items.map((d) => d.id), [title.items]);
  const allLeaving = useAllLeaving(ids);
  const openSeasonSet = useMemo(() => (openSeasons ? new Set(openSeasons.split("|")) : null), [openSeasons]);
  if (title.type !== "series") {
    return (
      <section className="download-group download-title" data-leaving={allLeaving || undefined}>
        <div className="download-group-fold">
          <ul className="download-rows">
            {title.items.map((d) => (
              <DownloadRow key={d.id} d={d} series={false} watched={watched.has(d.id)} selection={selection} poster />
            ))}
          </ul>
        </div>
      </section>
    );
  }
  const bodyId = `download-title-${title.key}`;
  const watchedHere = watchedIds(title.items, watched);
  return (
    <section className="download-group download-title" data-open={isOpen || undefined} data-leaving={allLeaving || undefined}>
      <div className="download-group-fold">
        <div className="download-title-head" data-nav-row>
          {selection && <SelectBox ids={ids} selection={selection} label={`Select every episode of ${title.name}`} />}
          <button className="download-title-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(title.key)}>
            <span className="download-title-poster">{title.poster ? <Img src={title.poster} alt="" /> : <StillPlaceholder />}</span>
            <span className="download-row-text">
              <span className="t-headline">{title.name}</span>
              <span className="t-caption faint tabular">
                {[plural(title.items.length, "episode"), formatBytes(title.bytes), title.unwatched ? `${title.unwatched} unwatched` : "All watched"].join(
                  " · ",
                )}
              </span>
            </span>
            <ChevronDown size={18} className="download-title-chevron" />
          </button>
        </div>
        <Fold open={isOpen} id={bodyId}>
          <div className="download-title-actions" data-nav-row>
            {watchedHere.length > 0 && <BulkDelete ids={watchedHere} label={`Delete Watched (${watchedHere.length})`} small />}
            <BulkDelete ids={ids} label="Delete All" small />
          </div>
          {title.seasons.length ? (
            title.seasons.map((s) => (
              <SeasonGroup key={s.key} season={s} watched={watched} isOpen={!!openSeasonSet?.has(s.key)} onToggle={onToggle} selection={selection} />
            ))
          ) : (
            <ul className="download-rows">
              {title.items.map((d) => (
                <DownloadRow key={d.id} d={d} series watched={watched.has(d.id)} selection={selection} />
              ))}
            </ul>
          )}
        </Fold>
      </div>
    </section>
  );
});

/** "Season 1 · 8 episodes · 9.6 GB", folding open to its episodes; its own deletes on the right. */
const SeasonGroup = memo(function SeasonGroup({
  season,
  watched,
  isOpen,
  onToggle,
  selection,
}: {
  season: DownloadSeason;
  watched: Set<string>;
  isOpen: boolean;
  onToggle: (key: string) => void;
  selection: Selection;
}) {
  const ids = useMemo(() => season.items.map((d) => d.id), [season.items]);
  const allLeaving = useAllLeaving(ids);
  const bodyId = `download-season-${season.key}`;
  const watchedHere = watchedIds(season.items, watched);
  return (
    <div className="download-group download-season" data-open={isOpen || undefined} data-leaving={allLeaving || undefined}>
      <div className="download-group-fold">
        <div className="download-season-head" data-nav-row>
          {selection && <SelectBox ids={ids} selection={selection} label={`Select every episode of ${seasonName(season.season)}`} />}
          <button className="download-season-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(season.key)}>
            <ChevronDown size={16} className="download-title-chevron" />
            <span className="t-callout">{seasonName(season.season)}</span>
            <span className="t-caption faint tabular">
              {[plural(season.items.length, "episode"), formatBytes(season.bytes), season.unwatched ? `${season.unwatched} unwatched` : "All watched"].join(
                " · ",
              )}
            </span>
          </button>
          {watchedHere.length > 0 && <BulkDelete ids={watchedHere} label={`Delete Watched (${watchedHere.length})`} small />}
          <BulkDelete ids={ids} label="Delete Season" small />
        </div>
        <Fold open={isOpen} id={bodyId}>
          <ul className="download-rows">
            {season.items.map((d) => (
              <DownloadRow key={d.id} d={d} series watched={watched.has(d.id)} selection={selection} />
            ))}
          </ul>
        </Fold>
      </div>
    </div>
  );
});

/**
 * What's inside an open group; while closed it's folded to nothing and out of the tab order. Its rows are only
 * there while it's open or closing, so a page of closed titles doesn't draw every episode.
 */
function Fold({ open, id, children }: { open: boolean; id: string; children: ReactNode }) {
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);
  return (
    <div
      className="download-fold"
      id={id}
      data-open={open || undefined}
      inert={!open}
      onTransitionEnd={(e) => {
        if (!open && e.target === e.currentTarget) setMounted(false);
      }}
    >
      <div className="download-fold-inner">{mounted && children}</div>
    </div>
  );
}

/** A checkbox for one download or a group of them (mixed when only some are picked). */
function SelectBox({ ids, selection, label }: { ids: string[]; selection: NonNullable<Selection>; label: string }) {
  const picked = ids.filter((id) => selection.has(id)).length;
  return (
    <input
      type="checkbox"
      className="download-check"
      aria-label={label}
      checked={picked === ids.length && ids.length > 0}
      ref={(el) => {
        if (el) el.indeterminate = picked > 0 && picked < ids.length;
      }}
      onChange={(e) => selection.set(ids, e.target.checked)}
    />
  );
}

/** A text button that deletes several at once: the first click arms it (red, the bin's lid open), the second deletes. */
function BulkDelete({
  ids,
  label,
  small = false,
  disabled = false,
  onDone,
}: {
  ids: string[];
  label: string;
  small?: boolean;
  disabled?: boolean;
  onDone?: () => void;
}) {
  const { armed, props } = useConfirmDelete(() => {
    void removeDownloads(ids).then(onDone);
  }, label);
  return (
    <button
      type="button"
      className={buttonClass("plain", false, `confirm-delete downloads-bulk${small ? " downloads-bulk-sm" : ""}`)}
      disabled={disabled}
      {...props}
      aria-label={armed ? `Click again: ${label}` : label}
    >
      <TrashLid size={small ? 15 : 17} />
      <span>{armed ? "Click Again to Delete" : label}</span>
    </button>
  );
}

/** "S1 E3 · 1080p · 2.4 GB", or how far along it is. */
export function downloadLine(d: DownloadRecord) {
  const ep = d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null;
  const f = downloadFraction(d);
  const status =
    d.state === "done"
      ? formatBytes(bytesOnDisk(d))
      : d.state === "failed"
        ? "Failed"
        : `${d.state === "paused" ? "Paused" : "Downloading"}${f != null ? ` · ${Math.round(f * 100)}%` : ""}`;
  return [ep, d.quality, status].filter(Boolean).join(" · ");
}

function usePlayDownload() {
  const { navigate } = useNavigation();
  return (d: DownloadRecord) => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) });
}

/**
 * A movie or an episode. Deleting it folds the row shut (height via a 1fr → 0fr grid row, with a fade
 * and a slight drop in scale) before it leaves the list, so the rows below slide up instead of jumping.
 * `poster`: a movie's own row, its poster beside it; `showTitle`: in the In Progress section, the
 * show's name above the episode.
 */
const DOWNLOAD_ROW_ACTION_CLASS = buttonClass("plain", true, "download-row-action quiet-btn");

const DownloadRow = memo(function DownloadRow({
  d,
  series,
  watched,
  selection,
  poster = false,
  showTitle = false,
}: {
  d: DownloadRecord;
  series: boolean;
  watched: boolean;
  selection: Selection;
  poster?: boolean;
  showTitle?: boolean;
}) {
  const leaving = useLeaving(d.id);
  const auto = useAutoDownloads().ids.has(d.id);
  const play = usePlayDownload();
  const name = series && d.episode != null ? `${d.episode}. ${d.episodeTitle ?? `Episode ${d.episode}`}` : d.name;
  const art = poster ? d.poster : (d.thumbnail ?? d.background);
  const selecting = selection !== null;
  const picked = selection?.has(d.id) ?? false;
  const buttonItem = useMemo(
    () => ({ id: d.metaId, type: d.type, name: d.name, poster: d.poster, background: d.background, logo: d.logo }),
    [d.metaId, d.type, d.name, d.poster, d.background, d.logo],
  );
  const buttonVideo = useMemo(
    () => (series ? { id: d.id, title: d.episodeTitle ?? "", season: d.season ?? 0, episode: d.episode ?? 0, thumbnail: d.thumbnail } : undefined),
    [series, d.id, d.episodeTitle, d.season, d.episode, d.thumbnail],
  );
  return (
    <li className="download-row" data-state={d.state} data-watched={watched || undefined} data-leaving={leaving || undefined}>
      <div className="download-row-fold">
        <div className="download-row-inner" data-nav-row>
          {selection && <SelectBox ids={[d.id]} selection={selection} label={`Select ${series && showTitle ? `${d.name} ` : ""}${name}`} />}
          <button
            type="button"
            className="download-row-main"
            disabled={!selecting && d.state !== "done"}
            aria-pressed={selecting ? picked : undefined}
            onClick={() => (selection ? selection.set([d.id], !picked) : play(d))}
          >
            <span className={poster ? "download-title-poster" : "download-row-still"}>
              {art ? <Img src={art} alt="" /> : <StillPlaceholder />}
              {d.state === "done" && (
                <span className="download-row-play">
                  <Play size={16} fill="currentColor" />
                </span>
              )}
              {d.state !== "done" && downloadFraction(d) != null && (
                <span className="progress-track">
                  <span className="progress-fill" style={{ transform: `scaleX(${downloadFraction(d)})` }} />
                </span>
              )}
            </span>
            <span className="download-row-text">
              {showTitle && series && <span className="t-caption faint">{d.name}</span>}
              <span className="t-headline">{name}</span>
              <span className="t-caption faint tabular download-row-line">
                {watched && (
                  <span className="download-row-watched">
                    <Watched size={14} aria-hidden /> Watched ·{" "}
                  </span>
                )}
                {auto && <span className="download-row-auto">Downloaded automatically · </span>}
                {poster ? ["Movie", downloadLine(d)].join(" · ") : downloadLine(d)}
              </span>
              {d.state === "failed" && d.error && <span className="t-caption download-row-error">{d.error}</span>}
            </span>
          </button>
          <DownloadButton item={buttonItem} video={buttonVideo} className={DOWNLOAD_ROW_ACTION_CLASS} size={18} />
        </div>
      </div>
    </li>
  );
});
