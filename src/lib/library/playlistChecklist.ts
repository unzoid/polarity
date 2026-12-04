import type { Playlist } from "./playlists";

export interface PlaylistRow { id: string; name: string; count: number; has: boolean; }

export const playlistRows = (playlists: Playlist[], itemId: string): PlaylistRow[] =>
  playlists.filter((p) => !p.packed).map((p) => ({ id: p.id, name: p.name, count: p.items.length, has: p.items.some((i) => i.id === itemId) }));

export const inAnyPlaylist = (playlists: Playlist[], itemId: string) => playlists.some((p) => p.items.some((i) => i.id === itemId));

export function freshPlaylistName(taken: string[]) {
  const names = new Set(taken);
  for (let n = 1; ; n++) {
    const label = n === 1 ? "New Playlist" : `New Playlist ${n}`;
    if (!names.has(label)) return label;
  }
}
