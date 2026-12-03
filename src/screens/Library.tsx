import "../styles/screens.css";
import { useMemo, useRef, useState, type ReactNode } from "react";
import { Selectable, SelectButton, TrashFlow, useSelection, type Selection } from "../components/library/Trash";
import { buttonClass } from "../components/ui/Button";
import { FilteredCollection } from "../components/library/CollectionFilters";
import { ConfirmDeleteButton } from "../components/ConfirmDeleteButton";
import { DownloadGlyph } from "../components/DownloadButton";
import { ChevronLeft, ChevronRight, Close, Download, Play, Plus, Trailer } from "../components/icons";
import { PlaylistTile, usePlaylistItem } from "../components/Playlists";
import { PosterCard } from "../components/PosterCard";
import { Card, ProgressBar } from "../components/title/Card";
import { errorMessage } from "../lib/errors";
import { formatRemaining } from "../lib/format";
import { watchedFraction } from "../lib/library";
import { fileKind, fileTitle, forgetRecent, playRecent, useRecentFiles, type RecentFile } from "../lib/localFiles";
import { Row } from "../components/Row";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { localStream, useDownloads, useLeaving, type Download as DownloadRecord } from "../lib/library";
import { DownloadsPage, downloadLine } from "../components/downloads/DownloadsPage";
import { formatBytes } from "../lib/format";
import {
  createPlaylist,
  MAX_PLAYLISTS,
  deletePlaylist,
  deletePlaylists,
  removeFromPlaylist,
  removeManyFromPlaylist,
  renamePlaylist,
  usePlaylists,
  useSavedEntries,
  useWatchedEntries,
  type PlaylistItem,
} from "../lib/library";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useRouter, type Route, useNavigation } from "../lib/router";
import { progressFraction, progressItem } from "../lib/catalog";
import { EmptyScene } from "../components/ui/EmptyScene";
import { EmptyState } from "../components/ui/EmptyState";
import { PosterGrid } from "../components/title/PosterGrid";
import { NewPlaylistTray } from "../components/library/NewPlaylistTray";
import { useFormFactor } from "../lib/ui";

type Collection = Extract<Route, { name: "library-collection" }>["view"];
type Open = { view: Collection } | { view: "playlist"; id: string; fresh: boolean };

/**
 * Your titles, nothing suggested. Laid out like Netflix's My Netflix: Downloads
 * as a panel up top, then a shelf from each collection. A shelf's heading opens
 * the whole collection (route `library-collection`), as Home's do; a playlist
 * opens from there (route `playlist`), so Esc and Back step out one page at a time.
 */
export function Library() {
  const open = useOpen();
  return (
    <div className="scroll">
      <Overview onOpen={open} />
    </div>
  );
}

/** Library's sub-pages go on the navigation stack, like Anime's. */
function useOpen() {
  const { navigate } = useNavigation();
  return (o: Open) => navigate(o.view === "playlist" ? { name: "playlist", id: o.id, fresh: o.fresh } : { name: "library-collection", view: o.view });
}

/** One collection in full. */
export function LibraryCollection({ view }: { view: Collection }) {
  const { back } = useNavigation();
  const open = useOpen();
  return (
    <div className="scroll">
      {view === "saved" && (
        <CollectionPage title="Saved" onBack={back}>
          <Saved />
        </CollectionPage>
      )}
      {view === "watched" && (
        <CollectionPage title="Watched" onBack={back}>
          <WatchedGrid />
        </CollectionPage>
      )}
      {view === "playlists" && <Playlists onBack={back} onOpen={(id, fresh = false) => open({ view: "playlist", id, fresh })} />}
      {view === "downloads" && (
        <CollectionPage title="Downloads" onBack={back}>
          <DownloadsPage />
        </CollectionPage>
      )}
    </div>
  );
}

