import "../styles/screens.css";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type FormEvent, type ReactNode, type SyntheticEvent } from "react";
import { ConfirmDeleteButton } from "../components/ConfirmDeleteButton";
import { DownloadGlyph } from "../components/DownloadButton";
import { DownloadsPage, downloadLine } from "../components/downloads/DownloadsPage";
import { ChevronLeft, ChevronRight, Close, Download, Play, Plus, Trailer } from "../components/icons";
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
import { progressFraction, progressItem } from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { formatBytes, formatRemaining } from "../lib/format";
import {
  createPlaylist, deletePlaylist, localStream, MAX_PLAYLISTS, needsFacts, readLibraryView,
  removeFromPlaylist, removeManyFromPlaylist, renamePlaylist, useLeaving, usePlaylists,
  useSavedEntries, useWatchedEntries, watchedFraction,
  type Download as DownloadRecord, type LibraryCollectionName, type PlaylistItem,
} from "../lib/library";
import { fileKind, fileTitle, forgetRecent, playRecent, useRecentFiles, type RecentFile } from "../lib/localFiles";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation, useRouter, type Route } from "../lib/router";
import type { LibraryItem, MetaPreview, Progress } from "../lib/types";
import { useFormFactor } from "../lib/ui";

type Collection = Extract<Route, { name: "library-collection" }>["view"];
type Open = { view: Collection } | { view: "playlist"; id: string; fresh: boolean };

const EMPTY_IDS: string[] = [];
const EMPTY_DOWNLOADS: DownloadRecord[] = [];
const GRID_INITIAL = 48;
const GRID_STEP = 48;

const progressPreviewCache = new WeakMap<Progress, MetaPreview>();
function memoProgressItem(p: Progress): MetaPreview {
  let hit = progressPreviewCache.get(p);
  if (!hit) {
    hit = progressItem(p);
    progressPreviewCache.set(p, hit);
  }
  return hit;
}

/** Progressively reveals a large grid so opening Saved/Watched with 200+ titles doesn't mount every card on frame 0. */
function useProgressiveLimit(items: readonly unknown[] | undefined) {
  const [limit, setLimit] = useState(GRID_INITIAL);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const total = items?.length ?? 0;

  useEffect(() => {
    setLimit(GRID_INITIAL);
  }, [items]);

  const hasMore = total > limit;
  useEffect(() => {
    if (!hasMore) return;
    const el = sentinelRef.current;
    if (!el || typeof IntersectionObserver === "undefined") {
      setLimit(total);
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) setLimit((n) => Math.min(total, n + GRID_STEP));
      },
      { rootMargin: "400px 0px" },
    );
    io.observe(el);
    return () => io.disconnect();
  }, [hasMore, total]);

  return { limit, hasMore, sentinelRef };
}

/**
 * Only fetches per-title metadata (`useTitleFacts`) when the saved/active view, search, or filter-bar
 * intent actually needs it, avoiding 100+ background `api.meta()` calls on default Saved/Watched views
 * while still populating Genre & Year dropdowns as soon as the user reaches for `.library-filters`.
 */
function useCollectionFacts(collection: LibraryCollectionName) {
  const [facts, setFacts] = useState(() => needsFacts(readLibraryView(collection)));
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
      if (facts) return;
      const target = e.target;
      if (target instanceof HTMLInputElement && target.value.trim()) setFacts(true);
    },
    [facts],
  );

  const onInteractCapture = useCallback(() => {
    if (facts) return;
    window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      if (needsFacts(readLibraryView(collection))) setFacts(true);
    }, 0);
  }, [facts, collection]);

  return { facts, onFilterIntentCapture, onInputCapture, onInteractCapture };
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
  const { back } = useNavigation(), open = useOpen();
  if (view === "playlists") return <div className="scroll"><Playlists onBack={back} onOpen={(id, fresh = false) => open({ view: "playlist", id, fresh })} /></div>;
  const titles = { saved: "Saved", watched: "Watched", downloads: "Downloads" } as const;
  return <div className="scroll"><CollectionPage title={titles[view]} onBack={back}>{view === "saved" ? <Saved /> : view === "watched" ? <WatchedGrid /> : <DownloadsPage />}</CollectionPage></div>;
}

