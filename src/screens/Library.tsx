import "../styles/screens.css";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type FormEvent, type KeyboardEvent, type ReactNode, type SyntheticEvent } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { DownloadGlyph } from "../components/DownloadButton";
import { DownloadsPage, downloadLine } from "../components/downloads/DownloadsPage";
import { Dropdown } from "../components/Dropdown";
import { ArrowDown, ArrowUp, Check, ChevronLeft, ChevronRight, Close, Copy, Download, More, Play, Plus, Shuffle, Trailer, Trash } from "../components/icons";
import { FilteredCollection } from "../components/library/CollectionFilters";
import { NewPlaylistTray } from "../components/library/NewPlaylistTray";
import { Selectable, SelectButton, TrashFlow, useSelection, type Selection } from "../components/library/Trash";
import { PlaylistTile, usePlaylistItem } from "../components/Playlists";
import { PosterCard } from "../components/PosterCard";
import { Row } from "../components/Row";
import { PlaylistTrashFlow, useDownloadsSummary } from "../components/shared/browseLibrary";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { Card, ProgressBar } from "../components/title/Card";
import { PosterGrid } from "../components/title/PosterGrid";
import { buttonClass } from "../components/ui/Button";
import { EmptyScene } from "../components/ui/EmptyScene";
import { EmptyState } from "../components/ui/EmptyState";
import { MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "../components/ui/Menu";
import { progressFraction, progressItem } from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { formatBytes, formatRemaining, runtimeSeconds } from "../lib/format";
import { useT } from "../lib/i18n";
import {
  createPlaylist, deletePlaylist, factsOf, isWatched, localStream, MAX_PLAYLISTS, needsFacts, readLibraryView,
  removeFromPlaylist, removeManyFromPlaylist, renamePlaylist, reorderPlaylist, useLeaving, usePlaylists,
  useSavedEntries, useTitleFacts, useWatchedEntries, watchedFraction,
  type Download as DownloadRecord, type LibraryCollectionName, type PlaylistItem,
} from "../lib/library";
import {
  computePlaylistProgress, formatPlaylistJson, formatPlaylistMarkdown,
  movePlaylistItem, PLAYLIST_SORT_OPTIONS, playlistFileSlug, samePlaylistOrder,
  shuffleUnwatchedFirst, sortPlaylistItems, type PlaylistSortMode,
} from "../lib/library/playlistTools";
import { fileKind, fileTitle, forgetRecent, playRecent, useRecentFiles, type RecentFile } from "../lib/localFiles";
import { keys, useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation, useRouter, type Route } from "../lib/router";
import type { LibraryItem, Meta, MetaPreview, Progress } from "../lib/types";
import { useFormFactor } from "../lib/ui";

type Collection = Extract<Route, { name: "library-collection" }>["view"];
type Open = { view: Collection } | { view: "playlist"; id: string; fresh: boolean };

const EMPTY_DOWNLOADS: DownloadRecord[] = [];
const EMPTY_PLAYLIST_ITEMS: PlaylistItem[] = [];
const GRID_INITIAL = 48;
const GRID_STEP = 48;

function downloadTextFile(filename: string, content: string, mime: string): boolean {
  if (typeof Blob === "undefined" || typeof URL === "undefined" || typeof URL.createObjectURL !== "function") return false;
  const url = URL.createObjectURL(new Blob([content], { type: mime }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.style.display = "none";
  document.body.append(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  return true;
}

const progressPreviewCache = new WeakMap<Progress, MetaPreview>();
function memoProgressItem(p: Progress): MetaPreview {
  let hit = progressPreviewCache.get(p);
  if (!hit) {
    hit = progressItem(p);
    progressPreviewCache.set(p, hit);
  }
  return hit;
}

function serializeLibraryView(collection: LibraryCollectionName, query: string): string {
  const v = readLibraryView(collection);
  return `${collection}\0${v.kind}\0${v.status}\0${v.genre}\0${v.decade}\0${v.sort}\0${query.trim()}`;
}

/** Progressively reveals a large grid so opening Saved/Watched with 200+ titles doesn't mount every card on frame 0. */
function useProgressiveLimit(items: readonly unknown[] | undefined, viewKey: string) {
  const [state, setState] = useState({ viewKey, limit: GRID_INITIAL });
  const sentinelRef = useRef<HTMLDivElement>(null);
  const total = items?.length ?? 0;
  const limit = state.viewKey === viewKey ? state.limit : GRID_INITIAL;

  useEffect(() => {
    setState((prev) => (prev.viewKey === viewKey ? prev : { viewKey, limit: GRID_INITIAL }));
  }, [viewKey]);

  const hasMore = total > limit;
  useEffect(() => {
    if (!hasMore) return;
    const el = sentinelRef.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      setState({ viewKey, limit: total });
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setState((prev) => ({
            viewKey,
            limit: Math.min(total, (prev.viewKey === viewKey ? prev.limit : GRID_INITIAL) + GRID_STEP),
          }));
        }
      },
      { rootMargin: "400px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [hasMore, total, viewKey]);

  return { limit, hasMore, sentinelRef };
}

/**
 * Only fetches per-title metadata (`useTitleFacts`) when the saved/active view, search, or filter-bar
 * intent actually needs it, avoiding 100+ background `api.meta()` calls on default Saved/Watched views
 * while still populating Genre & Year dropdowns as soon as the user reaches for `.library-filters`.
 */
function useCollectionFacts(collection: LibraryCollectionName) {
  const [facts, setFacts] = useState(() => needsFacts(readLibraryView(collection)));
  const [query, setQuery] = useState("");
  const rootRef = useRef<HTMLDivElement>(null);
  const timerRef = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(timerRef.current), []);

  const onFilterIntentCapture = useCallback(
    (e: SyntheticEvent<HTMLDivElement>) => {
      if (facts) return;
      const target = e.target;
      if (target instanceof Element && target.closest(".library-filters")) setFacts(true);
    },
    [facts],
  );

  const onInputCapture = useCallback(
    (e: FormEvent<HTMLDivElement>) => {
      const target = e.target;
      if (target instanceof HTMLInputElement) {
        if (target.closest(".library-search")) setQuery(target.value);
        if (!facts && target.value.trim()) setFacts(true);
      }
    },
    [facts],
  );

  const onInteractCapture = useCallback(() => {
    window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      const input = rootRef.current?.querySelector<HTMLInputElement>(".library-search input");
      if (input) setQuery(input.value);
      if (!facts && needsFacts(readLibraryView(collection))) setFacts(true);
    }, 0);
  }, [facts, collection]);

  return { facts, query, rootRef, onFilterIntentCapture, onInputCapture, onInteractCapture };
}
function useOpen() {
  const { navigate } = useNavigation();
  return useCallback(
    (o: Open) =>
      navigate(o.view === "playlist" ? { name: "playlist", id: o.id, fresh: o.fresh } : { name: "library-collection", view: o.view }),
    [navigate],
  );
}

export function Library() { return <div className="scroll"><Overview onOpen={useOpen()} /></div>; }

export function LibraryCollection({ view }: { view: Collection }) {
  const t = useT();
  const { back } = useNavigation(), open = useOpen();
  if (view === "playlists") return <div className="scroll"><Playlists onBack={back} onOpen={(id, fresh = false) => open({ view: "playlist", id, fresh })} /></div>;
  const titles = { saved: t("library.saved"), watched: t("library.watched"), downloads: t("library.downloads") } as const;
  return <div className="scroll"><CollectionPage title={titles[view]} onBack={back}>{view === "saved" ? <Saved /> : view === "watched" ? <WatchedGrid /> : <DownloadsPage />}</CollectionPage></div>;
}

export function LibraryPlaylist({ id, fresh }: { id: string; fresh: boolean }) {
  const t = useT();
  const { back, stack } = useRouter();
  const [fromPlaylists] = useState(() => stack[stack.length - 2]?.route.name === "library-collection");
  const backLabel = fromPlaylists ? t("library.playlists") : t("library.title");
  return <div className="scroll"><PlaylistView id={id} fresh={fresh} onClose={back} backLabel={backLabel} /></div>;
}

function Overview({ onOpen }: { onOpen: (o: Open) => void }) {
  const t = useT();
  const { tab } = useNavigation();
  const { data: saved } = useLibrary(), { data: history } = useWatchHistory(), { data: recentFiles = [] } = useRecentFiles();
  const watching = useWatching(), dlSummary = useDownloadsSummary(), playlists = usePlaylists();
  const dl = dlSummary.all.length ? dlSummary.all : EMPTY_DOWNLOADS;
  const nothing = saved?.length === 0 && history?.length === 0 && playlists.length === 0 && dl.length === 0 && !recentFiles.length;

  const openDownloads = useCallback(() => onOpen({ view: "downloads" }), [onOpen]);
  const openWatched = useCallback(() => onOpen({ view: "watched" }), [onOpen]);
  const openSaved = useCallback(() => onOpen({ view: "saved" }), [onOpen]);
  const openPlaylists = useCallback(() => onOpen({ view: "playlists" }), [onOpen]);
  const onCreatePlaylist = useCallback((id: string, fresh?: boolean) => onOpen({ view: "playlist", id, fresh: !!fresh }), [onOpen]);
  const emptyAction = useMemo(() => ({ label: t("library.findSomethingToWatch"), onClick: () => tab({ name: "home" }) }), [tab, t]);
  const recentHistory = useMemo(() => history?.slice(0, 20), [history]);
  const recentSaved = useMemo(() => saved?.slice(0, 20), [saved]);

  return (
    <>
      <h1 className="library-title">{t("library.title")}</h1>
      <DownloadsPanel all={dl} done={dlSummary.done} bytes={dlSummary.bytes} onOpen={openDownloads} />
      {nothing && (
        <EmptyScene art="shelf" title={t("library.emptyTitle")} action={emptyAction}>
          {t("library.emptyBody")}
        </EmptyScene>
      )}
      <div className="rows library-rows">
        {!!recentHistory?.length && (
          <Row title={t("library.recentlyWatched")} onOpen={openWatched}>
            {recentHistory.map((p) => (
              <PosterCard key={p.metaId} item={memoProgressItem(p)} progress={progressFraction(p)} entry={p} />
            ))}
          </Row>
        )}
        {!!recentSaved?.length && (
          <Row title={t("library.saved")} onOpen={openSaved}>
            {recentSaved.map((item) => (
              <PosterCard key={item.id} item={item} watching={watching.get(item.id)} />
            ))}
          </Row>
        )}
        <Row title={t("library.playlists")} onOpen={openPlaylists}>
          {playlists.map((p) => (
            <PlaylistTile key={p.id} playlist={p} onOpen={() => onOpen({ view: "playlist", id: p.id, fresh: false })} />
          ))}
          {playlists.length < MAX_PLAYLISTS && <NewPlaylistTile onCreate={onCreatePlaylist} />}
        </Row>
        {recentFiles.length > 0 && <Row title={t("library.recentFiles")} shape="landscape">{recentFiles.map((f) => <RecentFileCard key={f.path} file={f} />)}</Row>}
      </div>
    </>
  );
}

const DownloadsPanel = memo(function DownloadsPanel({ all, done, bytes, onOpen }: { all: DownloadRecord[]; done: number; bytes: number; onOpen: () => void }) {
  const t = useT();
  const moving = all.length - done;
  const detail = moving
    ? t("library.downloadsPanel.downloadingCount", { count: moving })
    : done
      ? `${t("library.downloadsPanel.videoCount", { count: done })} · ${formatBytes(bytes)}`
      : t("library.downloadsPanel.emptyHint");
  const visible = useMemo(() => all.slice(0, 16), [all]);
  return (
    <section className="library-panel">
      <button className="library-panel-head" onClick={onOpen}>
        <span className="library-panel-icon"><Download size={24} /></span>
        <span className="library-panel-text"><span className="library-panel-title">{t("library.downloads")}</span><span className="library-panel-detail tabular">{detail}</span></span>
        <ChevronRight size={20} className="library-panel-chevron" />
      </button>
      {visible.length > 0 && <Row shape="landscape">{visible.map((d) => <DownloadCard key={d.id} d={d} onOpen={onOpen} />)}</Row>}
    </section>
  );
});

function NewPlaylistTile({ onCreate }: { onCreate: (id: string, fresh?: boolean) => void }) {
  const t = useT();
  const phone = useFormFactor().form === "phone";
  const [naming, setNaming] = useState(false);
  return (
    <>
      <button className="card card-poster playlist-tile" onClick={() => { if (phone) return setNaming(true); const p = createPlaylist(t("library.playlist.newTitle")); if (p) onCreate(p.id, true); }}>
        <div className="card-frame frame-page playlist-new"><Plus size={28} /><span className="t-callout">{t("library.playlist.newTitle")}</span></div>
      </button>
      {phone && <NewPlaylistTray open={naming} onClose={() => setNaming(false)} onCreated={(p) => onCreate(p.id, false)} />}
    </>
  );
}

const DownloadCard = memo(function DownloadCard({ d, onOpen }: { d: DownloadRecord; onOpen: () => void }) {
  useT();
  const play = usePlayDownload();
  const leaving = useLeaving(d.id);
  const primaryArt = d.thumbnail ?? d.background ?? d.poster;
  const artFallbacks = useMemo(
    () => [d.background, d.poster].filter((u): u is string => !!u && u !== primaryArt),
    [d.background, d.poster, primaryArt],
  );
  const handleClick = useCallback(() => (d.state === "done" ? play(d) : onOpen()), [d, play, onOpen]);
  return (
    <Card
      shape="landscape" className="download-card" art={primaryArt} artFallbacks={artFallbacks}
      fallback={<StillPlaceholder />} title={d.name} detail={downloadLine(d)} data-leaving={leaving || undefined}
      onClick={handleClick}
    >
      <div className="card-art-scrim" />
      <span className="download-card-state" data-state={d.state}>{d.state === "done" ? <Play size={14} fill="currentColor" /> : <DownloadGlyph d={d} size={18} />}</span>
    </Card>
  );
});

const RecentFileCard = memo(function RecentFileCard({ file }: { file: RecentFile }) {
  const t = useT();
  const { navigate } = useNavigation();
  const [gone, setGone] = useState<string | null>(null);
  const fraction = file.duration > 0 ? file.position / file.duration : 0, watched = fraction >= watchedFraction();
  const detail = gone ?? [formatBytes(file.size), watched ? t("library.watched") : fraction > 0.01 ? formatRemaining(file.position, file.duration) : ""].filter(Boolean).join(" · ");
  const open = useCallback(
    () => void playRecent(file.path).then((route) => route && navigate(route), (e) => setGone(errorMessage(e))),
    [file.path, navigate],
  );
  return (
    <Card
      shape="landscape" className="recent-file-card" fallback={<span className="recent-file-placeholder" aria-hidden><Trailer size={28} /></span>}
      title={fileTitle(file.name)} detail={detail} hint={file.name}
      onClick={open}
      actions={<button type="button" className="recent-file-forget" aria-label={t("library.removeRecentFileAria", { name: file.name })} onClick={(e) => { e.stopPropagation(); void forgetRecent(file.path); }}><Close size={16} /></button>}
    >
      <span className="recent-file-kind">{fileKind(file.name)}</span>
      {!gone && !watched && fraction > 0.01 && <ProgressBar fraction={fraction} />}
    </Card>
  );
});

function usePlayDownload() {
  const { navigate } = useNavigation();
  return useCallback(
    (d: DownloadRecord) => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) }),
    [navigate],
  );
}

