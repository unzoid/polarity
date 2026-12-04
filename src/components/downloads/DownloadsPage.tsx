import { memo, useMemo, useState, type ReactNode } from "react";
import { DOWNLOAD_FILTERS, DOWNLOAD_SORTS, SEARCH_FROM, useAllLeaving, watchedIds, type DownloadSeason, type DownloadTitle } from "../../lib/library";
import { useNavigation } from "../../lib/router";
import { useFormFactor } from "../../lib/ui";
import { useTvMode } from "../../tv/tvMode";
import { Dropdown } from "../Dropdown";
import { ChevronDown, Download } from "../icons";
import { Img } from "../Img";
import { Segmented } from "../Segmented";
import {
  activeHeading, DownloadBulkDelete, downloadLine, DownloadSelectBox, DownloadsSelectionBar,
  groupFacts, OverallProgressBar, seasonName, SharedDownloadRow, useDownloadsModel, type DownloadSelection,
} from "../shared/downloads";
import { StillPlaceholder } from "../StillPlaceholder";
import { Button, buttonClass } from "../ui/Button";
import { EmptyScene } from "../ui/EmptyScene";
import { EmptyState } from "../ui/EmptyState";
import { SearchField } from "../ui/SearchField";
import { AutoDownloadsNote, DownloadFolder } from "./DownloadFolder";

const FILTER_OPTIONS = DOWNLOAD_FILTERS.map((f) => ({ id: f.value, label: f.label }));

export { downloadLine };