/** One playlist; its back button names the page it came from. */
export function LibraryPlaylist({ id, fresh }: { id: string; fresh: boolean }) {
  const { back, stack } = useRouter();
  // Where it was opened from (pages pushed on top later don't change it).
  const [backLabel] = useState(() => (stack[stack.length - 2]?.route.name === "library-collection" ? "Playlists" : "Library"));
  return (
    <div className="scroll">
      <PlaylistView id={id} fresh={fresh} onClose={back} backLabel={backLabel} />
    </div>
  );
}

// --- Overview --------------------------------------------------------------------------------

function Overview({ onOpen }: { onOpen: (o: Open) => void }) {
  const { tab } = useNavigation();
  const { data: saved } = useLibrary();
  const { data: history } = useWatchHistory();
  const watching = useWatching();
  const { data: downloads } = useDownloads();
  const playlists = usePlaylists();
  const dl = downloads ?? [];
  const { data: recentFiles = [] } = useRecentFiles();
  const nothing = saved?.length === 0 && history?.length === 0 && playlists.length === 0 && dl.length === 0 && !recentFiles.length;

  return (
    <>
      {/* The tab bar already says where this is: the heading is for screen readers only, as Discover's is. */}
      <h1 className="library-title">Library</h1>
      <DownloadsPanel downloads={dl} onOpen={() => onOpen({ view: "downloads" })} />

      {nothing && (
        <EmptyScene art="shelf" title="Your library is empty" action={{ label: "Find Something to Watch", onClick: () => tab({ name: "home" }) }}>
          Titles you save, download, watch or put in a playlist gather here.
        </EmptyScene>
      )}

      <div className="rows library-rows">
        {!!history?.length && (
          <Row title="Recently Watched" onOpen={() => onOpen({ view: "watched" })}>
            {history.slice(0, 20).map((p) => (
              <PosterCard key={p.metaId} item={progressItem(p)} progress={progressFraction(p)} entry={p} />
            ))}
          </Row>
        )}
        {!!saved?.length && (
          <Row title="Saved" onOpen={() => onOpen({ view: "saved" })}>
            {saved.slice(0, 20).map((item) => (
              <PosterCard key={item.id} item={item} watching={watching.get(item.id)} />
            ))}
          </Row>
        )}
        {/* Always shown, so a first playlist can be started from here. */}
        <Row title="Playlists" onOpen={() => onOpen({ view: "playlists" })}>
          {playlists.map((p) => (
            <PlaylistTile key={p.id} playlist={p} onOpen={() => onOpen({ view: "playlist", id: p.id, fresh: false })} />
          ))}
          {playlists.length < MAX_PLAYLISTS && <NewPlaylistTile onCreate={(id, fresh) => onOpen({ view: "playlist", id, fresh: !!fresh })} />}
        </Row>
        {recentFiles.length > 0 && (
          <Row title="Recent Files" shape="landscape">
            {recentFiles.map((f) => (
              <RecentFileCard key={f.path} file={f} />
            ))}
          </Row>
        )}
      </div>
    </>
  );
}

const count = (n: number, noun: string) => `${n} ${noun}${n === 1 ? "" : "s"}`;

/**
 * Downloads as one panel up top, as on Netflix: a heading that opens the full
 * page, what's on this device inside it, or where downloads will show when
 * there are none yet.
 */
function DownloadsPanel({ downloads, onOpen }: { downloads: DownloadRecord[]; onOpen: () => void }) {
  const finished = downloads.filter((d) => d.state === "done");
  const moving = downloads.length - finished.length;
  const bytes = finished.reduce((n, d) => n + (d.total ?? d.received), 0);
  const detail = moving
    ? `${moving} downloading`
    : finished.length
      ? `${count(finished.length, "video")} · ${formatBytes(bytes)}`
      : "Videos you download appear here.";
  return (
    <section className="library-panel">
      <button className="library-panel-head" onClick={onOpen}>
        <span className="library-panel-icon">
          <Download size={24} />
        </span>
        <span className="library-panel-text">
          <span className="library-panel-title">Downloads</span>
          <span className="library-panel-detail tabular">{detail}</span>
        </span>
        <ChevronRight size={20} className="library-panel-chevron" />
      </button>
      {downloads.length > 0 && (
        <Row shape="landscape">
          {downloads.slice(0, 16).map((d) => (
            <DownloadCard key={d.id} d={d} onOpen={onOpen} />
          ))}
        </Row>
      )}
    </section>
  );
}

