import { useRef, type ReactNode } from "react";
import { ImportPlaylistDialog } from "../components/library/ImportPlaylist";
import { Selectable, SelectButton, useSelection } from "../components/library/Trash";
import { PlaylistTile } from "../components/Playlists";
import { DownloadsSummaryCard, MyProfileButton, PlaylistTrashFlow, useMyLibrary } from "../components/shared/browseLibrary";
import type { EmptyArtName } from "../components/ui/EmptyArt";
import { EmptyScene } from "../components/ui/EmptyScene";
import { progressFraction, progressItem } from "../lib/catalog";
import { createPlaylist, MAX_PLAYLISTS } from "../lib/library";
import { IconDownload, IconPlus } from "../phone/icons";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { openProfiles } from "./Profiles";
import { ContinueRow, Poster, Row } from "./Rows";

export function DeskMy({ chrome }: { chrome: Chrome }) {
  const scroller = useRef<HTMLDivElement>(null);
  const { me, saved, history, playlists, watching, importing, setImporting, navigate, tab } = useMyLibrary();
  const selection = useSelection(playlists.map((p) => p.id));
  const playlistRow = useRef<HTMLDivElement>(null);
  const makePlaylist = () => { const made = createPlaylist("New Playlist"); if (made) navigate({ name: "playlist", id: made.id, fresh: true }); };

  return (
    <div className="dk-page dk-my">
      {chrome === "tabs" && <TopBar scroller={scroller} profile={false} lead={<MyProfileButton prefix="dk" me={me} onClick={openProfiles} />} />}
      <div className="dk-scroll" ref={scroller}>
        <DownloadsSummaryCard variant="desk" />
        <div className="dk-rows">
          {watching.length > 0 && <ContinueRow />}
          {saved?.length ? (
            <Row title="My List" count={saved.length} onMore={() => navigate({ name: "library-collection", view: "saved" })}>
              {saved.slice(0, 30).map((item) => <Poster key={item.id} item={item} />)}
            </Row>
          ) : saved && (
            <Empty title="My List" art="shelf" heading="Save what you want to watch" button="Browse to Add to My List" onClick={() => tab({ name: "home" })}>
              Keep track of the shows and movies you want to watch next.
            </Empty>
          )}
          {history?.length ? (
            <Row title="Watched" count={history.length} onMore={() => navigate({ name: "library-collection", view: "watched" })}>
              {history.slice(0, 30).map((p) => <Poster key={p.metaId} item={progressItem(p)} entry={p} progress={progressFraction(p)} />)}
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
                onMore={() => navigate({ name: "library-collection", view: "playlists" })}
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
      <ImportPlaylistDialog open={importing} onClose={() => setImporting(false)} onCreated={(id) => navigate({ name: "playlist", id })} />
    </div>
  );
}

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
