import { contentType, count, isRecord, listOf, num, str } from "../parse";
import type { LibraryItem, Progress } from "../types";
import { parseJson } from "./_shared";
import type { AnimeLink } from "./identity";
import { MAX_PLAYLIST_ITEMS, readPlaylistItem, type Playlist, type PlaylistItem } from "./playlists";

export const EXPORT_APP = "polarity";
export const EXPORT_VERSION = 1;

export interface ExportPlaylist { id: string; name: string; updatedAt: number; items: PlaylistItem[]; }
export interface ExportImported { library: number; progress: number; links: number; playlists: number; }
export interface PolarityExport {
  version: number; exportedAt: number; library: LibraryItem[]; progress: Progress[];
  animeLinks: AnimeLink[]; playlists: ExportPlaylist[]; unreadable: number;
}
export interface ImportDeps {
  importAnimeLinks: (links: AnimeLink[]) => Promise<number>;
  importLibrary: (library: LibraryItem[], progress: Progress[]) => Promise<{ library: number; progress: number }>;
  importPlaylists: (playlists: ExportPlaylist[]) => number;
}

export class ExportError extends Error {}

const rec = <T>(fn: (v: Record<string, unknown>) => T | undefined) => (v: unknown) => (isRecord(v) ? fn(v) : undefined);

const readItem = rec<LibraryItem>((v) => {
  const [id, type, name, addedAt, poster] = [str(v.id), contentType(v.type), str(v.name), count(v.addedAt), str(v.poster)];
  return id && type && name !== undefined && addedAt !== undefined ? { id, type, name, addedAt, ...(poster && { poster }) } : undefined;
});

const readProgress = rec<Progress>((v) => {
  const [metaId, videoId, type, name] = [str(v.metaId), str(v.videoId), contentType(v.type), str(v.name)];
  const [position, duration, updatedAt] = [num(v.position), num(v.duration), count(v.updatedAt)];
  if (!metaId || !videoId || !type || name === undefined || position === undefined || duration === undefined || updatedAt === undefined) return;
  const [poster, background, episodeTitle, season, episode] = [str(v.poster), str(v.background), str(v.episodeTitle), count(v.season), count(v.episode)];
  return {
    metaId, videoId, type, name, position, duration, updatedAt,
    ...(poster && { poster }), ...(background && { background }), ...(episodeTitle && { episodeTitle }),
    ...(season !== undefined && { season }), ...(episode !== undefined && { episode }),
  };
});

const readLink = rec<AnimeLink>((v) => {
  if (v.removed === true) return;
  const [canonical, anilist, updatedAt, mal, kitsu] = [str(v.canonical), count(v.anilist), count(v.updatedAt), count(v.mal), count(v.kitsu)];
  return canonical && anilist !== undefined && updatedAt !== undefined
    ? { canonical, anilist, updatedAt, ...(mal !== undefined && { mal }), ...(kitsu !== undefined && { kitsu }) }
    : undefined;
});

const readPlaylist = rec<ExportPlaylist>((v) => {
  const [id, name, updatedAt] = [str(v.id), str(v.name), count(v.updatedAt)];
  return id && name !== undefined && updatedAt !== undefined
    ? { id, name, updatedAt, items: listOf(v.items, readPlaylistItem).slice(0, MAX_PLAYLIST_ITEMS) }
    : undefined;
});

export function readPolarityExport(text: string): PolarityExport {
  const v = parseJson(text, "This isn't a Polarity export: the file isn't JSON.", ExportError);
  if (!isRecord(v) || v.app !== EXPORT_APP) throw new ExportError("This isn't a Polarity export.");
  const version = count(v.version);
  if (version === undefined || version < 1) throw new ExportError("This Polarity export has no version Polarity knows.");
  if (version > EXPORT_VERSION) throw new ExportError("This export is from a newer version of Polarity. Update Polarity to import it.");
  if (!Array.isArray(v.library) || !Array.isArray(v.progress)) throw new ExportError("This Polarity export is incomplete: it has no library or history.");
  const [library, progress, animeLinks, playlists] = [
    listOf(v.library, readItem), listOf(v.progress, readProgress), listOf(v.animeLinks, readLink), listOf(v.playlists, readPlaylist),
  ];
  const total = [v.library, v.progress, v.animeLinks, v.playlists].reduce<number>((n, l) => n + (Array.isArray(l) ? l.length : 0), 0);
  return {
    version, exportedAt: count(v.exportedAt) ?? 0, library, progress, animeLinks, playlists,
    unreadable: total - (library.length + progress.length + animeLinks.length + playlists.length),
  };
}

export const exportablePlaylists = (playlists: Playlist[]): ExportPlaylist[] =>
  playlists
    .filter((p) => !p.deleted && !p.packed)
    .map(({ id, name, updatedAt, items }) => ({ id, name, updatedAt, items: items.map(({ id, type, name, poster }) => ({ id, type, name, poster })) }));

export async function importPolarityExport(doc: PolarityExport, deps: ImportDeps): Promise<ExportImported> {
  const links = doc.animeLinks.length ? await deps.importAnimeLinks(doc.animeLinks) : 0;
  const added = doc.library.length || doc.progress.length ? await deps.importLibrary(doc.library, doc.progress) : { library: 0, progress: 0 };
  const playlists = doc.playlists.length ? deps.importPlaylists(doc.playlists) : 0;
  return { ...added, links, playlists };
}

const counted = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export function describeImport(added: ExportImported, unreadable = 0): string {
  const parts = [
    added.library && counted(added.library, "library title"),
    added.progress && counted(added.progress, "history entry", "history entries"),
    added.playlists && counted(added.playlists, "playlist"),
    added.links && counted(added.links, "anime link"),
  ].filter((p): p is string => !!p);
  const what = parts.length
    ? `Added ${parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : parts[0]}.`
    : "Nothing new: everything in the file is already here, or newer here.";
  return unreadable ? `${what} ${counted(unreadable, "entry", "entries")} couldn't be read.` : what;
}
