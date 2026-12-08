import { memo, useCallback, useMemo, useRef, useState } from "react";
import { ContinueRow } from "../components/ContinueRow";
import { Img } from "../components/Img";
import { ImportPlaylistDialog } from "../components/library/ImportPlaylist";
import { NewPlaylistTray } from "../components/library/NewPlaylistTray";
import { openProfileSheet } from "../components/ProfileMenu";
import { DownloadsSummaryCard, MyProfileButton, useMyLibrary } from "../components/shared/browseLibrary";
import { progressFraction, progressItem } from "../lib/catalog";
import { useT } from "../lib/i18n";
import { MAX_PLAYLISTS, type Playlist } from "../lib/library";
import { sizedArt } from "../lib/ui";
import { TabHeader } from "./Header";
import { BrandMark, IconDownload, IconPlus } from "./icons";
import { Poster, Row } from "./Rows";

/**
 * My Polarity: the profile in the bar (a tap opens Profiles; Downloads and the bell sit beside it as on every tab),
 * then what's yours: anything coming down right now, Continue Watching, My List, what you've watched and your
 * playlists. With nothing yet, one quiet note and a way to Home.
 */
export const PhoneMy = memo(function PhoneMy() {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const { me, saved, history, playlists, importing, setImporting, navigate, tab } = useMyLibrary();
  const [naming, setNaming] = useState(false);
  const [everNaming, setEverNaming] = useState(false);
  const [everImporting, setEverImporting] = useState(false);
  const empty = saved?.length === 0 && history?.length === 0 && playlists.length === 0;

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
  const openNaming = useCallback(() => {
    setEverNaming(true);
    setNaming(true);
  }, []);
  const closeNaming = useCallback(() => setNaming(false), []);
  const openImport = useCallback(() => {
    setEverImporting(true);
    setImporting(true);
  }, [setImporting]);
  const closeImport = useCallback(() => setImporting(false), [setImporting]);
  const goHome = useCallback(() => tab({ name: "home" }), [tab]);

  const profileLead = useMemo(() => <MyProfileButton prefix="ph" me={me} onClick={openProfileSheet} />, [me]);

  return (
    <div className="ph-tab-page ph-my">
      <TabHeader scroller={scroller} lead={profileLead}>
        {null}
      </TabHeader>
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
            <h2>{t("library.phoneEmptyTitle")}</h2>
            <p>{t("library.phoneEmptyBody")}</p>
            <button type="button" className="ph-btn ph-btn-white" onClick={goHome}>
              {t("library.findSomethingToWatch")}
            </button>
            <div className="ph-my-empty-actions">
              <button type="button" className="ph-btn" onClick={openNaming}>
                <IconPlus size={20} stroke={2} />
                {t("library.playlist.newTitle")}
              </button>
              <button type="button" className="ph-btn" onClick={openImport}>
                <IconDownload size={19} />
                {t("library.playlist.import")}
              </button>
            </div>
          </div>
        ) : (
          <div className="ph-rows">
            <ContinueRow />
            {!!savedItems?.length && (
              <Row title={t("library.myList")} count={saved?.length} onMore={onMoreSaved}>
                {savedItems.map((item) => (
                  <Poster key={item.id} item={item} />
                ))}
              </Row>
            )}
            {!!watchedItems?.length && (
              <Row title={t("library.watched")} count={history?.length} onMore={onMoreWatched}>
                {watchedItems.map(({ p, item, progress }) => (
                  <Poster key={p.metaId} item={item} entry={p} progress={progress} />
                ))}
              </Row>
            )}
            <Row title={t("library.playlists")} count={playlists.length || undefined} onMore={playlists.length ? onMorePlaylists : undefined}>
              {playlists.map((p) => (
                <PlaylistCard key={p.id} playlist={p} onOpen={openPlaylist} />
              ))}
              {playlists.length < MAX_PLAYLISTS && (
                <>
                  <button type="button" className="ph-list-card ph-list-new" onClick={openNaming}>
                    <span className="ph-list-mosaic">
                      <span className="ph-list-plus">
                        <IconPlus size={26} stroke={2} />
                      </span>
                    </span>
                    <span className="ph-list-name">{t("library.playlist.newTitle")}</span>
                  </button>
                  <button type="button" className="ph-list-card ph-list-new" onClick={openImport}>
                    <span className="ph-list-mosaic">
                      <span className="ph-list-plus">
                        <IconDownload size={24} />
                      </span>
                    </span>
                    <span className="ph-list-name">{t("library.playlist.import")}</span>
                  </button>
                </>
              )}
            </Row>
          </div>
        )}
      </div>
      {everNaming && <NewPlaylistTray open={naming} onClose={closeNaming} onCreated={onPlaylistMade} />}
      {everImporting && <ImportPlaylistDialog open={importing} onClose={closeImport} onCreated={openPlaylist} />}
    </div>
  );
});

/** A playlist as a poster-sized tile: its first four titles' posters as a mosaic, its name and size under it. */
const PlaylistCard = memo(function PlaylistCard({ playlist, onOpen }: { playlist: Playlist; onOpen: (id: string) => void }) {
  const t = useT();
  const posters = useMemo(() => playlist.items.map((i) => i.poster).filter((p): p is string => !!p).slice(0, 4), [playlist.items]);
  const handleClick = useCallback(() => onOpen(playlist.id), [onOpen, playlist.id]);
  const countText = t("library.itemCount", { count: playlist.items.length });
  return (
    <button type="button" className="ph-list-card" onClick={handleClick} aria-label={t("library.playlist.tileAria", { name: playlist.name, summary: countText })}>
      <span className="ph-list-mosaic" data-n={posters.length}>
        {posters.length ? posters.map((p, i) => <Img key={i} src={sizedArt(p, "w185")} alt="" loading="lazy" decoding="async" />) : <BrandMark size={30} />}
      </span>
      <span className="ph-list-name">{playlist.name}</span>
      <span className="ph-list-count">{countText}</span>
    </button>
  );
});
