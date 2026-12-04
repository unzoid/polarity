import type { Playlist, PlaylistItem } from "../lib/library";
import { useMeta } from "../lib/net";
import type { MetaPreview } from "../lib/types";
import { PlaylistIcon } from "./icons";
import { Img } from "./Img";
import { PlaylistChecklist, usePlaylistChecklist } from "./title/PlaylistChecklist";
import { buttonClass } from "./ui/Button";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "./ui/Popover";
import { Tip } from "./ui/Tooltip";

export function usePlaylistItem(item: PlaylistItem): MetaPreview | undefined {
  const known = !!(item.name && item.poster);
  const { data } = useMeta(item.type, item.id, !known);
  if (known) return { id: item.id, type: item.type, name: item.name!, poster: item.poster };
  return data ?? (item.name ? { id: item.id, type: item.type, name: item.name } : undefined);
}

export function PlaylistButton({ item }: { item: MetaPreview }) {
  const { inAny } = usePlaylistChecklist(item);
  return (
    <PopoverRoot>
      <Tip content="Add to playlist" side="top">
        <PopoverTrigger className={buttonClass("glass", true)} aria-label="Add to playlist" data-active={inAny || undefined}><PlaylistIcon size={20} /></PopoverTrigger>
      </Tip>
      <PopoverPopup sideOffset={8} align="center" collisionPadding={12} className="playlist-menu">
        <p className="playlist-menu-title">Save to playlist</p>
        <PlaylistChecklist item={item} look="popover" />
      </PopoverPopup>
    </PopoverRoot>
  );
}

function CoverPoster({ item, className = "" }: { item: PlaylistItem; className?: string }) {
  const shown = usePlaylistItem(item);
  return shown?.poster ? <Img src={shown.poster} alt="" className={className} /> : <span className={`playlist-fan-blank ${className}`} />;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function playlistSummary(items: PlaylistItem[]) {
  if (!items.length) return "Empty";
  const movies = items.filter((i) => i.type === "movie").length;
  const shows = items.filter((i) => i.type === "series").length;
  if (movies && shows) return `${plural(movies, "movie", "movies")} · ${plural(shows, "show", "shows")}`;
  return movies === items.length ? plural(movies, "movie", "movies") : shows === items.length ? plural(shows, "show", "shows") : plural(items.length, "title", "titles");
}

export function PlaylistTile({ playlist, onOpen }: { playlist: Playlist; onOpen: () => void }) {
  const covers = playlist.items.slice(0, 3);
  const summary = playlistSummary(playlist.items);
  return (
    <button className="card card-poster playlist-tile" onClick={onOpen} aria-label={`${playlist.name}, ${summary}`}>
      <div className={covers.length ? "card-frame playlist-cover" : "card-frame frame-page playlist-cover"}>
        <div className="playlist-cover-art">
          {covers.length ? (
            <>
              <CoverPoster item={covers[0]} className="playlist-cover-wash" />
              <div className="playlist-fan" data-count={covers.length}>{covers.map((i) => <CoverPoster key={i.id} item={i} />)}</div>
            </>
          ) : (
            <PlaylistIcon size={40} className="playlist-cover-icon" />
          )}
        </div>
        <div className="playlist-cover-label">
          <span className="playlist-cover-name">{playlist.name}</span>
          <span className="playlist-cover-meta tabular">{summary}</span>
        </div>
      </div>
    </button>
  );
}
