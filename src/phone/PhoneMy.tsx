import { useRef, useState } from "react";
import { ContinueRow } from "../components/ContinueRow";
import { Img } from "../components/Img";
import { ImportPlaylistDialog } from "../components/library/ImportPlaylist";
import { NewPlaylistTray } from "../components/library/NewPlaylistTray";
import { openProfileSheet } from "../components/ProfileMenu";
import { DownloadsSummaryCard, MyProfileButton, useMyLibrary } from "../components/shared/browseLibrary";
import { progressFraction, progressItem } from "../lib/catalog";
import { MAX_PLAYLISTS, type Playlist } from "../lib/library";
import { cardArtUrl } from "../lib/ui";
import { TabHeader } from "./Header";
import { BrandMark, IconDownload, IconPlus } from "./icons";
import { Poster, Row } from "./Rows";

export function PhoneMy() {
  const scroller = useRef<HTMLDivElement>(null);
  const { me, saved, history, playlists, importing, setImporting, navigate, tab } = useMyLibrary();
  const [naming, setNaming] = useState(false);
  const empty = saved?.length === 0 && history?.length === 0 && playlists.length === 0;
  return (
    <div className="ph-tab-page ph-my">
      <TabHeader scroller={scroller} lead={<MyProfileButton prefix="ph" me={me} onClick={openProfileSheet} />}>{null}</TabHeader>
      <div className="ph-scroll" ref={scroller}>
        <DownloadsSummaryCard variant="phone" />
        {empty ? (
          <div className="ph-my-empty">
            <svg className="ph-my-art" width="132" height="96" viewBox="0 0 132 96" fill="none" aria-hidden>
              <rect x="10" y="20" width="44" height="64" rx="6" transform="rotate(-10 32 52)" stroke="currentColor" strokeOpacity="0.3" strokeWidth="1.5" />
              <rect x="78" y="20" width="44" height="64" rx="6" transform="rotate(10 100 52)" stroke="currentColor" strokeOpacity="0.3" strokeWidth="1.5" />
              <rect x="42" y="12" width="48" height="70" rx="6" fill="var(--bg)" stroke="currentColor" strokeOpacity="0.7" strokeWidth="1.5" />
              <path d="M66 39v18M57 48h18" stroke="currentColor" strokeOpacity="0.7" strokeWidth="1.6" strokeLinecap="round" />
            </svg>
            <h2>Make it yours</h2>
            <p>Add titles to My List, start watching or make a playlist, and they'll gather here.</p>
            <button type="button" className="ph-btn ph-btn-white" onClick={() => tab({ name: "home" })}>Find Something to Watch</button>
          </div>
        ) : (
          <div className="ph-rows">
            <ContinueRow />
            {!!saved?.length && (
              <Row title="My List" count={saved.length} onMore={() => navigate({ name: "library-collection", view: "saved" })}>
                {saved.slice(0, 24).map((item) => <Poster key={item.id} item={item} />)}
              </Row>
            )}
            {!!history?.length && (
              <Row title="Watched" count={history.length} onMore={() => navigate({ name: "library-collection", view: "watched" })}>
                {history.slice(0, 24).map((p) => <Poster key={p.metaId} item={progressItem(p)} entry={p} progress={progressFraction(p)} />)}
              </Row>
            )}
            <Row title="Playlists" count={playlists.length || undefined} onMore={playlists.length ? () => navigate({ name: "library-collection", view: "playlists" }) : undefined}>
              {playlists.map((p) => <PlaylistCard key={p.id} playlist={p} onOpen={() => navigate({ name: "playlist", id: p.id })} />)}
              {playlists.length < MAX_PLAYLISTS && (
                <>
                  <button type="button" className="ph-list-card ph-list-new" onClick={() => setNaming(true)}>
                    <span className="ph-list-mosaic"><span className="ph-list-plus"><IconPlus size={26} stroke={2} /></span></span>
                    <span className="ph-list-name">New Playlist</span>
                  </button>
                  <button type="button" className="ph-list-card ph-list-new" onClick={() => setImporting(true)}>
                    <span className="ph-list-mosaic"><span className="ph-list-plus"><IconDownload size={24} /></span></span>
                    <span className="ph-list-name">Import Playlist</span>
                  </button>
                </>
              )}
            </Row>
          </div>
        )}
      </div>
      <NewPlaylistTray open={naming} onClose={() => setNaming(false)} onCreated={(p) => navigate({ name: "playlist", id: p.id, fresh: false })} />
      <ImportPlaylistDialog open={importing} onClose={() => setImporting(false)} onCreated={(id) => navigate({ name: "playlist", id })} />
    </div>
  );
}

function PlaylistCard({ playlist, onOpen }: { playlist: Playlist; onOpen: () => void }) {
  const posters = playlist.items.map((i) => i.poster).filter((p): p is string => !!p).slice(0, 4);
  return (
    <button type="button" className="ph-list-card" onClick={onOpen} aria-label={`${playlist.name}, ${playlist.items.length} titles`}>
      <span className="ph-list-mosaic" data-n={posters.length}>
        {posters.length ? posters.map((p, i) => <Img key={i} src={cardArtUrl(p, "poster")} alt="" loading="lazy" />) : <BrandMark size={30} />}
      </span>
      <span className="ph-list-name">{playlist.name}</span>
      <span className="ph-list-count">{playlist.items.length} {playlist.items.length === 1 ? "title" : "titles"}</span>
    </button>
  );
}