/** The last tile among playlists: starts one and opens it with its name ready to type over. */
/** A new playlist: on a phone its name is asked for first (NewPlaylistTray); elsewhere it opens ready to rename. */
function NewPlaylistTile({ onCreate }: { onCreate: (id: string, fresh?: boolean) => void }) {
  const phone = useFormFactor().form === "phone";
  const [naming, setNaming] = useState(false);
  return (
    <>
      <button
        className="card card-poster playlist-tile"
        onClick={() => {
          if (phone) return setNaming(true);
          const p = createPlaylist("New Playlist");
          if (p) onCreate(p.id, true);
        }}
      >
        <div className="card-frame frame-page playlist-new">
          <Plus size={28} />
          <span className="t-callout">New Playlist</span>
        </div>
      </button>
      {phone && <NewPlaylistTray open={naming} onClose={() => setNaming(false)} onCreated={(p) => onCreate(p.id, false)} />}
    </>
  );
}

/** One download on the overview's shelf: plays when it's here, else opens Downloads. */
function DownloadCard({ d, onOpen }: { d: DownloadRecord; onOpen: () => void }) {
  const play = usePlayDownload();
  const leaving = useLeaving(d.id);
  const primaryArt = d.thumbnail ?? d.background ?? d.poster;
  const artFallbacks = [d.background, d.poster].filter((u): u is string => !!u && u !== primaryArt);
  return (
    <Card
      shape="landscape"
      className="download-card"
      art={primaryArt}
      artFallbacks={artFallbacks}
      fallback={<StillPlaceholder />}
      title={d.name}
      detail={downloadLine(d)}
      data-leaving={leaving || undefined}
      onClick={() => (d.state === "done" ? play(d) : onOpen())}
    >
      <div className="card-art-scrim" />
      <span className="download-card-state" data-state={d.state}>
        {d.state === "done" ? <Play size={14} fill="currentColor" /> : <DownloadGlyph d={d} size={18} />}
      </span>
    </Card>
  );
}

/**
 * A video file opened on this device (#204), kept here and never synced: plays from where it stopped,
 * with its folder's other videos as episodes. One that's gone says so; × takes it off the list.
 */
function RecentFileCard({ file }: { file: RecentFile }) {
  const { navigate } = useNavigation();
  const [gone, setGone] = useState<string | null>(null);
  const fraction = file.duration > 0 ? file.position / file.duration : 0;
  const watched = fraction >= watchedFraction();
  const detail = gone ?? [formatBytes(file.size), watched ? "Watched" : fraction > 0.01 ? formatRemaining(file.position, file.duration) : ""].filter(Boolean).join(" · ");
  const open = () =>
    void playRecent(file.path).then(
      (route) => route && navigate(route),
      (e) => setGone(errorMessage(e)),
    );
  return (
    <Card
      shape="landscape"
      className="recent-file-card"
      fallback={
        <span className="recent-file-placeholder" aria-hidden>
          <Trailer size={28} />
        </span>
      }
      title={fileTitle(file.name)}
      detail={detail}
      hint={file.name}
      onClick={open}
      actions={
        <button
          type="button"
          className="recent-file-forget"
          aria-label={`Remove ${file.name} from Recent Files`}
          onClick={(e) => {
            e.stopPropagation();
            void forgetRecent(file.path);
          }}
        >
          <Close size={16} />
        </button>
      }
    >
      <span className="recent-file-kind">{fileKind(file.name)}</span>
      {!gone && !watched && fraction > 0.01 && <ProgressBar fraction={fraction} />}
    </Card>
  );
}

