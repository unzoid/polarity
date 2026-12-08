import { memo, useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { errorMessage } from "../../lib/errors";
import { episodeCode, formatBytes } from "../../lib/format";
import { t, useT, type TranslateFn } from "../../lib/i18n";
import {
  activeProgress, bytesOnDisk, downloadFraction, downloadsSummary, filterTitles, groupDownloads,
  isActive, keepOpen, localStream, readDownloadsView, removeDownloads, resumeDownload, saveDownloadsView,
  sortTitles, useAutoDownloads, useDownloads, useDownloadsStorage, useLeaving, watchedFraction,
  watchedIds, watchedSet, type Download as DownloadRecord, type DownloadFilter, type DownloadSort, type DownloadsView,
} from "../../lib/library";
import { useProgressOf } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import { usePresence } from "../../lib/ui";
import { IconPlayRing } from "../../phone/icons";
import { TrashLid, useConfirmDelete } from "../ConfirmDeleteButton";
import { DownloadButton } from "../DownloadButton";
import { Play, Watched } from "../icons";
import { Img } from "../Img";
import { StillPlaceholder } from "../StillPlaceholder";
import { buttonClass } from "../ui/Button";
import { Tip } from "../ui/Tooltip";

export type DownloadSelection = { has: (id: string) => boolean; set: (ids: string[], on: boolean) => void } | null;

export function downloadFilterLabel(tr: TranslateFn, filter: DownloadFilter): string {
  if (filter === "movie") return tr("library.dl.filterMovies");
  if (filter === "series") return tr("library.dl.filterShows");
  if (filter === "active") return tr("library.dl.filterActive");
  return tr("library.dl.filterAll");
}

export function downloadSortLabel(tr: TranslateFn, sort: DownloadSort): string {
  if (sort === "title") return tr("library.dl.sortTitle");
  if (sort === "size") return tr("library.dl.sortSize");
  if (sort === "watched") return tr("library.dl.sortWatched");
  return tr("library.dl.sortRecent");
}

export const seasonName = (s: number, tr: TranslateFn = t) => (s === 0 ? tr("media.specials") : tr("media.seasonNumber", { season: s }));
export const groupFacts = (count: number, bytes: number, unwatched: number, tr: TranslateFn = t) =>
  [tr("library.dl.episodeCount", { count }), formatBytes(bytes), unwatched ? tr("library.dl.unwatchedCount", { count: unwatched }) : tr("library.dl.allWatched")].join(" · ");
export const episodeRowName = (d: DownloadRecord, series: boolean, tr: TranslateFn = t) =>
  series && d.episode != null ? `${d.episode}. ${d.episodeTitle ?? tr("media.episodeNumber", { episode: d.episode })}` : d.name;

export const downloadPreview = (tItem: { metaId: string; type: DownloadRecord["type"]; name: string; poster?: string; background?: string; logo?: string }) =>
  ({ id: tItem.metaId, type: tItem.type, name: tItem.name, poster: tItem.poster, background: tItem.background, logo: tItem.logo });

export function downloadStateLine(d: DownloadRecord, tr: TranslateFn = t) {
  const f = downloadFraction(d);
  if (d.state === "failed") return tr("library.dl.failed");
  if (f != null) {
    const percent = Math.round(f * 100);
    return d.state === "paused" ? tr("library.dl.pausedDotPercent", { percent }) : tr("library.dl.downloadingDotPercent", { percent });
  }
  return d.state === "paused" ? tr("library.dl.paused") : tr("library.dl.downloading");
}

export function downloadLine(d: DownloadRecord, includeKind = false, tr: TranslateFn = t) {
  const ep = d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null;
  return [includeKind ? tr("media.movie") : null, ep, d.quality, d.state === "done" ? formatBytes(bytesOnDisk(d)) : downloadStateLine(d, tr)].filter(Boolean).join(" · ");
}

export function downloadsSummaryLine(list: DownloadRecord[], free?: number | null, tr: TranslateFn = t) {
  const { count, bytes } = downloadsSummary(list);
  return [
    count ? tr("library.dl.downloadCount", { count }) : null,
    count ? formatBytes(bytes) : null,
    free != null ? tr("library.dl.freeSpace", { size: formatBytes(free) }) : null,
  ].filter(Boolean).join(" · ");
}

export function activeHeading(list: DownloadRecord[], tr: TranslateFn = t) {
  const moving = list.filter((d) => d.state === "downloading").length;
  return moving ? tr("library.dl.downloadingOf", { moving, total: list.length }) : tr("library.dl.inProgress");
}

export function usePlayDownload() {
  const { navigate } = useNavigation();
  return useCallback((d: DownloadRecord) => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) }), [navigate]);
}