/** Library → Downloads (#15): storage summary, in-progress section, and collapsible title/season rows. */
export function DownloadsPage() {
  const { tab } = useNavigation();
  const phone = useFormFactor().form === "phone";
  const tv = useTvMode();
  const [query, setQuery] = useState("");
  const activeQuery = tv ? "" : query;
  const dl = useDownloadsModel({ forceFilter: phone ? "all" : undefined, query: activeQuery });

  const openSet = useMemo(() => new Set(dl.view.open), [dl.view.open]);

  if (dl.data?.length === 0) {
    return (
      <EmptyScene art="box" title="No downloads yet" action={{ label: "Find Something to Watch", onClick: () => tab({ name: "home" }) }}>
        Download a movie or an episode with <Download size={15} className="inline-icon" /> on its page to watch it without a connection.
      </EmptyScene>
    );
  }
  if (!dl.data) return null;

  const sortLabel = DOWNLOAD_SORTS.find((s) => s.value === dl.view.sort)?.label ?? "Recently Downloaded";
  return (
    <div className="downloads" data-selecting={dl.selected ? "" : undefined}>
      <div className="downloads-summary">
        <p className="t-headline tabular">{dl.summaryLine}</p>
        <DownloadFolder storage={dl.storage} />
        <AutoDownloadsNote />
      </div>

      <div className="downloads-toolbar" data-nav-row data-nav-group>
        {!phone && <Segmented label="Show" options={FILTER_OPTIONS} value={dl.view.filter} onChange={(filter) => dl.update({ filter })} />}
        {!tv && dl.finished.length + new Set(dl.active.map((d) => d.metaId)).size > SEARCH_FROM && (
          <SearchField look="pill" label="Search downloads" placeholder="Search" value={query} onChange={setQuery} className="downloads-search" />
        )}
        {tv ? (
          <Button className="downloads-sort-cycle" aria-label={`Sort by: ${sortLabel}`} onClick={() => dl.update({ sort: DOWNLOAD_SORTS[(DOWNLOAD_SORTS.findIndex((s) => s.value === dl.view.sort) + 1) % DOWNLOAD_SORTS.length].value })}>
            Sort: {sortLabel}
          </Button>
        ) : (
          <Dropdown label="Sort by" value={dl.view.sort} onChange={(sort) => dl.update({ sort })} options={DOWNLOAD_SORTS} />
        )}
        <span className="downloads-toolbar-gap" />
        {!dl.selected && dl.allWatched.length > 0 && <BulkDelete ids={dl.allWatched} label={`Delete All Watched (${dl.allWatched.length})`} />}
        <Button variant={dl.selected ? "primary" : "plain"} className="downloads-select" onClick={() => dl.setSelected(dl.selected ? null : new Set())} aria-pressed={!!dl.selected}>
          {dl.selected ? "Done" : "Select"}
        </Button>
      </div>

      {dl.shownActive.length > 0 && (
        <section className="downloads-active" aria-label="In progress">
          <div className="downloads-active-head">
            <h2 className="downloads-heading t-title3">{activeHeading(dl.shownActive)}</h2>
            <OverallProgressBar list={dl.shownActive} className="downloads-active-bar" />
          </div>
          <ul className="download-rows downloads-panel">
            {dl.shownActive.map((d) => <SharedDownloadRow key={d.id} variant="classic" d={d} series={d.type === "series"} watched={false} selection={dl.selection} showTitle />)}
          </ul>
        </section>
      )}

      {dl.shownTitles.length > 0 && (
        <section className="downloads-library" aria-label="Downloaded">
          {dl.shownActive.length > 0 && <h2 className="downloads-heading t-title3">Downloaded</h2>}
          <div className="downloads-panel">
            {dl.shownTitles.map((t) => {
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
                  watched={dl.watched}
                  isOpen={titleOpen}
                  openSeasons={openSeasons}
                  onToggle={dl.toggleOpen}
                  selection={dl.selection}
                />
              );
            })}
          </div>
        </section>
      )}
      {!dl.shownActive.length && !dl.shownTitles.length && (
        <EmptyState>{dl.view.filter === "active" && !activeQuery ? "Nothing is downloading." : "No downloads match."}</EmptyState>
      )}

      <DownloadsSelectionBar
        selectBar={dl.selectBar} shownIds={dl.shownIds} setSelected={dl.setSelected}
        className="downloads-selectbar" countClass="downloads-selectbar-count t-callout tabular"
        selectAllLabels={["Select All", "Select None"]} navRow
        renderSelectAll={(label, onClick, disabled) => <Button disabled={disabled} onClick={onClick}>{label}</Button>}
        renderDelete={(ids, disabled, onDone) => <BulkDelete ids={ids} label="Delete" disabled={disabled} onDone={onDone} />}
      />
    </div>
  );
}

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
  selection: DownloadSelection;
}) {
  const ids = useMemo(() => title.items.map((d) => d.id), [title.items]);
  const allLeaving = useAllLeaving(ids);
  const openSeasonSet = useMemo(() => (openSeasons ? new Set(openSeasons.split("|")) : null), [openSeasons]);
  if (title.type !== "series") {
    return (
      <section className="download-group download-title" data-leaving={allLeaving || undefined}>
        <div className="download-group-fold">
          <ul className="download-rows">
            {title.items.map((d) => <SharedDownloadRow key={d.id} variant="classic" d={d} series={false} watched={watched.has(d.id)} selection={selection} movie />)}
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
          {selection && <DownloadSelectBox className="download-check" ids={ids} selection={selection} label={`Select every episode of ${title.name}`} />}
          <button className="download-title-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(title.key)}>
            <span className="download-title-poster">{title.poster ? <Img src={title.poster} alt="" /> : <StillPlaceholder />}</span>
            <span className="download-row-text">
              <span className="t-headline">{title.name}</span>
              <span className="t-caption faint tabular">{groupFacts(title.items.length, title.bytes, title.unwatched)}</span>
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
            <ul className="download-rows">{title.items.map((d) => <SharedDownloadRow key={d.id} variant="classic" d={d} series watched={watched.has(d.id)} selection={selection} />)}</ul>
          )}
        </Fold>
      </div>
    </section>
  );
});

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
  selection: DownloadSelection;
}) {
  const ids = useMemo(() => season.items.map((d) => d.id), [season.items]);
  const allLeaving = useAllLeaving(ids);
  const bodyId = `download-season-${season.key}`;
  const watchedHere = watchedIds(season.items, watched);
  return (
    <div className="download-group download-season" data-open={isOpen || undefined} data-leaving={allLeaving || undefined}>
      <div className="download-group-fold">
        <div className="download-season-head" data-nav-row>
          {selection && <DownloadSelectBox className="download-check" ids={ids} selection={selection} label={`Select every episode of ${seasonName(season.season)}`} />}
          <button className="download-season-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(season.key)}>
            <ChevronDown size={16} className="download-title-chevron" />
            <span className="t-callout">{seasonName(season.season)}</span>
            <span className="t-caption faint tabular">{groupFacts(season.items.length, season.bytes, season.unwatched)}</span>
          </button>
          {watchedHere.length > 0 && <BulkDelete ids={watchedHere} label={`Delete Watched (${watchedHere.length})`} small />}
          <BulkDelete ids={ids} label="Delete Season" small />
        </div>
        <Fold open={isOpen} id={bodyId}>
          <ul className="download-rows">{season.items.map((d) => <SharedDownloadRow key={d.id} variant="classic" d={d} series watched={watched.has(d.id)} selection={selection} />)}</ul>
        </Fold>
      </div>
    </div>
  );
});

function Fold({ open, id, children }: { open: boolean; id: string; children: ReactNode }) {
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);
  return (
    <div className="download-fold" id={id} data-open={open || undefined} inert={!open} onTransitionEnd={(e) => { if (!open && e.target === e.currentTarget) setMounted(false); }}>
      <div className="download-fold-inner">{mounted && children}</div>
    </div>
  );
}

const BulkDelete = ({ ids, label, small = false, disabled = false, onDone }: { ids: string[]; label: string; small?: boolean; disabled?: boolean; onDone?: () => void }) => (
  <DownloadBulkDelete
    ids={ids} label={label} confirmLabel="Click Again to Delete"
    className={buttonClass("plain", false, `confirm-delete downloads-bulk${small ? " downloads-bulk-sm" : ""}`)}
    iconSize={small ? 15 : 17} disabled={disabled} onDone={onDone}
  />
);