export function LibraryPlaylist({ id, fresh }: { id: string; fresh: boolean }) {
  const { back, stack } = useRouter();
  const [backLabel] = useState(() => (stack[stack.length - 2]?.route.name === "library-collection" ? "Playlists" : "Library"));
  return <div className="scroll"><PlaylistView id={id} fresh={fresh} onClose={back} backLabel={backLabel} /></div>;
}

function Overview({ onOpen }: { onOpen: (o: Open) => void }) {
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
  const emptyAction = useMemo(() => ({ label: "Find Something to Watch", onClick: () => tab({ name: "home" }) }), [tab]);
  const recentHistory = useMemo(() => history?.slice(0, 20), [history]);
  const recentSaved = useMemo(() => saved?.slice(0, 20), [saved]);

  return (
    <>
      <h1 className="library-title">Library</h1>
      <DownloadsPanel all={dl} done={dlSummary.done} bytes={dlSummary.bytes} onOpen={openDownloads} />
      {nothing && (
        <EmptyScene art="shelf" title="Your library is empty" action={emptyAction}>
          Titles you save, download, watch or put in a playlist gather here.
        </EmptyScene>
      )}
      <div className="rows library-rows">
        {!!recentHistory?.length && (
          <Row title="Recently Watched" onOpen={openWatched}>
            {recentHistory.map((p) => (
              <PosterCard key={p.metaId} item={memoProgressItem(p)} progress={progressFraction(p)} entry={p} />
            ))}
          </Row>
        )}
        {!!recentSaved?.length && (
          <Row title="Saved" onOpen={openSaved}>
            {recentSaved.map((item) => (
              <PosterCard key={item.id} item={item} watching={watching.get(item.id)} />
            ))}
          </Row>
        )}
        <Row title="Playlists" onOpen={openPlaylists}>
          {playlists.map((p) => (
            <PlaylistTile key={p.id} playlist={p} onOpen={() => onOpen({ view: "playlist", id: p.id, fresh: false })} />
          ))}
          {playlists.length < MAX_PLAYLISTS && <NewPlaylistTile onCreate={onCreatePlaylist} />}
        </Row>
        {recentFiles.length > 0 && <Row title="Recent Files" shape="landscape">{recentFiles.map((f) => <RecentFileCard key={f.path} file={f} />)}</Row>}
      </div>
    </>
  );
}

const DownloadsPanel = memo(function DownloadsPanel({ all, done, bytes, onOpen }: { all: DownloadRecord[]; done: number; bytes: number; onOpen: () => void }) {
  const moving = all.length - done;
  const detail = moving ? `${moving} downloading` : done ? `${done} video${done === 1 ? "" : "s"} · ${formatBytes(bytes)}` : "Videos you download appear here.";
  const visible = useMemo(() => all.slice(0, 16), [all]);
  return (
    <section className="library-panel">
      <button className="library-panel-head" onClick={onOpen}>
        <span className="library-panel-icon"><Download size={24} /></span>
        <span className="library-panel-text"><span className="library-panel-title">Downloads</span><span className="library-panel-detail tabular">{detail}</span></span>
        <ChevronRight size={20} className="library-panel-chevron" />
      </button>
      {visible.length > 0 && <Row shape="landscape">{visible.map((d) => <DownloadCard key={d.id} d={d} onOpen={onOpen} />)}</Row>}
    </section>
  );
});

function NewPlaylistTile({ onCreate }: { onCreate: (id: string, fresh?: boolean) => void }) {
  const phone = useFormFactor().form === "phone";
  const [naming, setNaming] = useState(false);
  return (
    <>
      <button className="card card-poster playlist-tile" onClick={() => { if (phone) return setNaming(true); const p = createPlaylist("New Playlist"); if (p) onCreate(p.id, true); }}>
        <div className="card-frame frame-page playlist-new"><Plus size={28} /><span className="t-callout">New Playlist</span></div>
      </button>
      {phone && <NewPlaylistTray open={naming} onClose={() => setNaming(false)} onCreated={(p) => onCreate(p.id, false)} />}
    </>
  );
}

