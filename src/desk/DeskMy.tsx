import { memo, Suspense, useCallback, useMemo, useRef, useState, type ReactNode } from "react";
import { Avatar } from "../components/Avatar";
import { Img } from "../components/Img";
import type { EmptyArtName } from "../components/ui/EmptyArt";
import { EmptyScene } from "../components/ui/EmptyScene";
import { Selectable, SelectButton, TrashFlow, useSelection } from "../components/library/Trash";
import { PlaylistTile } from "../components/Playlists";
import { useAccount } from "../lib/account";
import { progressFraction, progressItem } from "../lib/catalog";
import { createPlaylist, deletePlaylists, MAX_PLAYLISTS, useDownloads, usePlaylists, useUpNextContinueWatching } from "../lib/library";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import { cardArtUrl, lazyNamed } from "../lib/ui";
import { IconChevronRight, IconDownload, IconPlus } from "../phone/icons";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { openProfiles } from "./Profiles";
import { ContinueRow, Poster, Row } from "./Rows";

const ImportPlaylistDialog = lazyNamed(() => import("../components/library/ImportPlaylist"), "ImportPlaylistDialog");

/**
 * My Polarity, as Netflix's iPad app has My Netflix: the profile's picture and name in the bar (a click opens
 * Profiles), Downloads as a card across the page, then My List, Continue Watching, what you've watched and your
 * playlists, each with Netflix's quiet box and one button while it's empty.
 */
export const DeskMy = memo(function DeskMy({ chrome }: { chrome: Chrome }) {
  const scroller = useRef<HTMLDivElement>(null);
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const { navigate, tab } = useNavigation();
  const { data: saved } = useLibrary();
  const { data: history } = useWatchHistory();
  const playlists = usePlaylists();
  const watching = useUpNextContinueWatching();
  const [importing, setImporting] = useState(false);
  const [everImported, setEverImported] = useState(false);
  if (importing && !everImported) setEverImported(true);
  // Playlists picked to delete (components/library/Trash.tsx); the row is where their tiles are found.
  const playlistIds = useMemo(() => playlists.map((p) => p.id), [playlists]);
  const selection = useSelection(playlistIds);
  const playlistRow = useRef<HTMLDivElement>(null);
  const watchedItems = useMemo(
    () => (history ? history.slice(0, 30).map((p) => ({ p, item: progressItem(p), fraction: progressFraction(p) })) : null),
    [history],
  );
  const openSaved = useCallback(() => navigate({ name: "library-collection", view: "saved" }), [navigate]);
  const openWatched = useCallback(() => navigate({ name: "library-collection", view: "watched" }), [navigate]);
  const openPlaylists = useCallback(() => navigate({ name: "library-collection", view: "playlists" }), [navigate]);
  const profile = (
    <button type="button" className="dk-my-profile" aria-label="Profiles" onClick={openProfiles}>
      <Avatar id={me?.avatar ?? "guest"} className="dk-my-avatar" />
      <span className="dk-bar-title">{me?.name ?? "Guest"}</span>
      <svg width="16" height="16" viewBox="0 0 14 14" aria-hidden>
        <path d="M2.5 4.8h9L7 9.8z" fill="currentColor" />
      </svg>
    </button>
  );
  return (
    <div className="dk-page dk-my">
      {chrome === "tabs" && <TopBar scroller={scroller} profile={false} lead={profile} />}
      <div className="dk-scroll" ref={scroller}>
        <DownloadsCard />
        <div className="dk-rows">
          {watching.length > 0 && <ContinueRow />}
          {saved?.length ? (
            <Row title="My List" count={saved.length} onMore={openSaved}>
              {saved.slice(0, 30).map((item) => (
                <Poster key={item.id} item={item} />
              ))}
            </Row>
          ) : (
            saved && (
              <Empty title="My List" art="shelf" heading="Save what you want to watch" button="Browse to Add to My List" onClick={() => tab({ name: "home" })}>
                Keep track of the shows and movies you want to watch next.
              </Empty>
            )
          )}
          {watchedItems?.length ? (
            <Row title="Watched" count={history?.length ?? watchedItems.length} onMore={openWatched}>
              {watchedItems.map(({ p, item, fraction }) => (
                <Poster key={p.metaId} item={item} entry={p} progress={fraction} />
              ))}
            </Row>
          ) : (
            history && (
              <Empty title="Watched" art="tv" heading="Nothing watched yet" button="Find Something to Watch" onClick={() => tab({ name: "home" })}>
                We'll keep what you've watched here.
              </Empty>
            )
          )}
          {playlists.length ? (
            <div ref={playlistRow} style={{ display: "contents" }}>
              <Row
                title="Playlists"
                count={playlists.length}
                onMore={openPlaylists}
                action={<SelectButton selection={selection} className="dk-text-btn" />}
              >
                {playlists.map((p) => (
                  <Selectable key={p.id} id={p.id} label={p.name} selection={selection} className="dk-list-pick">
                    <PlaylistTile playlist={p} onOpen={() => navigate({ name: "playlist", id: p.id })} />
                  </Selectable>
                ))}
                {playlists.length < MAX_PLAYLISTS && !selection.selecting && (
                  <button type="button" className="dk-list-card dk-list-new" onClick={() => newPlaylist(navigate)}>
                    <span className="dk-list-mosaic">
                      <IconPlus size={30} stroke={2} />
                    </span>
                    <span className="dk-list-name">New Playlist</span>
                  </button>
                )}
                {playlists.length < MAX_PLAYLISTS && !selection.selecting && (
                  <button type="button" className="dk-list-card dk-list-new" onClick={() => setImporting(true)}>
                    <span className="dk-list-mosaic">
                      <IconDownload size={28} />
                    </span>
                    <span className="dk-list-name">Import Playlist</span>
                  </button>
                )}
              </Row>
              <TrashFlow
                selection={selection}
                scope={playlistRow}
                noun={["playlist", "playlists"]}
                verb="Delete"
                title={(n) => (n === 1 ? "Delete Playlist" : "Delete Playlists")}
                body={(n) => (n === 1 ? "The selected playlist will be deleted from this profile." : "The selected playlists will be deleted from this profile.")}
                note="Deleting a playlist doesn't take its titles out of My List or Watched."
                onDelete={deletePlaylists}
              />
            </div>
          ) : (
            <Empty
              title="Playlists"
              art="cards"
              heading="Make your first playlist"
              button="Make a Playlist"
              onClick={() => newPlaylist(navigate)}
              second={{ label: "Import from Letterboxd", onClick: () => setImporting(true) }}
            >
              Put titles together in your own order, to watch or share.
            </Empty>
          )}
        </div>
      </div>
      {everImported && (
        <Suspense fallback={null}>
          <ImportPlaylistDialog open={importing} onClose={() => setImporting(false)} onCreated={(id) => navigate({ name: "playlist", id })} />
        </Suspense>
      )}
    </div>
  );
});