function BackLink({ label, onClick }: { label: string; onClick: () => void }) {
  return <button className="playlist-back t-callout" onClick={onClick}><ChevronLeft size={16} strokeWidth={2.25} />{label}</button>;
}

function CollectionPage({ title, onBack, action, children }: { title: string; onBack: () => void; action?: ReactNode; children: ReactNode }) {
  const t = useT();
  return (
    <>
      <header className="screen-header library-page-header">
        <div className="library-page-title"><BackLink label={t("library.title")} onClick={onBack} /><h1 className="t-title1">{title}</h1></div>
        {action}
      </header>
      {children}
    </>
  );
}

function useWatching(): ReadonlyMap<string, string> {
  const { data } = useWatchHistory();
  return useMemo(() => new Map((data ?? []).map((p) => [p.metaId, p.videoId])), [data]);
}

const SavedPosterGrid = memo(function SavedPosterGrid({
  items,
  watching,
  viewKey,
}: {
  items: LibraryItem[] | undefined;
  watching: ReadonlyMap<string, string>;
  viewKey: string;
}) {
  const { limit, hasMore, sentinelRef } = useProgressiveLimit(items, viewKey);
  const shown = items && items.length > limit ? items.slice(0, limit) : items;
  return (
    <>
      <PosterGrid>
        {shown?.map((item) => (
          <PosterCard key={item.id} item={item} watching={watching.get(item.id)} />
        ))}
      </PosterGrid>
      {hasMore && <div ref={sentinelRef} aria-hidden style={{ height: 1 }} />}
    </>
  );
});