function usePlayDownload() {
  const { navigate } = useNavigation();
  return (d: DownloadRecord) => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) });
}

// --- A whole collection ----------------------------------------------------------------------

function CollectionPage({
  title,
  onBack,
  action,
  children,
}: {
  title: string;
  onBack: () => void;
  /** At the header's end, level with the title. */
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <>
      <header className="screen-header library-page-header">
        <div className="library-page-title">
          <button className="playlist-back t-callout" onClick={onBack}>
            <ChevronLeft size={16} strokeWidth={2.25} />
            Library
          </button>
          <h1 className="t-title1">{title}</h1>
        </div>
        {action}
      </header>
      {children}
    </>
  );
}

/** Title id → the episode last watched, for saved anime shown by their entry with seasons as separate shows (#22). */
function useWatching(): ReadonlyMap<string, string> {
  const { data } = useWatchHistory();
  return useMemo(() => new Map((data ?? []).map((p) => [p.metaId, p.videoId])), [data]);
}

function Saved() {
  const entries = useSavedEntries();
  const watching = useWatching();
  if (entries?.length === 0)
    return (
      <EmptyScene art="shelf" title="Nothing saved yet">
        Titles you save with + on their page appear here.
      </EmptyScene>
    );
  return (
    <FilteredCollection collection="saved" title="Saved" entries={entries}>
      {(items) => (
        <PosterGrid>
          {items?.map((item) => (
            <PosterCard key={item.id} item={item} watching={watching.get(item.id)} />
          ))}
        </PosterGrid>
      )}
    </FilteredCollection>
  );
}

function WatchedGrid() {
  const entries = useWatchedEntries();
  if (entries?.length === 0)
    return (
      <EmptyScene art="tv" title="Nothing watched yet">
        Movies and shows you watch appear here.
      </EmptyScene>
    );
  return (
    <FilteredCollection collection="watched" title="Watched" entries={entries}>
      {(items) => (
        <PosterGrid>
          {items?.map((p) => (
            <PosterCard key={p.metaId} item={progressItem(p)} progress={progressFraction(p)} entry={p} />
          ))}
        </PosterGrid>
      )}
    </FilteredCollection>
  );
}

// --- Playlists -------------------------------------------------------------------------------

/** Every playlist, with Select to delete several at once (components/library/Trash.tsx). */
function Playlists({ onBack, onOpen }: { onBack: () => void; onOpen: (id: string, isNew?: boolean) => void }) {
  const playlists = usePlaylists();
  const selection = useSelection(playlists.map((p) => p.id));
  const scope = useRef<HTMLDivElement>(null);
  return (
    <CollectionPage
      title="Playlists"
      onBack={onBack}
      action={playlists.length > 0 && <SelectButton selection={selection} className={buttonClass("glass", false, undefined, "sm")} />}
    >
      {playlists.length === 0 && (
        <p className="library-hint t-body muted">Group titles into playlists from their page, or start one here.</p>
      )}
      <div ref={scope} style={{ display: "contents" }}>
        <PosterGrid>
          {playlists.map((p) => (
            <Selectable key={p.id} id={p.id} label={p.name} selection={selection}>
              <PlaylistTile playlist={p} onOpen={() => onOpen(p.id)} />
            </Selectable>
          ))}
          {playlists.length < MAX_PLAYLISTS && !selection.selecting && <NewPlaylistTile onCreate={(id, fresh) => onOpen(id, !!fresh)} />}
        </PosterGrid>
      </div>
      <TrashFlow
        selection={selection}
        scope={scope}
        noun={["playlist", "playlists"]}
        verb="Delete"
        title={(n) => (n === 1 ? "Delete Playlist" : "Delete Playlists")}
        body={(n) => (n === 1 ? "The selected playlist will be deleted from this profile." : "The selected playlists will be deleted from this profile.")}
        note="Deleting a playlist doesn't take its titles out of My List or Watched."
        onDelete={deletePlaylists}
      />
    </CollectionPage>
  );
}

