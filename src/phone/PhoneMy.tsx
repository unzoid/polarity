import { memo, useCallback, useMemo, useRef, useState } from "react";
import { Avatar } from "../components/Avatar";
import { Img } from "../components/Img";
import { ImportPlaylistDialog } from "../components/library/ImportPlaylist";
import { openProfileSheet } from "../components/ProfileMenu";
import { useAccount } from "../lib/account";
import { progressFraction, progressItem } from "../lib/catalog";
import { NewPlaylistTray } from "../components/library/NewPlaylistTray";
import { MAX_PLAYLISTS, useDownloads, usePlaylists, type Playlist } from "../lib/library";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import { cardArtUrl, sizedArt } from "../lib/ui";
import { TabHeader } from "./Header";
import { BrandMark, IconChevronRight, IconDownload, IconPlus } from "./icons";
import { Poster, Row } from "./Rows";
import { ContinueRow } from "../components/ContinueRow";

/**
 * My Polarity: the profile in the bar (a tap opens Profiles; Downloads and the bell sit beside it as on every tab),
 * then what's yours: anything coming down right now, Continue Watching, My List, what you've watched and your
 * playlists. With nothing yet, one quiet note and a way to Home.
 */
export const PhoneMy = memo(function PhoneMy() {
  const scroller = useRef<HTMLDivElement>(null);
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const { navigate, tab } = useNavigation();
  const { data: saved } = useLibrary();
  const { data: history } = useWatchHistory();
  const playlists = usePlaylists();
  const empty = saved?.length === 0 && history?.length === 0 && playlists.length === 0;
  const [importing, setImporting] = useState(false);
  const [everImporting, setEverImporting] = useState(false);

  const savedItems = useMemo(() => saved?.slice(0, 24), [saved]);
  const watchedItems = useMemo(
    () => history?.slice(0, 24).map((p) => ({ p, item: progressItem(p), progress: progressFraction(p) })),
    [history],
  );

  const onMoreSaved = useCallback(() => navigate({ name: "library-collection", view: "saved" }), [navigate]);
  const onMoreWatched = useCallback(() => navigate({ name: "library-collection", view: "watched" }), [navigate]);
  const onMorePlaylists = useCallback(() => navigate({ name: "library-collection", view: "playlists" }), [navigate]);
  const openPlaylist = useCallback((id: string) => navigate({ name: "playlist", id }), [navigate]);
  const onPlaylistMade = useCallback((p: Playlist) => navigate({ name: "playlist", id: p.id, fresh: false }), [navigate]);
  const openImport = useCallback(() => {
    setEverImporting(true);
    setImporting(true);
  }, []);
  const closeImport = useCallback(() => setImporting(false), []);
  const goHome = useCallback(() => tab({ name: "home" }), [tab]);

  const profileLead = useMemo(
    () => (
      <button type="button" className="ph-my-profile" aria-label="Profiles" onClick={openProfileSheet}>
        <Avatar id={me?.avatar ?? "guest"} className="ph-my-avatar" />
        <span className="ph-head-name">{me?.name ?? "Guest"}</span>
        <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
          <path d="M2.5 4.8h9L7 9.8z" fill="currentColor" />
        </svg>
      </button>
    ),
    [me?.avatar, me?.name],
  );

  return (
    <div className="ph-tab-page ph-my">
      <TabHeader scroller={scroller} lead={profileLead}>
        {null}
      </TabHeader>
      <div className="ph-scroll" ref={scroller}>
        <Downloading />
        {empty ? (
          <div className="ph-my-empty">
            {/* Three empty poster frames, fanned: the shelf that fills up. */}
            <svg className="ph-my-art" width="132" height="96" viewBox="0 0 132 96" fill="none" aria-hidden>
              <rect x="10" y="20" width="44" height="64" rx="6" transform="rotate(-10 32 52)" stroke="currentColor" strokeOpacity="0.3" strokeWidth="1.5" />
              <rect x="78" y="20" width="44" height="64" rx="6" transform="rotate(10 100 52)" stroke="currentColor" strokeOpacity="0.3" strokeWidth="1.5" />
              <rect x="42" y="12" width="48" height="70" rx="6" fill="var(--bg)" stroke="currentColor" strokeOpacity="0.7" strokeWidth="1.5" />
              <path d="M66 39v18M57 48h18" stroke="currentColor" strokeOpacity="0.7" strokeWidth="1.6" strokeLinecap="round" />
            </svg>
            <h2>Make it yours</h2>
            <p>Add titles to My List, start watching or make a playlist, and they'll gather here.</p>
            <button type="button" className="ph-btn ph-btn-white" onClick={goHome}>
              Find Something to Watch
            </button>
          </div>
        ) : (
          <div className="ph-rows">
            <ContinueRow />
            {!!savedItems?.length && (
              <Row title="My List" count={saved?.length} onMore={onMoreSaved}>
                {savedItems.map((item) => (
                  <Poster key={item.id} item={item} />
                ))}
              </Row>
            )}
            {!!watchedItems?.length && (
              <Row title="Watched" count={history?.length} onMore={onMoreWatched}>
                {watchedItems.map(({ p, item, progress }) => (
                  <Poster key={p.metaId} item={item} entry={p} progress={progress} />
                ))}
              </Row>
            )}
            <Row title="Playlists" count={playlists.length || undefined} onMore={playlists.length ? onMorePlaylists : undefined}>
              {playlists.map((p) => (
                <PlaylistCard key={p.id} playlist={p} onOpen={openPlaylist} />
              ))}
              {playlists.length < MAX_PLAYLISTS && <NewPlaylist onMade={onPlaylistMade} />}
              {playlists.length < MAX_PLAYLISTS && (
                <button type="button" className="ph-list-card ph-list-new" onClick={openImport}>
                  <span className="ph-list-mosaic">
                    <span className="ph-list-plus">
                      <IconDownload size={24} />
                    </span>
                  </span>
                  <span className="ph-list-name">Import Playlist</span>
                </button>
              )}
            </Row>
          </div>
        )}
      </div>
      {everImporting && <ImportPlaylistDialog open={importing} onClose={closeImport} onCreated={openPlaylist} />}
    </div>
  );
});