const WatchedPosterGrid = memo(function WatchedPosterGrid({
  items,
  viewKey,
}: {
  items: Progress[] | undefined;
  viewKey: string;
}) {
  const { limit, hasMore, sentinelRef } = useProgressiveLimit(items, viewKey);
  const shown = items && items.length > limit ? items.slice(0, limit) : items;
  return (
    <>
      <PosterGrid>
        {shown?.map((p) => (
          <PosterCard key={p.metaId} item={memoProgressItem(p)} progress={progressFraction(p)} entry={p} />
        ))}
      </PosterGrid>
      {hasMore && <div ref={sentinelRef} aria-hidden style={{ height: 1 }} />}
    </>
  );
});

function Saved() {
  const t = useT();
  const { facts, query, rootRef, onFilterIntentCapture, onInputCapture, onInteractCapture } = useCollectionFacts("saved");
  const entries = useSavedEntries(facts);
  const watching = useWatching();
  const renderGrid = useCallback(
    (items: LibraryItem[] | undefined) => (
      <SavedPosterGrid items={items} watching={watching} viewKey={serializeLibraryView("saved", query)} />
    ),
    [watching, query],
  );
  if (entries?.length === 0) return <EmptyScene art="shelf" title={t("library.emptySavedTitle")}>{t("library.emptySavedBody")}</EmptyScene>;
  return (
    <div
      ref={rootRef}
      style={{ display: "contents" }}
      onPointerOverCapture={onFilterIntentCapture}
      onFocusCapture={onFilterIntentCapture}
      onInputCapture={onInputCapture}
      onClickCapture={onInteractCapture}
      onKeyDownCapture={onInteractCapture}
    >
      <FilteredCollection collection="saved" title={t("library.saved")} entries={entries}>{renderGrid}</FilteredCollection>
    </div>
  );
}

