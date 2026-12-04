import "../styles/screens.css";
import { memo, useMemo } from "react";
import { ChevronDown } from "../components/icons";
import { Img } from "../components/Img";
import {
  activeHeading, DownloadBulkDelete, DownloadSelectBox, DownloadsSelectionBar, groupFacts,
  OverallProgressBar, plural, seasonName, SharedDownloadRow, useDownloadsModel, useFolderAction,
  type DownloadSelection,
} from "../components/shared/downloads";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { EmptyScene } from "../components/ui/EmptyScene";
import { Tip } from "../components/ui/Tooltip";
import { formatBytes } from "../lib/format";
import { cancelAllBatches, DOWNLOAD_FILTERS, folderChoice, pickDownloadFolder, removeDownloads, setDownloadFolder, useAllLeaving, type Download as DownloadRecord, type DownloadTitle } from "../lib/library";
import { useNavigation } from "../lib/router";
import { IconBack } from "../phone/icons";
import { BarActions } from "./Bar";
import type { Chrome } from "./Nav";

/** Desk Downloads: single-header dark downloads page with filter pills and flat title/episode rows. */
export const DeskDownloads = memo(function DeskDownloads({ onBack, chrome }: { onBack: () => void; chrome: Chrome }) {
  const { tab } = useNavigation();
  const dl = useDownloadsModel();
  const folder = useFolderAction();
  const canPickFolder = folderChoice() === "dialog" && !!dl.storage;
  const hasShows = dl.all.some((d) => d.type === "series");
  const hasMovies = dl.all.some((d) => d.type !== "series");
  const showFilters = dl.all.length > 0 && ((hasShows && hasMovies) || dl.active.length > 0 || dl.view.filter !== "all");

  return (
    <div className="dk-page dk-dl-page" data-selecting={dl.selected ? "" : undefined}>
      <header className="dk-bar dk-pagebar" data-tauri-drag-region>
        <div className="dk-bar-lead" data-tauri-drag-region>
          <Tip content="Back" shortcut="Esc" side="bottom">
            <button type="button" className="dk-round dk-back" aria-label="Back" onClick={onBack}><IconBack size={22} stroke={2.2} /></button>
          </Tip>
          <h1 className="dk-bar-title">Downloads</h1>
        </div>
        {chrome === "tabs" && <BarActions />}
      </header>

      <div className="dk-scroll">
        <div className="dk-dl-body">
          <div className="dk-dl-top">
            <div className="dk-dl-meta">
              {dl.summaryLine && <p className="dk-dl-summary tabular">{dl.summaryLine}</p>}
              {canPickFolder && dl.storage && (
                <p className="dk-dl-folder" title={dl.storage.dir}>
                  <span className="dk-dl-folder-path">{dl.storage.dir}</span>
                  <button type="button" className="dk-dl-link" disabled={folder.busy} onClick={() => folder.run(pickDownloadFolder)}>Change folder</button>
                  {dl.storage.custom && <button type="button" className="dk-dl-link" disabled={folder.busy} onClick={() => folder.run(() => setDownloadFolder(null))}>Reset</button>}
                </p>
              )}
              {folder.error && <p className="dk-dl-error">{folder.error}</p>}
            </div>

            {dl.all.length > 0 && (
              <div className="dk-dl-top-actions">
                {!dl.selected && dl.allWatched.length > 0 && <QuietBulkDelete ids={dl.allWatched} label={`Clear watched (${dl.allWatched.length})`} />}
                <button type="button" className="dk-dl-pill" data-active={dl.selected ? "" : undefined} aria-pressed={!!dl.selected} onClick={() => dl.setSelected(dl.selected ? null : new Set())}>
                  {dl.selected ? "Done" : "Select"}
                </button>
              </div>
            )}
          </div>

          {showFilters && (
            <div className="dk-dl-filters" role="tablist" aria-label="Filter downloads">
              {DOWNLOAD_FILTERS.map((f) => (
                <button key={f.value} type="button" role="tab" aria-selected={dl.view.filter === f.value} className="dk-chip" onClick={() => dl.update({ filter: f.value })}>
                  {f.label}
                </button>
              ))}
            </div>
          )}

          {dl.data && dl.all.length === 0 && (
            <EmptyScene art="box" title="No downloads yet" action={{ label: "Find Something to Watch", onClick: () => tab({ name: "home" }) }}>
              Download movies or episodes from any title page to watch them offline.
            </EmptyScene>
          )}

          {dl.shownActive.length > 0 && <ActiveBlock list={dl.shownActive} selection={dl.selection} />}
          {dl.shownTitles.length > 0 && (
            <div className="dk-dl-list">
              {dl.shownTitles.map((t) => (
                <DeskTitleGroup
                  key={t.key}
                  title={t}
                  watched={dl.watched}
                  open={dl.view.open.includes(t.key)}
                  onToggle={dl.toggleOpen}
                  selection={dl.selection}
                />
              ))}
            </div>
          )}
          {dl.all.length > 0 && !dl.shownActive.length && !dl.shownTitles.length && (
            <div className="dk-dl-empty"><p>{dl.view.filter === "active" ? "Nothing is downloading right now." : "No downloads in this category."}</p></div>
          )}
        </div>
      </div>

      <DownloadsSelectionBar
        selectBar={dl.selectBar} shownIds={dl.shownIds} setSelected={dl.setSelected}
        className="dk-dl-selectbar" countClass="dk-dl-selectbar-count tabular" selectAllLabels={["Select all", "Deselect all"]}
        renderSelectAll={(label, onClick, disabled) => <button type="button" className="dk-dl-pill" disabled={disabled} onClick={onClick}>{label}</button>}
        renderDelete={(ids, disabled, onDone) => <QuietBulkDelete ids={ids} label="Delete" disabled={disabled} onDone={onDone} />}
      />
    </div>
  );
});