export function useFolderAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = useCallback((fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    fn().catch((e: unknown) => setError(errorMessage(e))).finally(() => setBusy(false));
  }, []);
  return { busy, error, run };
}

export function useDownloadsModel({ forceFilter, query = "", allowActiveFilter = true, withSelection = true }: { forceFilter?: DownloadFilter; query?: string; allowActiveFilter?: boolean; withSelection?: boolean } = {}) {
  const tr = useT();
  const { data } = useDownloads();
  const { data: storage } = useDownloadsStorage();
  const all = useMemo(() => data ?? [], [data]);
  const metaIds = useMemo(() => [...new Set(all.map((d) => d.metaId))], [all]);
  const progress = useProgressOf(metaIds);
  const watched = useMemo(() => watchedSet(progress, watchedFraction()), [progress]);
  const lastWatched = useMemo(() => {
    const m = new Map<string, number>();
    for (const p of progress) m.set(p.metaId, Math.max(m.get(p.metaId) ?? 0, p.updatedAt));
    return m;
  }, [progress]);

  const [stored, setView] = useState<DownloadsView>(readDownloadsView);
  const filter: DownloadFilter = forceFilter ?? (!allowActiveFilter && stored.filter === "active" ? "all" : stored.filter);
  const view = useMemo((): DownloadsView => (filter === stored.filter ? stored : { ...stored, filter }), [stored, filter]);
  const [selected, setSelected] = useState<Set<string> | null>(null);
  const selectBar = usePresence(withSelection ? selected : null, 220);

  const update = useCallback((patch: Partial<DownloadsView>) => {
    setView((v) => { const next = { ...v, ...patch }; saveDownloadsView(next); return next; });
  }, []);

  const toggleOpen = useCallback((key: string) => {
    setView((v) => {
      const next = { ...v, open: v.open.includes(key) ? v.open.filter((k) => k !== key) : [...v.open, key] };
      saveDownloadsView(next);
      return next;
    });
  }, []);

  const selection: DownloadSelection = useMemo(
    () => selected && {
      has: (id: string) => selected.has(id),
      set: (ids: string[], on: boolean) => setSelected((s) => { const n = new Set(s); for (const id of ids) on ? n.add(id) : n.delete(id); return n; }),
    },
    [selected],
  );

  const active = useMemo(() => all.filter(isActive), [all]);
  const done = useMemo(() => all.filter((d) => !isActive(d)), [all]);
  const doneKey = done.map((d) => `${d.id}:${bytesOnDisk(d)}`).join("|");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const finished = useMemo(() => groupDownloads(done, watched, lastWatched), [doneKey, watched, lastWatched]);
  const shownTitles = useMemo(() => (view.filter === "active" ? [] : sortTitles(filterTitles(finished, view.filter, query), view.sort)), [finished, view.filter, view.sort, query]);
  const shownActive = useMemo(
    () => allowActiveFilter
      ? groupDownloads(active, watched, lastWatched).filter((it) => filterTitles([it], view.filter, query).length).flatMap((it) => it.items)
      : active.filter((d) => filter === "all" || d.type === filter),
    [active, watched, lastWatched, view.filter, query, allowActiveFilter, filter],
  );

  const allWatched = useMemo(() => watchedIds(done, watched), [done, watched]);
  const shownIds = useMemo(() => [...shownActive, ...shownTitles.flatMap((it) => it.items)].map((d) => d.id), [shownActive, shownTitles]);

  const live = data !== undefined;
  useEffect(() => {
    if (!live || !withSelection) return;
    const open = keepOpen(view.open, finished);
    if (open.length !== view.open.length) update({ open });
    setSelected((s) => {
      if (!s || s.size === 0) return s;
      const visibleIds = new Set(shownIds);
      let dropped = false;
      for (const id of s) {
        if (!visibleIds.has(id)) {
          dropped = true;
          break;
        }
      }
      if (!dropped) return s;
      const next = new Set<string>();
      for (const id of s) if (visibleIds.has(id)) next.add(id);
      return next;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [all, finished, shownIds, live, withSelection]);

  const summaryLine = useMemo(() => downloadsSummaryLine(all, storage?.free, tr), [all, storage?.free, tr]);
  const play = usePlayDownload();

  return { data, storage, all, watched, view, filter, update, toggleOpen, selected, setSelected, selectBar, selection, active, done, finished, shownTitles, shownActive, allWatched, shownIds, summaryLine, play };
}

export function DownloadSelectBox({ ids, selection, label, className }: { ids: string[]; selection: NonNullable<DownloadSelection>; label: string; className: string }) {
  const picked = ids.filter((id) => selection.has(id)).length;
  return (
    <input
      type="checkbox" className={className} aria-label={label} checked={picked === ids.length && ids.length > 0}
      ref={(el) => { if (el) el.indeterminate = picked > 0 && picked < ids.length; }}
      onChange={(e) => selection.set(ids, e.target.checked)}
    />
  );
}

export function DownloadBulkDelete({
  ids, label, confirmLabel, className, iconSize = 16, iconOnly = false, disabled = false, tip, onDone,
}: {
  ids: string[]; label: string; confirmLabel: string; className: string; iconSize?: number; iconOnly?: boolean; disabled?: boolean; tip?: boolean; onDone?: () => void;
}) {
  const tr = useT();
  const { armed, props } = useConfirmDelete(() => { void removeDownloads(ids).then(onDone); }, label);
  const btn = (
    <button type="button" className={className} disabled={disabled} {...props} aria-label={armed ? tr("library.dl.clickAgainActionAria", { label }) : label}>
      <TrashLid size={iconSize} />
      {!iconOnly && <span>{armed ? confirmLabel : label}</span>}
    </button>
  );
  return tip ? <Tip content={armed ? tr("library.dl.clickAgainDelete") : iconOnly ? label : undefined} closeOnPress={false} side="top" disabled={disabled}>{btn}</Tip> : btn;
}

export function OverallProgressBar({ list, className, italic = false }: { list: DownloadRecord[]; className: string; italic?: boolean }) {
  const tr = useT();
  const f = activeProgress(list);
  if (f == null) return null;
  return (
    <span className={className} role="progressbar" aria-label={tr("library.dl.overallProgressAria")} aria-valuenow={Math.round(f * 100)} aria-valuemin={0} aria-valuemax={100}>
      {italic ? <i style={{ transform: `scaleX(${f})` }} /> : <span style={{ transform: `scaleX(${f})` }} />}
    </span>
  );
}

const CLASSIC_ROW_ACTION_CLASS = buttonClass("plain", true, "download-row-action quiet-btn");

export const DownloadItemButton = memo(function DownloadItemButton({ d, series, className, size = 18 }: { d: DownloadRecord; series: boolean; className: string; size?: number }) {
  const item = useMemo(
    () => ({ id: d.metaId, type: d.type, name: d.name, poster: d.poster, background: d.background, logo: d.logo }),
    [d.metaId, d.type, d.name, d.poster, d.background, d.logo],
  );
  const video = useMemo(
    () => (series ? { id: d.id, title: d.episodeTitle ?? "", season: d.season ?? 0, episode: d.episode ?? 0, thumbnail: d.thumbnail } : undefined),
    [series, d.id, d.episodeTitle, d.season, d.episode, d.thumbnail],
  );
  return <DownloadButton item={item} video={video} className={className} size={size} />;
});

export const SharedDownloadRow = memo(function SharedDownloadRow({
  variant, d, series, watched, selection, movie = false, showTitle = false,
}: {
  variant: "desk" | "classic"; d: DownloadRecord; series: boolean; watched: boolean; selection: DownloadSelection; movie?: boolean; showTitle?: boolean;
}) {
  const tr = useT();
  const desk = variant === "desk";
  const play = usePlayDownload();
  const leaving = useLeaving(d.id);
  const auto = useAutoDownloads().ids.has(d.id);
  const name = episodeRowName(d, series, tr);
  const art = movie ? (desk ? (d.background ?? d.poster) : d.poster) : (d.thumbnail ?? d.background);
  const selecting = selection !== null;
  const picked = selection?.has(d.id) ?? false;
  const frac = downloadFraction(d);

  const inner = (
    <>
      {selection && <DownloadSelectBox className={desk ? "dk-dl-check" : "download-check"} ids={[d.id]} selection={selection} label={tr("library.dl.selectItemAria", { name: `${series && showTitle ? `${d.name} ` : ""}${name}` })} />}
      <button type="button" className={desk ? "dk-dl-row-main" : "download-row-main"} disabled={!selecting && d.state !== "done"} aria-pressed={selecting ? picked : undefined} onClick={() => (selection ? selection.set([d.id], !picked) : play(d))}>
        <span className={desk ? "dk-dl-still" : movie ? "download-title-poster" : "download-row-still"}>
          {art ? <Img src={art} alt="" /> : <StillPlaceholder />}
          {d.state === "done" && (
            <span className={desk ? "dk-dl-play" : "download-row-play"} aria-hidden={desk || undefined}>
              {desk ? <IconPlayRing size={32} /> : <Play size={16} fill="currentColor" />}
            </span>
          )}
          {d.state !== "done" && frac != null && (
            <span className={desk ? "dk-dl-bar" : "progress-track"}>
              {desk ? <i style={{ transform: `scaleX(${frac})` }} /> : <span className="progress-fill" style={{ transform: `scaleX(${frac})` }} />}
            </span>
          )}
        </span>
        <span className={desk ? "dk-dl-row-text" : "download-row-text"}>
          {showTitle && series && <span className={desk ? "dk-dl-row-kicker" : "t-caption faint"}>{d.name}</span>}
          <span className={desk ? "dk-dl-row-title" : "t-headline"}>{name}</span>
          <span className={desk ? "dk-dl-row-sub tabular" : "t-caption faint tabular download-row-line"}>
            {watched && <span className={desk ? "dk-dl-watched" : "download-row-watched"}><Watched size={desk ? 13 : 14} aria-hidden /> {tr("library.watched")} ·{" "}</span>}
            {auto && (desk ? `${tr("library.dl.autoShort")} · ` : <span className="download-row-auto">{tr("library.dl.autoFull")} · </span>)}
            {downloadLine(d, movie, tr)}
          </span>
          {d.state === "failed" && (desk ? <span className="dk-dl-error">{d.error ?? tr("library.dl.downloadFailedPeriod")}</span> : d.error && <span className="t-caption download-row-error">{d.error}</span>)}
        </span>
      </button>
      {desk && d.state === "failed" && !selecting && <button type="button" className="dk-dl-pill" onClick={() => void resumeDownload(d.id)}>{tr("common.retry")}</button>}
      <DownloadItemButton d={d} series={series} className={desk ? "dk-dl-action" : CLASSIC_ROW_ACTION_CLASS} />
    </>
  );

  if (desk) return <li className="dk-dl-row" data-state={d.state} data-leaving={leaving || undefined}>{inner}</li>;
  return (
    <li className="download-row" data-state={d.state} data-watched={watched || undefined} data-leaving={leaving || undefined}>
      <div className="download-row-fold"><div className="download-row-inner" data-nav-row>{inner}</div></div>
    </li>
  );
});

export function DownloadsSelectionBar({
  selectBar, shownIds, setSelected, className, countClass, selectAllLabels, renderSelectAll, renderDelete, navRow = false,
}: {
  selectBar: { shown: Set<string> | null; leaving: boolean };
  shownIds: string[];
  setSelected: (next: Set<string> | null) => void;
  className: string;
  countClass: string;
  selectAllLabels: [string, string];
  renderSelectAll: (label: string, onClick: () => void, disabled: boolean) => ReactNode;
  renderDelete: (ids: string[], disabled: boolean, onDone: () => void) => ReactNode;
  navRow?: boolean;
}) {
  const tr = useT();
  if (!selectBar.shown) return null;
  const shownSet = new Set(shownIds);
  const pickedIds = [...selectBar.shown].filter((id) => shownSet.has(id));
  const allPicked = pickedIds.length === shownIds.length && shownIds.length > 0;
  return (
    <div className={className} role="region" aria-label={tr("library.select.toolbarAria")} data-leaving={selectBar.leaving || undefined} data-nav-row={navRow && !selectBar.leaving ? true : undefined}>
      {renderSelectAll(allPicked ? selectAllLabels[1] : selectAllLabels[0], () => setSelected(allPicked ? new Set() : new Set(shownIds)), selectBar.leaving)}
      <span className={countClass} aria-live="polite">{pickedIds.length ? tr("library.dl.selectedCount", { count: pickedIds.length }) : tr("library.dl.selectDownloads")}</span>
      {renderDelete(pickedIds, selectBar.leaving || !pickedIds.length, () => setSelected(new Set()))}
    </div>
  );
}