const DownloadCard = memo(function DownloadCard({ d, onOpen }: { d: DownloadRecord; onOpen: () => void }) {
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
  const { navigate } = useNavigation();
  const [gone, setGone] = useState<string | null>(null);
  const fraction = file.duration > 0 ? file.position / file.duration : 0, watched = fraction >= watchedFraction();
  const detail = gone ?? [formatBytes(file.size), watched ? "Watched" : fraction > 0.01 ? formatRemaining(file.position, file.duration) : ""].filter(Boolean).join(" · ");
  const open = useCallback(
    () => void playRecent(file.path).then((route) => route && navigate(route), (e) => setGone(errorMessage(e))),
    [file.path, navigate],
  );
  return (
    <Card
      shape="landscape" className="recent-file-card" fallback={<span className="recent-file-placeholder" aria-hidden><Trailer size={28} /></span>}
      title={fileTitle(file.name)} detail={detail} hint={file.name}
      onClick={open}
      actions={<button type="button" className="recent-file-forget" aria-label={`Remove ${file.name} from Recent Files`} onClick={(e) => { e.stopPropagation(); void forgetRecent(file.path); }}><Close size={16} /></button>}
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
  return (
    <>
      <header className="screen-header library-page-header">
        <div className="library-page-title"><BackLink label="Library" onClick={onBack} /><h1 className="t-title1">{title}</h1></div>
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
}: {
  items: LibraryItem[] | undefined;
  watching: ReadonlyMap<string, string>;
}) {
  const { limit, hasMore, sentinelRef } = useProgressiveLimit(items);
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

const WatchedPosterGrid = memo(function WatchedPosterGrid({ items }: { items: Progress[] | undefined }) {
  const { limit, hasMore, sentinelRef } = useProgressiveLimit(items);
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
  const { facts, onFilterIntentCapture, onInputCapture, onInteractCapture } = useCollectionFacts("saved");
  const entries = useSavedEntries(facts);
  const watching = useWatching();
  const renderGrid = useCallback(
    (items: LibraryItem[] | undefined) => <SavedPosterGrid items={items} watching={watching} />,
    [watching],
  );
  if (entries?.length === 0) return <EmptyScene art="shelf" title="Nothing saved yet">Titles you save with + on their page appear here.</EmptyScene>;
  return (
    <div
      style={{ display: "contents" }}
      onPointerOverCapture={onFilterIntentCapture}
      onFocusCapture={onFilterIntentCapture}
      onInputCapture={onInputCapture}
      onClickCapture={onInteractCapture}
      onKeyDownCapture={onInteractCapture}
    >
      <FilteredCollection collection="saved" title="Saved" entries={entries}>{renderGrid}</FilteredCollection>
    </div>
  );
}

function WatchedGrid() {
  const { facts, onFilterIntentCapture, onInputCapture, onInteractCapture } = useCollectionFacts("watched");
  const entries = useWatchedEntries(facts);
  const renderGrid = useCallback((items: Progress[] | undefined) => <WatchedPosterGrid items={items} />, []);
  if (entries?.length === 0) return <EmptyScene art="tv" title="Nothing watched yet">Movies and shows you watch appear here.</EmptyScene>;
  return (
    <div
      style={{ display: "contents" }}
      onPointerOverCapture={onFilterIntentCapture}
      onFocusCapture={onFilterIntentCapture}
      onInputCapture={onInputCapture}
      onClickCapture={onInteractCapture}
      onKeyDownCapture={onInteractCapture}
    >
      <FilteredCollection collection="watched" title="Watched" entries={entries}>{renderGrid}</FilteredCollection>
    </div>
  );
}

function Playlists({ onBack, onOpen }: { onBack: () => void; onOpen: (id: string, isNew?: boolean) => void }) {
  const playlists = usePlaylists();
  const playlistIds = useMemo(() => playlists.map((p) => p.id), [playlists]);
  const selection = useSelection(playlistIds);
  const scope = useRef<HTMLDivElement>(null);
  const onCreate = useCallback((id: string, fresh?: boolean) => onOpen(id, !!fresh), [onOpen]);
  return (
    <CollectionPage title="Playlists" onBack={onBack} action={playlists.length > 0 && <SelectButton selection={selection} className={buttonClass("glass", false, undefined, "sm")} />}>
      {playlists.length === 0 && <p className="library-hint t-body muted">Group titles into playlists from their page, or start one here.</p>}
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

function PlaylistView({ id, fresh, onClose, backLabel }: { id: string; fresh: boolean; onClose: () => void; backLabel: string }) {
  const playlist = usePlaylists().find((p) => p.id === id);
  const itemIds = useMemo(() => playlist?.items.map((i) => i.id) ?? EMPTY_IDS, [playlist?.items]);
  const selection = useSelection(itemIds);
  const scope = useRef<HTMLDivElement>(null);
  if (!playlist) return null;
  const n = playlist.items.length;
  return (
    <div className="playlist-view">
      <div className="playlist-view-head">
        <BackLink label={backLabel} onClick={onClose} />
        <div className="playlist-view-title">
          <input
            key={playlist.name} className="playlist-name-input t-title2" defaultValue={playlist.name} maxLength={60} aria-label="Playlist name" autoFocus={fresh}
            onFocus={(e) => fresh && e.currentTarget.select()}
            onBlur={(e) => { if (e.target.value.trim()) renamePlaylist(id, e.target.value); else e.target.value = playlist.name; }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              if (e.key === "Escape") { e.stopPropagation(); e.currentTarget.value = playlist.name; e.currentTarget.blur(); }
            }}
          />
          <span className="t-callout faint tabular">{n} {n === 1 ? "title" : "titles"}</span>
          <span className="playlist-view-spacer" />
          {n > 0 && !playlist.packed && <SelectButton selection={selection} className={buttonClass("glass", false, undefined, "sm")} />}
          <ConfirmDeleteButton label="playlist" onConfirm={() => (deletePlaylist(id), onClose())} />
        </div>
      </div>
      {playlist.packed ? (
        <EmptyState>Made with a newer version of Polarity. Update Polarity to see its titles.</EmptyState>
      ) : n === 0 ? (
        <EmptyScene art="cards" title="This playlist is empty">Add titles with the playlist button on their page.</EmptyScene>
      ) : (
        <div ref={scope} style={{ display: "contents" }}>
          <PosterGrid>{playlist.items.map((item) => <PlaylistEntry key={item.id} playlistId={id} item={item} selection={selection} />)}</PosterGrid>
        </div>
      )}
      <TrashFlow
        selection={selection} scope={scope} noun={["title", "titles"]} verb="Remove" title="Remove from Playlist"
        body={(k) => `The selected ${k === 1 ? "title" : "titles"} will be taken out of “${playlist.name}”.`}
        note="Taking a title out of a playlist doesn't take it out of My List or Watched."
        onDelete={(ids) => removeManyFromPlaylist(id, ids)}
      />
    </div>
  );
}

const PlaylistEntry = memo(function PlaylistEntry({
  playlistId,
  item,
  selection,
}: {
  playlistId: string;
  item: PlaylistItem;
  selection: Selection;
}) {
  const shown = usePlaylistItem(item);
  const fallbackItem = useMemo<MetaPreview>(() => ({ id: item.id, type: item.type, name: "" }), [item.id, item.type]);
  return (
    <Selectable id={item.id} label={shown?.name ?? "Title"} selection={selection} className="playlist-entry">
      <PosterCard item={shown ?? fallbackItem} />
      {!selection.selecting && (
        <button className="playlist-remove" aria-label={`Remove ${shown?.name ?? "title"} from playlist`} title="Remove from playlist" onClick={() => removeFromPlaylist(playlistId, item.id)}>
          <Close size={14} strokeWidth={2.5} />
        </button>
      )}
    </Selectable>
  );
});