function WatchedGrid() {
  const t = useT();
  const { facts, query, rootRef, onFilterIntentCapture, onInputCapture, onInteractCapture } = useCollectionFacts("watched");
  const entries = useWatchedEntries(facts);
  const renderGrid = useCallback(
    (items: Progress[] | undefined) => (
      <WatchedPosterGrid items={items} viewKey={serializeLibraryView("watched", query)} />
    ),
    [query],
  );
  if (entries?.length === 0) return <EmptyScene art="tv" title={t("library.emptyWatchedTitle")}>{t("library.emptyWatchedBody")}</EmptyScene>;
  return (
    <div
      ref={rootRef}
      style={{ display: "contents" }}
      onPointerOverCapture={onFilterIntentCapture}
      onFocusCapture={onFilterIntentCapture}
      onInputCapture={onInputCapture}
      onClickCapture={onInteractCapture}
      onKeyDownCapture={onInteractCapture}
    >
      <FilteredCollection collection="watched" title={t("library.watched")} entries={entries}>{renderGrid}</FilteredCollection>
    </div>
  );
}

function Playlists({ onBack, onOpen }: { onBack: () => void; onOpen: (id: string, isNew?: boolean) => void }) {
  const t = useT();
  const playlists = usePlaylists();
  const playlistIds = useMemo(() => playlists.map((p) => p.id), [playlists]);
  const selection = useSelection(playlistIds);
  const scope = useRef<HTMLDivElement>(null);
  const onCreate = useCallback((id: string, fresh?: boolean) => onOpen(id, !!fresh), [onOpen]);
  return (
    <CollectionPage title={t("library.playlists")} onBack={onBack} action={playlists.length > 0 && <SelectButton selection={selection} className={buttonClass("glass", false, undefined, "sm")} />}>
      {playlists.length === 0 && <p className="library-hint t-body muted">{t("library.playlist.emptyHint")}</p>}
      <div ref={scope} style={{ display: "contents" }}>
        <PosterGrid>
          {playlists.map((p) => <Selectable key={p.id} id={p.id} label={p.name} selection={selection}><PlaylistTile playlist={p} onOpen={() => onOpen(p.id)} /></Selectable>)}
          {playlists.length < MAX_PLAYLISTS && !selection.selecting && <NewPlaylistTile onCreate={onCreate} />}
        </PosterGrid>
      </div>
      <PlaylistTrashFlow selection={selection} scope={scope} />
    </CollectionPage>
  );
}