function newPlaylist(navigate: ReturnType<typeof useNavigation>["navigate"]) {
  const made = createPlaylist("New Playlist");
  if (made) navigate({ name: "playlist", id: made.id, fresh: true });
}

/** A row with nothing in it yet: its name, then a drawing of what goes there and the way to start (EmptyScene). */
function Empty({
  title,
  art,
  heading,
  button,
  onClick,
  second,
  children,
}: {
  title: string;
  art: EmptyArtName;
  heading: string;
  button: string;
  onClick: () => void;
  /** A quieter second way in, under the button. */
  second?: { label: string; onClick: () => void };
  children: ReactNode;
}) {
  return (
    <section className="dk-row">
      <h2 className="dk-row-title">
        <span className="dk-row-name">{title}</span>
      </h2>
      <EmptyScene size="compact" art={art} title={heading} action={{ label: button, onClick }} second={second}>
        {children}
      </EmptyScene>
    </section>
  );
}

/** Netflix's Downloads card: always there, saying what's coming down when something is. */
const DownloadsCard = memo(function DownloadsCard() {
  const { data: downloads } = useDownloads();
  const { navigate } = useNavigation();
  const all = downloads ?? [];
  const active = all.filter((d) => d.state === "downloading" || d.state === "paused");
  const received = active.reduce((n, d) => n + d.received, 0);
  const total = active.reduce((n, d) => n + (d.total ?? 0), 0);
  const fraction = total ? Math.min(1, received / total) : 0;
  const first = active[0];
  const done = all.filter((d) => d.state === "done").length;
  return (
    <button type="button" className="dk-my-dl" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
      {first && (first.poster || first.background) ? (
        <span className="dk-my-dl-art">
          <Img src={cardArtUrl(first.poster ?? first.background, "poster")} alt="" />
        </span>
      ) : (
        <span className="dk-my-dl-glyph">
          <IconDownload size={26} />
        </span>
      )}
      <span className="dk-my-dl-text">
        <strong>Downloads</strong>
        {first ? (
          <>
            <small>{active.length === 1 ? `Downloading ${first.name}` : `Downloading ${active.length} titles`} · {total ? `${Math.round(fraction * 100)}%` : "Starting…"}</small>
            <span className="dk-my-dl-bar">
              <i style={{ transform: `scaleX(${fraction.toFixed(4)})` }} />
            </span>
          </>
        ) : (
          <small>{done ? `${done} ${done === 1 ? "title" : "titles"} ready to watch offline.` : "Shows and movies that you download appear here."}</small>
        )}
      </span>
      <IconChevronRight size={22} />
    </button>
  );
});