function PlaylistView({ id, fresh, onClose, backLabel }: { id: string; fresh: boolean; onClose: () => void; backLabel: string }) {
  const playlist = usePlaylists().find((p) => p.id === id);
  const selection = useSelection(playlist?.items.map((i) => i.id) ?? []);
  const scope = useRef<HTMLDivElement>(null);
  if (!playlist) return null;
  const n = playlist.items.length;

  return (
    <div className="playlist-view">
      <div className="playlist-view-head">
        <button className="playlist-back t-callout" onClick={onClose}>
          <ChevronLeft size={16} strokeWidth={2.25} />
          {backLabel}
        </button>
        <div className="playlist-view-title">
          <input
            key={playlist.name}
            className="playlist-name-input t-title2"
            defaultValue={playlist.name}
            maxLength={60}
            aria-label="Playlist name"
            // A new playlist starts with its name selected, ready to type over.
            autoFocus={fresh}
            onFocus={(e) => fresh && e.currentTarget.select()}
            onBlur={(e) => {
              if (e.target.value.trim()) renamePlaylist(id, e.target.value);
              else e.target.value = playlist.name;
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              if (e.key === "Escape") {
                e.stopPropagation();
                e.currentTarget.value = playlist.name;
                e.currentTarget.blur();
              }
            }}
          />
          <span className="t-callout faint tabular">
            {n} {n === 1 ? "title" : "titles"}
          </span>
          <span className="playlist-view-spacer" />
          {n > 0 && !playlist.packed && <SelectButton selection={selection} className={buttonClass("glass", false, undefined, "sm")} />}
          <ConfirmDeleteButton label="playlist" onConfirm={() => (deletePlaylist(id), onClose())} />
        </div>
      </div>
      {playlist.packed ? (
        <EmptyState>Made with a newer version of Polarity. Update Polarity to see its titles.</EmptyState>
      ) : n === 0 ? (
        <EmptyScene art="cards" title="This playlist is empty">
          Add titles with the playlist button on their page.
        </EmptyScene>
      ) : (
        <div ref={scope} style={{ display: "contents" }}>
          <PosterGrid>
            {playlist.items.map((item) => (
              <PlaylistEntry key={item.id} playlistId={id} item={item} selection={selection} />
            ))}
          </PosterGrid>
        </div>
      )}
      <TrashFlow
        selection={selection}
        scope={scope}
        noun={["title", "titles"]}
        verb="Remove"
        title="Remove from Playlist"
        body={(k) => `The selected ${k === 1 ? "title" : "titles"} will be taken out of “${playlist.name}”.`}
        note="Taking a title out of a playlist doesn't take it out of My List or Watched."
        onDelete={(ids) => removeManyFromPlaylist(id, ids)}
      />
    </div>
  );
}

function PlaylistEntry({ playlistId, item, selection }: { playlistId: string; item: PlaylistItem; selection: Selection }) {
  const shown = usePlaylistItem(item);
  return (
    <Selectable id={item.id} label={shown?.name ?? "Title"} selection={selection} className="playlist-entry">
      <PosterCard item={shown ?? { id: item.id, type: item.type, name: "" }} />
      {/* While selecting, the check stands where this was. */}
      {!selection.selecting && (
        <button
          className="playlist-remove"
          aria-label={`Remove ${shown?.name ?? "title"} from playlist`}
          title="Remove from playlist"
          onClick={() => removeFromPlaylist(playlistId, item.id)}
        >
          <Close size={14} strokeWidth={2.5} />
        </button>
      )}
    </Selectable>
  );
}