type ToolStatus = "copied" | "savedMd" | "exported";

function PlaylistView({ id, fresh, onClose, backLabel }: { id: string; fresh: boolean; onClose: () => void; backLabel: string }) {
  const t = useT();
  const playlist = usePlaylists().find((p) => p.id === id);
  const items = playlist?.items ?? EMPTY_PLAYLIST_ITEMS;
  const { navigate } = useNavigation();
  const { data: history } = useWatchHistory();
  const queryClient = useQueryClient();

  const [sortMode, setSortMode] = useState<PlaylistSortMode>("custom");
  const [toolStatus, setToolStatus] = useState<ToolStatus | null>(null);
  const [dragIndex, setDragIndex] = useState<number | null>(null);
  const [dropIndex, setDropIndex] = useState<number | null>(null);

  const statusTimer = useRef<number | undefined>(undefined);
  const scope = useRef<HTMLDivElement>(null);
  const flashStatus = useCallback((status: ToolStatus) => {
    setToolStatus(status);
    window.clearTimeout(statusTimer.current);
    statusTimer.current = window.setTimeout(() => setToolStatus(null), 2000);
  }, []);

  useEffect(() => {
    setSortMode("custom");
    setDragIndex(null);
    setDropIndex(null);
  }, [id]);

  useEffect(() => () => window.clearTimeout(statusTimer.current), []);

  const needsYearFacts = sortMode === "year-desc" || sortMode === "year-asc";
  const hasSeries = useMemo(() => items.some((i) => i.type === "series"), [items]);
  const titleFacts = useTitleFacts(items, needsYearFacts || hasSeries);

  const { mergedFacts, runtimesById } = useMemo(() => {
    const facts = new Map(titleFacts);
    const runtimes = new Map<string, number>();
    const historyById = new Map((history ?? []).map((p) => [p.metaId, p]));
    for (const item of items) {
      const cached = queryClient.getQueryData<Meta>(keys.meta(item.type, item.id));
      if (cached) {
        const existing = facts.get(item.id);
        if (!existing || existing.year === undefined || (item.type === "series" && existing.lastEpisode === undefined)) {
          const derived = factsOf(cached);
          facts.set(item.id, existing ? { ...existing, ...derived, genres: derived.genres.length ? derived.genres : existing.genres } : derived);
        }
        const secs = runtimeSeconds(cached.runtime);
        if (secs > 0) runtimes.set(item.id, Math.round(secs / 60));
      }
      if (!runtimes.has(item.id) && item.type === "movie") {
        const hp = historyById.get(item.id);
        if (hp && hp.duration > 60) runtimes.set(item.id, Math.round(hp.duration / 60));
      }
    }
    return { mergedFacts: facts, runtimesById: runtimes };
  }, [items, titleFacts, history, queryClient]);

  const watchedIds = useMemo(() => {
    const out = new Set<string>();
    if (!history) return out;
    for (const p of history) {
      if (!isWatched(p.position, p.duration)) continue;
      if (p.type === "movie") {
        out.add(p.metaId);
      } else {
        const lastEp = mergedFacts.get(p.metaId)?.lastEpisode;
        if (lastEp && lastEp === p.videoId) out.add(p.metaId);
      }
    }
    return out;
  }, [history, mergedFacts]);

  const progress = useMemo(() => computePlaylistProgress(items, watchedIds, runtimesById), [items, watchedIds, runtimesById]);
  const remainingLabel = useMemo(() => {
    const mins = progress.remainingMinutes;
    if (!Number.isFinite(mins) || mins <= 0) return "";
    const total = Math.round(mins);
    const hours = Math.floor(total / 60);
    const minutes = total % 60;
    if (hours && minutes) return t("library.playlist.remainingHoursMinutes", { hours, minutes });
    if (hours) return t("library.playlist.remainingHours", { hours });
    return t("library.playlist.remainingMinutes", { minutes: Math.max(1, minutes) });
  }, [progress.remainingMinutes, t]);
  const sortOptions = useMemo(
    () =>
      PLAYLIST_SORT_OPTIONS.map((o) => ({
        value: o.value,
        label:
          o.value === "custom"
            ? t("library.playlist.sortCustom")
            : o.value === "alpha"
              ? t("library.playlist.sortAlpha")
              : o.value === "unwatched"
                ? t("library.playlist.sortUnwatched")
                : o.value === "year-desc"
                  ? t("library.playlist.sortYearDesc")
                  : t("library.playlist.sortYearAsc"),
      })),
    [t],
  );
  const displayedItems = useMemo(() => sortPlaylistItems(items, sortMode, mergedFacts, watchedIds), [items, sortMode, mergedFacts, watchedIds]);
  const itemIds = useMemo(() => displayedItems.map((i) => i.id), [displayedItems]);
  const selection = useSelection(itemIds);
  const orderDiffers = sortMode !== "custom" && !samePlaylistOrder(displayedItems, items);
  const canReorder = sortMode === "custom" && !selection.selecting && items.length > 1;

  const openItem = useCallback(
    (item: PlaylistItem) => {
      const preview: MetaPreview = {
        id: item.id,
        type: item.type,
        name: item.name ?? "",
        ...(item.poster ? { poster: item.poster } : {}),
      };
      navigate({ name: "detail", type: item.type, id: item.id, preview });
    },
    [navigate],
  );

  const onPlayAll = useCallback(() => {
    if (!displayedItems.length) return;
    const target = displayedItems.find((item) => !watchedIds.has(item.id)) ?? displayedItems[0];
    openItem(target);
  }, [displayedItems, watchedIds, openItem]);

  const onShuffle = useCallback(() => {
    if (!displayedItems.length) return;
    const shuffled = shuffleUnwatchedFirst(displayedItems, watchedIds);
    if (shuffled[0]) openItem(shuffled[0]);
  }, [displayedItems, watchedIds, openItem]);

  const onApplyOrder = useCallback(() => {
    reorderPlaylist(id, displayedItems);
    setSortMode("custom");
  }, [id, displayedItems]);

  const onMoveItem = useCallback(
    (fromIndex: number, toIndex: number, refocusId?: string) => {
      const next = movePlaylistItem(items, fromIndex, toIndex);
      if (samePlaylistOrder(next, items)) return;
      reorderPlaylist(id, next);
      if (refocusId) {
        window.requestAnimationFrame(() => {
          const entry = scope.current?.querySelector<HTMLElement>(`[data-trash-key="${CSS.escape(refocusId)}"] .card`);
          entry?.focus({ preventScroll: true });
        });
      }
    },
    [id, items],
  );

  const onCopyMarkdown = useCallback(() => {
    if (!playlist) return;
    const markdown = formatPlaylistMarkdown({ name: playlist.name, items: displayedItems }, mergedFacts, watchedIds);
    const fallbackDownload = () => {
      if (downloadTextFile(`${playlistFileSlug(playlist.name)}.md`, markdown, "text/markdown;charset=utf-8")) flashStatus("savedMd");
    };
    if (typeof navigator !== "undefined" && typeof navigator.clipboard?.writeText === "function") {
      void navigator.clipboard.writeText(markdown).then(() => flashStatus("copied"), fallbackDownload);
    } else {
      fallbackDownload();
    }
  }, [playlist, displayedItems, mergedFacts, watchedIds, flashStatus]);

  const onExportJson = useCallback(() => {
    if (!playlist) return;
    const json = formatPlaylistJson({ name: playlist.name, items: displayedItems });
    const finish = () => flashStatus("exported");
    if (downloadTextFile(`${playlistFileSlug(playlist.name)}.json`, json, "application/json;charset=utf-8")) {
      finish();
    } else if (typeof navigator !== "undefined" && typeof navigator.clipboard?.writeText === "function") {
      void navigator.clipboard.writeText(json).then(finish, () => {});
    }
  }, [playlist, displayedItems, flashStatus]);

  const onDragStartItem = useCallback((index: number) => {
    setDragIndex(index);
    setDropIndex(index);
  }, []);

  const onDragOverItem = useCallback((index: number) => {
    setDropIndex((prev) => (prev === index ? prev : index));
  }, []);

  const onDropItem = useCallback(
    (targetIndex: number) => {
      if (dragIndex !== null && dragIndex !== targetIndex) onMoveItem(dragIndex, targetIndex);
      setDragIndex(null);
      setDropIndex(null);
    },
    [dragIndex, onMoveItem],
  );

  const onDragEndItem = useCallback(() => {
    setDragIndex(null);
    setDropIndex(null);
  }, []);

  if (!playlist) return null;
  const n = items.length;
  const hasItems = n > 0 && !playlist.packed;
  const statusText =
    toolStatus === "copied"
      ? t("common.copied")
      : toolStatus === "savedMd"
        ? t("library.playlist.statusSavedMd")
        : toolStatus === "exported"
          ? t("library.playlist.statusExported")
          : null;
  return (
    <div className="playlist-view">
      <div className="playlist-view-head">
        <BackLink label={backLabel} onClick={onClose} />
        <input
          key={playlist.name} className="playlist-name-input t-title1" defaultValue={playlist.name} maxLength={60} aria-label={t("library.playlist.nameAria")} autoFocus={fresh}
          onFocus={(e) => fresh && e.currentTarget.select()}
          onBlur={(e) => { if (e.target.value.trim()) renamePlaylist(id, e.target.value); else e.target.value = playlist.name; }}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            if (e.key === "Escape") { e.stopPropagation(); e.currentTarget.value = playlist.name; e.currentTarget.blur(); }
          }}
        />
        <div className="playlist-meta t-callout tabular">
          <span>{t("library.itemCount", { count: n })}</span>
          {hasItems && progress.watched > 0 && <span>{t("library.playlist.watchedCount", { count: progress.watched })}</span>}
          {hasItems && remainingLabel && <span>{remainingLabel}</span>}
        </div>
        {hasItems && progress.watched > 0 && (
          <div className="playlist-progress" role="progressbar" aria-label={t("library.playlist.completionAria")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={progress.percent}>
            <span style={{ width: `${progress.percent}%` }} />
          </div>
        )}
        <div className="playlist-actions" role="toolbar" aria-label={t("library.playlist.toolsAria")}>
          {hasItems && (
            <>
              <button type="button" className="playlist-act playlist-act-primary" onClick={onPlayAll}>
                <Play size={16} />
                <span>{t("detail.play")}</span>
              </button>
              <button type="button" className="playlist-act" onClick={onShuffle}>
                <Shuffle size={16} />
                <span>{t("library.playlist.shuffle")}</span>
              </button>
            </>
          )}
          <span className="playlist-actions-gap" />
          {hasItems && (
            <>
              {orderDiffers && (
                <button type="button" className="playlist-act playlist-act-quiet" onClick={onApplyOrder}>
                  <Check size={16} />
                  <span>{t("library.playlist.saveOrder")}</span>
                </button>
              )}
              <Dropdown<PlaylistSortMode> label={t("library.playlist.sortAria")} value={sortMode} onChange={setSortMode} options={sortOptions} />
              <SelectButton selection={selection} className="playlist-act" />
            </>
          )}
          <PlaylistMoreMenu
            hasItems={hasItems}
            status={statusText}
            onCopyMarkdown={onCopyMarkdown}
            onExportJson={onExportJson}
            onDelete={() => (deletePlaylist(id), onClose())}
          />
        </div>
      </div>
      {playlist.packed ? (
        <EmptyState>{t("library.playlist.packedNote")}</EmptyState>
      ) : n === 0 ? (
        <EmptyScene art="cards" title={t("library.playlist.emptyTitle")}>{t("library.playlist.emptyBody")}</EmptyScene>
      ) : (
        <div ref={scope} style={{ display: "contents" }}>
          <PosterGrid>
            {displayedItems.map((item, index) => (
              <PlaylistEntry
                key={item.id}
                playlistId={id}
                item={item}
                index={index}
                total={displayedItems.length}
                selection={selection}
                canReorder={canReorder}
                isDragging={dragIndex === index}
                isDragOver={dragIndex !== null && dropIndex === index && dragIndex !== index}
                onMove={onMoveItem}
                onDragStart={onDragStartItem}
                onDragOver={onDragOverItem}
                onDrop={onDropItem}
                onDragEnd={onDragEndItem}
              />
            ))}
          </PosterGrid>
        </div>
      )}
      <TrashFlow
        selection={selection} scope={scope} verb="Remove" title={t("library.playlist.removeTitle")}
        body={(k) => t("library.playlist.removeBody", { count: k, name: playlist.name })}
        note={t("library.playlist.removeNote")}
        selectedLabel={(k) => t("library.select.titlesSelected", { count: k })}
        emptyPrompt={t("library.select.selectTitles")}
        actionLabel={(k) => t("library.select.removeTitles", { count: k })}
        onDelete={(ids) => removeManyFromPlaylist(id, ids)}
      />
    </div>
  );
}