const ActiveBlock = memo(function ActiveBlock({ list, selection }: { list: DownloadRecord[]; selection: DownloadSelection }) {
  return (
    <section className="dk-dl-section" aria-label="In progress">
      <div className="dk-dl-section-head">
        <h2>{activeHeading(list)}</h2>
        <OverallProgressBar list={list} className="dk-dl-overall" italic />
        {!selection && <button type="button" className="dk-dl-link dk-dl-stop-all" onClick={() => { cancelAllBatches(); void removeDownloads(list.map((d) => d.id)); }}>Stop all</button>}
      </div>
      <ul className="dk-dl-rows">
        {list.map((d) => <SharedDownloadRow key={d.id} variant="desk" d={d} series={d.type === "series"} watched={false} selection={selection} showTitle />)}
      </ul>
    </section>
  );
});

const DeskTitleGroup = memo(function DeskTitleGroup({
  title,
  watched,
  open: isOpen,
  onToggle,
  selection,
}: {
  title: DownloadTitle;
  watched: Set<string>;
  open: boolean;
  onToggle: (key: string) => void;
  selection: DownloadSelection;
}) {
  const ids = useMemo(() => title.items.map((d) => d.id), [title.items]);
  const allLeaving = useAllLeaving(ids);

  if (title.type !== "series") {
    return (
      <section className="dk-dl-group" data-leaving={allLeaving || undefined}>
        <ul className="dk-dl-rows">
          {title.items.map((d) => <SharedDownloadRow key={d.id} variant="desk" d={d} series={false} watched={watched.has(d.id)} selection={selection} movie />)}
        </ul>
      </section>
    );
  }

  const bodyId = `dk-dl-title-${title.key}`;
  const renderRows = (items: DownloadRecord[]) => (
    <ul className="dk-dl-rows">
      {items.map((d) => <SharedDownloadRow key={d.id} variant="desk" d={d} series watched={watched.has(d.id)} selection={selection} />)}
    </ul>
  );

  return (
    <section className="dk-dl-group dk-dl-show" data-open={isOpen || undefined} data-leaving={allLeaving || undefined}>
      <div className="dk-dl-show-head">
        {selection && <DownloadSelectBox className="dk-dl-check" ids={ids} selection={selection} label={`Select all episodes of ${title.name}`} />}
        <button type="button" className="dk-dl-show-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(title.key)}>
          <span className="dk-dl-poster">{title.poster ? <Img src={title.poster} alt="" loading="lazy" decoding="async" /> : <StillPlaceholder />}</span>
          <span className="dk-dl-show-info">
            <span className="dk-dl-show-name">{title.name}</span>
            <span className="dk-dl-show-sub tabular">{groupFacts(title.items.length, title.bytes, title.unwatched)}</span>
          </span>
          <ChevronDown size={18} className="dk-dl-chevron" />
        </button>
        {!selection && <QuietBulkDelete ids={ids} label={`Delete ${title.name}`} iconOnly />}
      </div>
      <div id={bodyId} className="dk-dl-show-body" data-open={isOpen || undefined} inert={!isOpen || undefined}>
        <div className="dk-dl-show-inner">
          {isOpen &&
            (title.seasons.length > 1 ? (
              title.seasons.map((s) => (
                <div key={s.key} className="dk-dl-season">
                  <p className="dk-dl-season-label tabular">{seasonName(s.season)} <span>· {plural(s.items.length, "episode")} · {formatBytes(s.bytes)}</span></p>
                  {renderRows(s.items)}
                </div>
              ))
            ) : (
              renderRows(title.items)
            ))}
        </div>
      </div>
    </section>
  );
});

const QuietBulkDelete = ({ ids, label, disabled = false, iconOnly = false, onDone }: { ids: string[]; label: string; disabled?: boolean; iconOnly?: boolean; onDone?: () => void }) => (
  <DownloadBulkDelete
    ids={ids} label={label} confirmLabel="Confirm delete"
    className={iconOnly ? "dk-dl-action dk-dl-trash" : "dk-dl-pill dk-dl-danger"}
    iconOnly={iconOnly} disabled={disabled} tip onDone={onDone}
  />
);
