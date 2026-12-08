import "../styles/screens.css";
import "./downloadsInsights.css";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, Pause, Play, Reset } from "../components/icons";
import { Img } from "../components/Img";
import {
  activeHeading, DownloadBulkDelete, downloadFilterLabel, DownloadSelectBox, DownloadsSelectionBar, groupFacts,
  OverallProgressBar, seasonName, SharedDownloadRow, useDownloadsModel, useFolderAction,
  type DownloadSelection,
} from "../components/shared/downloads";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { EmptyScene } from "../components/ui/EmptyScene";
import { Tip } from "../components/ui/Tooltip";
import { formatBytes } from "../lib/format";
import { useT, type TranslateFn } from "../lib/i18n";
import {
  cancelAllBatches, DOWNLOAD_FILTERS, folderChoice, pauseDownload, pickDownloadFolder,
  removeDownloads, resumeDownload, setDownloadFolder, useAllLeaving,
  type Download as DownloadRecord, type DownloadTitle,
} from "../lib/library";
import {
  computeStorageBreakdown, DOWNLOAD_SORT_MODES, readDownloadSort, reclaimableWatched,
  saveDownloadSort, sortDownloadTitles, summarizeActiveDownloads,
  type DownloadSortMode, type StorageBreakdown, type StorageSegment,
} from "../lib/library/downloadInsights";
import { useNavigation } from "../lib/router";
import { IconBack } from "../phone/icons";
import { BarActions } from "./Bar";
import type { Chrome } from "./Nav";