function PlaylistMoreMenu({ hasItems, status, onCopyMarkdown, onExportJson, onDelete }: {
  hasItems: boolean; status: string | null; onCopyMarkdown: () => void; onExportJson: () => void; onDelete: () => void;
}) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [armed, setArmed] = useState(false);
  return (
    <MenuRoot modal={false} open={open} onOpenChange={(next) => { setOpen(next); if (!next) setArmed(false); }}>
      <MenuTrigger className="playlist-act playlist-act-icon" aria-label={t("library.playlist.moreActionsAria")}>
        <span className="btn-glyph" key={status ? "done" : "more"}>{status ? <Check size={16} /> : <More size={18} />}</span>
        <span className="playlist-status" role="status">{status}</span>
      </MenuTrigger>
      <MenuPopup side="bottom" align="end" sideOffset={8} collisionPadding={12} aria-label={t("library.playlist.actionsAria")}>
        {hasItems && (
          <>
            <MenuItem icon={<Copy />} onClick={onCopyMarkdown}>{t("library.playlist.copyMarkdown")}</MenuItem>
            <MenuItem icon={<Download />} onClick={onExportJson}>{t("library.playlist.exportJson")}</MenuItem>
            <MenuSeparator />
          </>
        )}
        <MenuItem icon={<Trash />} danger closeOnClick={armed} onClick={() => (armed ? onDelete() : setArmed(true))}>
          {armed ? t("library.playlist.clickAgainDelete") : t("library.playlist.delete")}
        </MenuItem>
      </MenuPopup>
    </MenuRoot>
  );
}

