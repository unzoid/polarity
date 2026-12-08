import { memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Selectable, SelectButton, useSelection } from "../components/library/Trash";
import { PlaylistTile } from "../components/Playlists";
import { DownloadsSummaryCard, MyProfileButton, PlaylistTrashFlow, useMyLibrary } from "../components/shared/browseLibrary";
import type { EmptyArtName } from "../components/ui/EmptyArt";
import { EmptyScene } from "../components/ui/EmptyScene";
import { progressFraction, progressItem } from "../lib/catalog";
import { createPlaylist, MAX_PLAYLISTS, useDownloads, watchedFraction } from "../lib/library";
import { openPickForMe } from "../lib/library/picker";
import { computeWatchStats } from "../lib/library/watchStats";
import { lazyNamed } from "../lib/ui";
import { IconDownload, IconPlus } from "../phone/icons";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { openProfiles } from "./Profiles";
import { ContinueRow, Poster, Row } from "./Rows";
import { closeWatchStats, openWatchStats, useWatchStatsOpen, WatchStatsSheet, WatchStatsStrip, type InsightsTitle } from "./WatchStatsSheet";

const ImportPlaylistDialog = lazyNamed(() => import("../components/library/ImportPlaylist"), "ImportPlaylistDialog");

/**
 * My Polarity, as Netflix's iPad app has My Netflix: the profile's picture and name in the bar (a click opens
 * Profiles), Downloads as a card across the page, then My List, Continue Watching, what you've watched and your
 * playlists, each with Netflix's quiet box and one button while it's empty.
 */
export const DeskMy = memo(function DeskMy({ chrome, active = true }: { chrome: Chrome; active?: boolean }) {
  const scroller = useRef<HTMLDivElement>(null);
  const { me, saved, history, playlists, watching, importing, setImporting, navigate, tab } = useMyLibrary();
  const { data: downloads } = useDownloads();
  const insightsOpen = useWatchStatsOpen();
  const [everImported, setEverImported] = useState(false);
  if (importing && !everImported) setEverImported(true);
  useEffect(() => {
    if (!active) closeWatchStats();
  }, [active]);
  useEffect(() => () => closeWatchStats(), []);
  const inProgress = useMemo(() => watching.filter((e) => !e.upNext).map((e) => e.progress), [watching]);
  const stats = useMemo(
    () => computeWatchStats({ history, saved, watching: inProgress, downloads, watchedThreshold: watchedFraction() }),
    [history, saved, inProgress, downloads],
  );
  const openInsights = useCallback(() => openWatchStats(), []);
  const closeInsights = useCallback(() => closeWatchStats(), []);
  const openTitleFromInsights = useCallback(
    (title: InsightsTitle) => {
      closeWatchStats();
      navigate({
        name: "detail",
        type: title.type,
        id: title.id,
        preview: { id: title.id, type: title.type, name: title.name, poster: title.poster, background: title.background },
      });
    },
    [navigate],
  );
  const playlistIds = useMemo(() => playlists.map((p) => p.id), [playlists]);
  const selection = useSelection(playlistIds);
  const playlistRow = useRef<HTMLDivElement>(null);
  const watchedItems = useMemo(
    () => (history ? history.slice(0, 30).map((p) => ({ p, item: progressItem(p), fraction: progressFraction(p) })) : null),
    [history],
  );
  const openSaved = useCallback(() => navigate({ name: "library-collection", view: "saved" }), [navigate]);
  const handlePickForMe = useCallback(() => openPickForMe(), []);
  const openWatched = useCallback(() => navigate({ name: "library-collection", view: "watched" }), [navigate]);
  const openPlaylists = useCallback(() => navigate({ name: "library-collection", view: "playlists" }), [navigate]);
  const makePlaylist = useCallback(() => {
    const made = createPlaylist("New Playlist");
    if (made) navigate({ name: "playlist", id: made.id, fresh: true });
  }, [navigate]);

  return (
    <div className="dk-page dk-my">
      {chrome === "tabs" && <TopBar scroller={scroller} profile={false} lead={<MyProfileButton prefix="dk" me={me} onClick={openProfiles} />} />}
      <div className="dk-scroll" ref={scroller}>
        <DownloadsSummaryCard variant="desk" />
        <WatchStatsStrip stats={stats} titleLevel onOpen={openInsights} />
        <div className="dk-rows">
          <ContinueRow />
          {saved?.length ? (
            <Row
              title="My List"
              count={saved.length}
              onMore={openSaved}
              action={
                saved.length >= 2 ? (
                  <button type="button" className="dk-text-btn" onClick={handlePickForMe}>
                    Pick for me
                  </button>
                ) : undefined
              }
            >
              {saved.slice(0, 30).map((item) => <Poster key={item.id} item={item} />)}
            </Row>
          ) : saved && (
            <Empty title="My List" art="shelf" heading="Save what you want to watch" button="Browse to Add to My List" onClick={() => tab({ name: "home" })}>
              Keep track of the shows and movies you want to watch next.
            </Empty>
          )}
          {watchedItems?.length ? (
            <Row title="Watched" count={history?.length ?? watchedItems.length} onMore={openWatched}>
              {watchedItems.map(({ p, item, fraction }) => (
                <Poster key={p.metaId} item={item} entry={p} progress={fraction} />
              ))}
            </Row>
          ) : history && (
            <Empty title="Watched" art="tv" heading="Nothing watched yet" button="Find Something to Watch" onClick={() => tab({ name: "home" })}>
              We'll keep what you've watched here.
            </Empty>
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
                  <>
                    <button type="button" className="dk-list-card dk-list-new" onClick={makePlaylist}>
                      <span className="dk-list-mosaic"><IconPlus size={30} stroke={2} /></span><span className="dk-list-name">New Playlist</span>
                    </button>
                    <button type="button" className="dk-list-card dk-list-new" onClick={() => setImporting(true)}>
                      <span className="dk-list-mosaic"><IconDownload size={28} /></span><span className="dk-list-name">Import Playlist</span>
                    </button>
                  </>
                )}
              </Row>
              <PlaylistTrashFlow selection={selection} scope={playlistRow} />
            </div>
          ) : (
            <Empty title="Playlists" art="cards" heading="Make your first playlist" button="Make a Playlist" onClick={makePlaylist} second={{ label: "Import from Letterboxd", onClick: () => setImporting(true) }}>
              Put titles together in your own order, to watch or share.
            </Empty>
          )}
        </div>
      </div>
      {insightsOpen && (
        <WatchStatsSheet
          open={insightsOpen}
          history={history}
          watching={inProgress}
          saved={saved}
          downloads={downloads}
          watchedThreshold={watchedFraction()}
          profileName={me?.name}
          onClose={closeInsights}
          onOpenTitle={openTitleFromInsights}
        />
      )}
      {everImported && (
        <Suspense fallback={null}>
          <ImportPlaylistDialog open={importing} onClose={() => setImporting(false)} onCreated={(id) => navigate({ name: "playlist", id })} />
        </Suspense>
      )}
    </div>
  );
});

function Empty({ title, art, heading, button, onClick, second, children }: {
  title: string; art: EmptyArtName; heading: string; button: string; onClick: () => void; second?: { label: string; onClick: () => void }; children: ReactNode;
}) {
  return (
    <section className="dk-row">
      <h2 className="dk-row-title"><span className="dk-row-name">{title}</span></h2>
      <EmptyScene size="compact" art={art} title={heading} action={{ label: button, onClick }} second={second}>{children}</EmptyScene>
    </section>
  );
}