/** Desk Downloads: single-header downloads page with storage breakdown, sorting, bulk queue controls, and flat title/episode rows. */
export const DeskDownloads = memo(function DeskDownloads({ onBack, chrome }: { onBack: () => void; chrome: Chrome }) {
  const t = useT();
  const { tab } = useNavigation();
  const dl = useDownloadsModel();
  const folder = useFolderAction();
  const canPickFolder = folderChoice() === "dialog" && !!dl.storage;
  const hasShows = dl.all.some((d) => d.type === "series");
  const hasMovies = dl.all.some((d) => d.type !== "series");
  const showFilters = dl.all.length > 0 && ((hasShows && hasMovies) || dl.active.length > 0 || dl.view.filter !== "all");

  const [sort, setSort] = useState<DownloadSortMode>(() => readDownloadSort());
  const handleSort = useCallback((next: DownloadSortMode) => {
    setSort(next);
    saveDownloadSort(next);
  }, []);

  const [focusedKey, setFocusedKey] = useState<string | null>(null);
  const [pendingScrollKey, setPendingScrollKey] = useState<string | null>(null);
  const groupRefs = useRef(new Map<string, HTMLElement>());
  const registerGroup = useCallback((key: string, el: HTMLElement | null) => {
    if (el) groupRefs.current.set(key, el);
    else groupRefs.current.delete(key);
  }, []);

  const breakdown = useMemo(() => computeStorageBreakdown(dl.done), [dl.done]);
  // One title fills the whole bar and says nothing the summary line doesn't, so the breakdown waits for a second.
  const showBreakdown = breakdown.totalBytes > 0 && dl.finished.length > 0 && breakdown.segments.length > 1;
  const reclaim = useMemo(() => reclaimableWatched(dl.done, dl.watched), [dl.done, dl.watched]);
  const sortedTitles = useMemo(() => sortDownloadTitles(dl.shownTitles, sort), [dl.shownTitles, sort]);
  const showSort = sortedTitles.length >= 2;
  const showToolbar = showFilters || showSort;

  const reclaimLabel = reclaim.bytes > 0
    ? t("library.dl.clearWatchedWithSize", { count: reclaim.count, size: formatBytes(reclaim.bytes) })
    : t("library.dl.clearWatched", { count: reclaim.count });
  const reclaimConfirmLabel = reclaim.bytes > 0 ? t("library.dl.freeSize", { size: formatBytes(reclaim.bytes) }) : t("library.dl.confirmDelete");
  const deskSortLabel = (mode: DownloadSortMode) =>
    mode === "largest" ? t("library.dl.deskSortLargest") : mode === "alpha" ? t("library.dl.deskSortAlpha") : t("library.dl.deskSortRecent");

  const handleFocusTitle = useCallback(
    (key: string) => {
      const target = dl.finished.find((t) => t.key === key);
      if (!target) {
        if (dl.view.filter !== "all") dl.update({ filter: "all" });
        return;
      }
      const isVisible = sortedTitles.some((t) => t.key === key);
      const isSeries = target.type === "series";
      const isOpen = dl.view.open.includes(key);

      if (focusedKey === key && isVisible && (!isSeries || isOpen)) {
        setFocusedKey(null);
        return;
      }

      const patch: Partial<typeof dl.view> = {};
      if (!isVisible && dl.view.filter !== "all") patch.filter = "all";
      if (isSeries && !isOpen) patch.open = [...dl.view.open, key];
      if (patch.filter !== undefined || patch.open !== undefined) dl.update(patch);

      setFocusedKey(key);
      setPendingScrollKey(key);
    },
    [dl, focusedKey, sortedTitles],
  );

  useEffect(() => {
    if (!focusedKey) return;
    if (!dl.finished.some((t) => t.key === focusedKey)) setFocusedKey(null);
  }, [dl.finished, focusedKey]);

  useEffect(() => {
    if (!pendingScrollKey) return;
    const el = groupRefs.current.get(pendingScrollKey);
    if (!el) return;
    el.scrollIntoView?.({ behavior: "smooth", block: "nearest" });
    setPendingScrollKey(null);
  }, [pendingScrollKey, sortedTitles]);

  return (
    <div className="dk-page dk-dl-page" data-selecting={dl.selected ? "" : undefined}>
      <header className="dk-bar dk-pagebar" data-tauri-drag-region>
        <div className="dk-bar-lead" data-tauri-drag-region>
          <Tip content={t("common.back")} shortcut="Esc" side="bottom">
            <button type="button" className="dk-round dk-back" aria-label={t("common.back")} onClick={onBack}><IconBack size={22} stroke={2.2} /></button>
          </Tip>
          <h1 className="dk-bar-title">{t("library.downloads")}</h1>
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
                  <button type="button" className="dk-dl-link" disabled={folder.busy} onClick={() => folder.run(pickDownloadFolder)}>{t("library.dl.folderChangeDesk")}</button>
                  {dl.storage.custom && <button type="button" className="dk-dl-link" disabled={folder.busy} onClick={() => folder.run(() => setDownloadFolder(null))}>{t("common.reset")}</button>}
                </p>
              )}
              {folder.error && <p className="dk-dl-error">{folder.error}</p>}
            </div>

            {dl.all.length > 0 && (
              <div className="dk-dl-top-actions">
                {!dl.selected && reclaim.count > 0 && (
                  <QuietBulkDelete
                    ids={reclaim.ids}
                    label={reclaimLabel}
                    confirmLabel={reclaimConfirmLabel}
                    extraClassName="dk-dl-reclaim"
                  />
                )}
                <button type="button" className="dk-dl-pill" data-active={dl.selected ? "" : undefined} aria-pressed={!!dl.selected} onClick={() => dl.setSelected(dl.selected ? null : new Set())}>
                  {dl.selected ? t("common.done") : t("library.select.button")}
                </button>
              </div>
            )}

            {showBreakdown && (
              <StorageBreakdownCard
                breakdown={breakdown}
                focusedKey={focusedKey}
                onSelect={handleFocusTitle}
              />
            )}
          </div>

          {showToolbar && (
            <div className="dk-dl-toolbar">
              {showFilters && (
                <div className="dk-dl-filters" role="tablist" aria-label={t("library.dl.filterAria")}>
                  {DOWNLOAD_FILTERS.map((f) => (
                    <button key={f.value} type="button" role="tab" aria-selected={dl.view.filter === f.value} className="dk-chip" onClick={() => dl.update({ filter: f.value })}>
                      {downloadFilterLabel(t, f.value)}
                    </button>
                  ))}
                </div>
              )}

              {showSort && (
                <div className="dk-dl-sort" role="group" aria-label={t("library.dl.sortAria")}>
                  {DOWNLOAD_SORT_MODES.map((opt) => (
                    <button
                      key={opt.value}
                      type="button"
                      className="dk-dl-sort-btn"
                      data-active={sort === opt.value ? "" : undefined}
                      aria-pressed={sort === opt.value}
                      onClick={() => handleSort(opt.value)}
                    >
                      {deskSortLabel(opt.value)}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          {dl.data && dl.all.length === 0 && (
            <EmptyScene art="box" title={t("library.dl.emptyTitle")} action={{ label: t("library.findSomethingToWatch"), onClick: () => tab({ name: "home" }) }}>
              {t("library.dl.emptyBodyDesk")}
            </EmptyScene>
          )}

          {dl.shownActive.length > 0 && <ActiveBlock list={dl.shownActive} selection={dl.selection} />}
          {sortedTitles.length > 0 && (
            <div className="dk-dl-list">
              {sortedTitles.map((title) => (
                <DeskTitleGroup
                  key={title.key}
                  title={title}
                  watched={dl.watched}
                  open={dl.view.open.includes(title.key)}
                  focused={focusedKey === title.key}
                  onToggle={dl.toggleOpen}
                  onMountRef={registerGroup}
                  selection={dl.selection}
                />
              ))}
            </div>
          )}
          {dl.all.length > 0 && !dl.shownActive.length && !sortedTitles.length && (
            <div className="dk-dl-empty"><p>{dl.view.filter === "active" ? t("library.dl.emptyActiveDesk") : t("library.dl.emptyCategoryDesk")}</p></div>
          )}
        </div>
      </div>

      <DownloadsSelectionBar
        selectBar={dl.selectBar} shownIds={dl.shownIds} setSelected={dl.setSelected}
        className="dk-dl-selectbar" countClass="dk-dl-selectbar-count tabular" selectAllLabels={[t("library.dl.selectAllLower"), t("library.dl.deselectAllLower")]}
        renderSelectAll={(label, onClick, disabled) => <button type="button" className="dk-dl-pill" disabled={disabled} onClick={onClick}>{label}</button>}
        renderDelete={(ids, disabled, onDone) => <QuietBulkDelete ids={ids} label={t("common.delete")} disabled={disabled} onDone={onDone} />}
      />
    </div>
  );
});

function segmentTooltip(seg: StorageSegment, t: TranslateFn): string {
  const pct = seg.share > 0 && seg.share < 0.005 ? t("library.dl.storageLessThanOne") : `${Math.round(seg.share * 100)}%`;
  const name = seg.isOther ? t("library.dl.storageOtherName") : seg.name;
  const detail = seg.isOther
    ? `${t("library.itemCount", { count: seg.titleCount })} · ${t("library.dl.itemCount", { count: seg.count })}`
    : seg.type === "series"
      ? t("library.dl.episodeCount", { count: seg.count })
      : seg.count === 1
        ? t("media.movie")
        : t("library.dl.fileCount", { count: seg.count });
  return `${name} · ${detail} · ${formatBytes(seg.bytes)} (${pct})`;
}

const StorageBreakdownCard = memo(function StorageBreakdownCard({
  breakdown,
  focusedKey,
  onSelect,
}: {
  breakdown: StorageBreakdown;
  focusedKey: string | null;
  onSelect: (key: string) => void;
}) {
  const t = useT();
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);
  const activeKey = hoveredKey ?? focusedKey;

  return (
    <section className="dk-dl-storage" aria-label={t("library.dl.storageBreakdownAria")}>
      <div className="dk-dl-storage-bar" role="group" aria-label={t("library.dl.storageByTitleAria")}>
        {breakdown.segments.map((seg, rank) => {
          const tip = segmentTooltip(seg, t);
          const dim = activeKey !== null && activeKey !== seg.key;
          if (seg.isOther) {
            return (
              <Tip key={seg.key} content={tip} side="top" delay={120}>
                <span
                  className="dk-dl-storage-seg"
                  data-other=""
                  data-rank={rank}
                  data-dim={dim ? "true" : undefined}
                  style={{ flexGrow: seg.bytes, flexBasis: 0 }}
                  role="img"
                  aria-label={tip}
                  onMouseEnter={() => setHoveredKey(seg.key)}
                  onMouseLeave={() => setHoveredKey(null)}
                />
              </Tip>
            );
          }
          return (
            <Tip key={seg.key} content={tip} side="top" delay={120}>
              <button
                type="button"
                className="dk-dl-storage-seg"
                data-rank={rank}
                data-key={seg.key}
                data-dim={dim ? "true" : undefined}
                style={{ flexGrow: seg.bytes, flexBasis: 0 }}
                aria-label={tip}
                onMouseEnter={() => setHoveredKey(seg.key)}
                onMouseLeave={() => setHoveredKey(null)}
                onFocus={() => setHoveredKey(seg.key)}
                onBlur={() => setHoveredKey(null)}
                onClick={() => onSelect(seg.key)}
              />
            </Tip>
          );
        })}
      </div>

      <div className="dk-dl-storage-legend">
        {breakdown.segments.map((seg, rank) => {
          const dim = activeKey !== null && activeKey !== seg.key;
          if (seg.isOther) {
            return (
              <Tip key={seg.key} content={segmentTooltip(seg, t)} side="top" delay={120}>
                <span
                  className="dk-dl-legend-pill dk-dl-legend-other"
                  data-other=""
                  data-rank={rank}
                  data-dim={dim ? "true" : undefined}
                  onMouseEnter={() => setHoveredKey(seg.key)}
                  onMouseLeave={() => setHoveredKey(null)}
                >
                  <span className="dk-dl-legend-dot" aria-hidden />
                  <span className="dk-dl-legend-name">{t("library.dl.storageOther", { count: seg.titleCount })}</span>
                  <span className="dk-dl-legend-size tabular">{formatBytes(seg.bytes)}</span>
                </span>
              </Tip>
            );
          }
          return (
            <button
              key={seg.key}
              type="button"
              className="dk-dl-legend-pill"
              data-rank={rank}
              data-key={seg.key}
              data-active={focusedKey === seg.key ? "" : undefined}
              data-dim={dim ? "true" : undefined}
              aria-pressed={focusedKey === seg.key}
              onMouseEnter={() => setHoveredKey(seg.key)}
              onMouseLeave={() => setHoveredKey(null)}
              onFocus={() => setHoveredKey(seg.key)}
              onBlur={() => setHoveredKey(null)}
              onClick={() => onSelect(seg.key)}
            >
              <span className="dk-dl-legend-dot" aria-hidden />
              <span className="dk-dl-legend-name">{seg.name}</span>
              <span className="dk-dl-legend-size tabular">{formatBytes(seg.bytes)}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
});

const ActiveBlock = memo(function ActiveBlock({ list, selection }: { list: DownloadRecord[]; selection: DownloadSelection }) {
  const t = useT();
  const summary = useMemo(() => summarizeActiveDownloads(list), [list]);
  const [busy, setBusy] = useState(false);

  const runBulk = useCallback((ids: string[], action: (id: string) => Promise<unknown>) => {
    if (!ids.length) return;
    setBusy(true);
    void Promise.allSettled(ids.map((id) => action(id))).finally(() => setBusy(false));
  }, []);

  return (
    <section className="dk-dl-section" aria-label={t("library.dl.inProgressAria")}>
      <div className="dk-dl-section-head">
        <h2>{activeHeading(list, t)}</h2>
        <OverallProgressBar list={list} className="dk-dl-overall" italic />
        {summary.remainingBytes > 0 && <span className="dk-dl-remaining tabular">{t("library.dl.remainingBytesLeft", { size: formatBytes(summary.remainingBytes) })}</span>}
        {!selection && (
          <div className="dk-dl-queue-actions">
            {summary.downloading > 0 && (
              <button type="button" className="dk-dl-queue-btn" disabled={busy} onClick={() => runBulk(summary.downloadingIds, pauseDownload)}>
                <Pause size={13} />
                <span>{t("library.dl.pauseAll")}</span>
              </button>
            )}
            {summary.paused > 0 && (
              <button type="button" className="dk-dl-queue-btn" disabled={busy} onClick={() => runBulk(summary.pausedIds, resumeDownload)}>
                <Play size={13} />
                <span>{t("library.dl.resumeAll")}</span>
              </button>
            )}
            {summary.failed > 0 && (
              <button type="button" className="dk-dl-queue-btn dk-dl-queue-retry tabular" disabled={busy} onClick={() => runBulk(summary.failedIds, resumeDownload)}>
                <Reset size={13} />
                <span>{t("library.dl.retryFailedCount", { count: summary.failed })}</span>
              </button>
            )}
            <button type="button" className="dk-dl-link dk-dl-stop-all" disabled={busy} onClick={() => { cancelAllBatches(); void removeDownloads(list.map((d) => d.id)); }}>
              {t("library.dl.stopAll")}
            </button>
          </div>
        )}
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
  focused,
  onToggle,
  onMountRef,
  selection,
}: {
  title: DownloadTitle;
  watched: Set<string>;
  open: boolean;
  focused: boolean;
  onToggle: (key: string) => void;
  onMountRef: (key: string, el: HTMLElement | null) => void;
  selection: DownloadSelection;
}) {
  const t = useT();
  const ids = useMemo(() => title.items.map((d) => d.id), [title.items]);
  const allLeaving = useAllLeaving(ids);

  if (title.type !== "series") {
    return (
      <section
        ref={(el) => onMountRef(title.key, el)}
        className="dk-dl-group"
        data-title-key={title.key}
        data-focused={focused || undefined}
        data-leaving={allLeaving || undefined}
      >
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
    <section
      ref={(el) => onMountRef(title.key, el)}
      className="dk-dl-group dk-dl-show"
      data-title-key={title.key}
      data-open={isOpen || undefined}
      data-focused={focused || undefined}
      data-leaving={allLeaving || undefined}
    >
      <div className="dk-dl-show-head">
        {selection && <DownloadSelectBox className="dk-dl-check" ids={ids} selection={selection} label={t("library.dl.selectAllEpisodesDesk", { name: title.name })} />}
        <button type="button" className="dk-dl-show-toggle" aria-expanded={isOpen} aria-controls={bodyId} onClick={() => onToggle(title.key)}>
          <span className="dk-dl-poster">{title.poster ? <Img src={title.poster} alt="" loading="lazy" decoding="async" /> : <StillPlaceholder />}</span>
          <span className="dk-dl-show-info">
            <span className="dk-dl-show-name">{title.name}</span>
            <span className="dk-dl-show-sub tabular">{groupFacts(title.items.length, title.bytes, title.unwatched, t)}</span>
          </span>
          <ChevronDown size={18} className="dk-dl-chevron" />
        </button>
        {!selection && <QuietBulkDelete ids={ids} label={t("library.dl.deleteTitle", { name: title.name })} iconOnly />}
      </div>
      <div id={bodyId} className="dk-dl-show-body" data-open={isOpen || undefined} inert={!isOpen || undefined}>
        <div className="dk-dl-show-inner">
          {isOpen &&
            (title.seasons.length > 1 ? (
              title.seasons.map((s) => (
                <div key={s.key} className="dk-dl-season">
                  <p className="dk-dl-season-label tabular">{seasonName(s.season, t)} <span>· {t("library.dl.episodeCount", { count: s.items.length })} · {formatBytes(s.bytes)}</span></p>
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

function QuietBulkDelete({
  ids,
  label,
  confirmLabel,
  extraClassName,
  disabled = false,
  iconOnly = false,
  onDone,
}: {
  ids: string[];
  label: string;
  confirmLabel?: string;
  extraClassName?: string;
  disabled?: boolean;
  iconOnly?: boolean;
  onDone?: () => void;
}) {
  const t = useT();
  return (
    <DownloadBulkDelete
      ids={ids} label={label} confirmLabel={confirmLabel ?? t("library.dl.confirmDelete")}
      className={[iconOnly ? "dk-dl-action dk-dl-trash" : "dk-dl-pill dk-dl-danger", extraClassName].filter(Boolean).join(" ")}
      iconOnly={iconOnly} disabled={disabled} tip onDone={onDone}
    />
  );
}