const PlaylistEntry = memo(function PlaylistEntry({
  playlistId,
  item,
  index,
  total,
  selection,
  canReorder,
  isDragging,
  isDragOver,
  onMove,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
}: {
  playlistId: string;
  item: PlaylistItem;
  index: number;
  total: number;
  selection: Selection;
  canReorder: boolean;
  isDragging: boolean;
  isDragOver: boolean;
  onMove: (from: number, to: number, refocusId?: string) => void;
  onDragStart: (index: number) => void;
  onDragOver: (index: number) => void;
  onDrop: (index: number) => void;
  onDragEnd: () => void;
}) {
  const t = useT();
  const shown = usePlaylistItem(item);
  const fallbackItem = useMemo<MetaPreview>(() => ({ id: item.id, type: item.type, name: "" }), [item.id, item.type]);
  const title = shown?.name || item.name || t("library.playlist.fallbackTitle");

  const onKeyDown = useCallback(
    (e: KeyboardEvent<HTMLDivElement>) => {
      if (!canReorder || !e.altKey) return;
      if (e.key === "ArrowUp" && index > 0) {
        e.preventDefault();
        e.stopPropagation();
        onMove(index, index - 1, item.id);
      } else if (e.key === "ArrowDown" && index < total - 1) {
        e.preventDefault();
        e.stopPropagation();
        onMove(index, index + 1, item.id);
      }
    },
    [canReorder, index, total, onMove, item.id],
  );

  const handleDragStart = useCallback(
    (e: DragEvent<HTMLDivElement>) => {
      if (!canReorder) return;
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", item.id);
      onDragStart(index);
    },
    [canReorder, item.id, index, onDragStart],
  );

  const handleDragOver = useCallback(
    (e: DragEvent<HTMLDivElement>) => {
      if (!canReorder) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "move";
      onDragOver(index);
    },
    [canReorder, index, onDragOver],
  );

  const handleDrop = useCallback(
    (e: DragEvent<HTMLDivElement>) => {
      if (!canReorder) return;
      e.preventDefault();
      onDrop(index);
    },
    [canReorder, index, onDrop],
  );

  return (
    <Selectable id={item.id} label={shown?.name ?? t("library.playlist.fallbackTitle")} selection={selection} className="playlist-entry">
      <div
        className="playlist-entry-inner"
        draggable={canReorder || undefined}
        data-dragging={isDragging || undefined}
        data-drag-over={isDragOver || undefined}
        onKeyDown={onKeyDown}
        onDragStart={canReorder ? handleDragStart : undefined}
        onDragOver={canReorder ? handleDragOver : undefined}
        onDrop={canReorder ? handleDrop : undefined}
        onDragEnd={canReorder ? onDragEnd : undefined}
      >
        <PosterCard item={shown ?? fallbackItem} />
        {!selection.selecting && (
          <div className="playlist-entry-tools" role="group" aria-label={t("library.playlist.editEntryAria", { title })}>
            {canReorder && (
              <>
                <button
                  type="button"
                  aria-label={t("library.playlist.moveUpAria", { title })}
                  title={t("library.playlist.moveUpTip")}
                  disabled={index === 0}
                  onClick={(e) => { e.stopPropagation(); onMove(index, index - 1); }}
                >
                  <ArrowUp size={14} />
                </button>
                <button
                  type="button"
                  aria-label={t("library.playlist.moveDownAria", { title })}
                  title={t("library.playlist.moveDownTip")}
                  disabled={index === total - 1}
                  onClick={(e) => { e.stopPropagation(); onMove(index, index + 1); }}
                >
                  <ArrowDown size={14} />
                </button>
              </>
            )}
            <button type="button" aria-label={t("library.playlist.removeEntryAria", { title })} title={t("library.playlist.removeEntryTip")} onClick={(e) => { e.stopPropagation(); removeFromPlaylist(playlistId, item.id); }}>
              <Close size={14} strokeWidth={2.25} />
            </button>
          </div>
        )}
      </div>
    </Selectable>
  );
});