/** What's coming down now, as one card: how many, how far along, the first one's art. Nothing when nothing is. */
const Downloading = memo(function Downloading() {
  const { data: downloads } = useDownloads();
  const { navigate } = useNavigation();
  const active = useMemo(() => (downloads ?? []).filter((d) => d.state === "downloading" || d.state === "paused"), [downloads]);
  if (!active.length) return null;
  const received = active.reduce((n, d) => n + d.received, 0);
  const total = active.reduce((n, d) => n + (d.total ?? 0), 0);
  const fraction = total ? Math.min(1, received / total) : 0;
  const first = active[0];
  return (
    <button type="button" className="ph-my-dl" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
      <span className="ph-my-dl-art">{(first.poster || first.background) && <Img src={cardArtUrl(first.poster ?? first.background, "poster")} alt="" />}</span>
      <span className="ph-my-dl-text">
        <strong>{active.length === 1 ? `Downloading ${first.name}` : `Downloading ${active.length} titles`}</strong>
        <span className="ph-my-dl-bar">
          <i style={{ transform: `scaleX(${fraction.toFixed(4)})` }} />
        </span>
        <small>{total ? `${Math.round(fraction * 100)}%` : "Starting…"}</small>
      </span>
      <IconChevronRight size={18} />
    </button>
  );
});

/** A playlist as a poster-sized tile: its first four titles' posters as a mosaic, its name and size under it. */
const PlaylistCard = memo(function PlaylistCard({ playlist, onOpen }: { playlist: Playlist; onOpen: (id: string) => void }) {
  const posters = useMemo(() => playlist.items.map((i) => i.poster).filter((p): p is string => !!p).slice(0, 4), [playlist.items]);
  const handleClick = useCallback(() => onOpen(playlist.id), [onOpen, playlist.id]);
  return (
    <button type="button" className="ph-list-card" onClick={handleClick} aria-label={`${playlist.name}, ${playlist.items.length} titles`}>
      <span className="ph-list-mosaic" data-n={posters.length}>
        {posters.length ? posters.map((p, i) => <Img key={i} src={sizedArt(p, "w185")} alt="" loading="lazy" decoding="async" />) : <BrandMark size={30} />}
      </span>
      <span className="ph-list-name">{playlist.name}</span>
      <span className="ph-list-count">
        {playlist.items.length} {playlist.items.length === 1 ? "title" : "titles"}
      </span>
    </button>
  );
});

/** New Playlist: asks for its name in a tray, then opens it. */
const NewPlaylist = memo(function NewPlaylist({ onMade }: { onMade: (p: Playlist) => void }) {
  const [naming, setNaming] = useState(false);
  const [everNaming, setEverNaming] = useState(false);
  const open = useCallback(() => {
    setEverNaming(true);
    setNaming(true);
  }, []);
  const close = useCallback(() => setNaming(false), []);
  return (
    <>
      <button type="button" className="ph-list-card ph-list-new" onClick={open}>
        <span className="ph-list-mosaic">
          <span className="ph-list-plus">
            <IconPlus size={26} stroke={2} />
          </span>
        </span>
        <span className="ph-list-name">New Playlist</span>
      </button>
      {everNaming && <NewPlaylistTray open={naming} onClose={close} onCreated={onMade} />}
    </>
  );
});
