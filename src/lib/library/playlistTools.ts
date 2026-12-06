import { titleCollator, type TitleFacts } from "./libraryView";
import type { Playlist, PlaylistItem } from "./playlists";

export type PlaylistSortMode = "custom" | "alpha" | "year-desc" | "year-asc" | "unwatched";

export interface PlaylistProgress {
  total: number;
  watched: number;
  percent: number;
  remainingMinutes: number;
}

export interface PlaylistFactInfo {
  year?: number;
  watched?: boolean;
}

export const PLAYLIST_SORT_OPTIONS: { value: PlaylistSortMode; label: string }[] = [
  { value: "custom", label: "Custom" },
  { value: "alpha", label: "Title A-Z" },
  { value: "unwatched", label: "Unwatched first" },
  { value: "year-desc", label: "Year (Newest)" },
  { value: "year-asc", label: "Year (Oldest)" },
];

/** Moves an item from `fromIndex` to `toIndex`, returning a new array without mutating `items`. */
export function movePlaylistItem<T>(items: readonly T[], fromIndex: number, toIndex: number): T[] {
  const next = items.slice();
  if (
    !Number.isInteger(fromIndex) ||
    !Number.isInteger(toIndex) ||
    fromIndex < 0 ||
    fromIndex >= next.length ||
    toIndex < 0 ||
    toIndex >= next.length ||
    fromIndex === toIndex
  ) {
    return next;
  }
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return next;
}

function compareTitle(a: PlaylistItem, b: PlaylistItem): number {
  const aName = a.name?.trim();
  const bName = b.name?.trim();
  if (aName && bName) return titleCollator.compare(aName, bName);
  if (aName || bName) return aName ? -1 : 1;
  return titleCollator.compare(a.id, b.id);
}

/** Deterministically sorts playlist items without mutating the input array. */
export function sortPlaylistItems(
  items: readonly PlaylistItem[],
  mode: PlaylistSortMode,
  facts?: ReadonlyMap<string, Pick<TitleFacts, "year">>,
  watchedIds?: ReadonlySet<string>,
): PlaylistItem[] {
  if (mode === "custom" || items.length <= 1) return items.slice();

  const indexed = items.map((item, index) => ({ item, index }));

  if (mode === "alpha") {
    indexed.sort((a, b) => compareTitle(a.item, b.item) || a.index - b.index);
  } else if (mode === "unwatched") {
    indexed.sort((a, b) => {
      const aWatched = watchedIds?.has(a.item.id) ? 1 : 0;
      const bWatched = watchedIds?.has(b.item.id) ? 1 : 0;
      return aWatched - bWatched || a.index - b.index;
    });
  } else {
    const dir = mode === "year-desc" ? -1 : 1;
    indexed.sort((a, b) => {
      const ay = facts?.get(a.item.id)?.year;
      const by = facts?.get(b.item.id)?.year;
      if (ay === undefined || by === undefined) {
        if (ay === by) return a.index - b.index;
        return ay === undefined ? 1 : -1;
      }
      return (ay - by) * dir || compareTitle(a.item, b.item) || a.index - b.index;
    });
  }

  return indexed.map((entry) => entry.item);
}

/** Fisher-Yates shuffle returning a new array without mutating `items`. */
export function shufflePlaylistItems<T>(items: readonly T[], rng: () => number = Math.random): T[] {
  const next = items.slice();
  for (let i = next.length - 1; i > 0; i--) {
    const raw = rng();
    const u = Number.isFinite(raw) ? Math.min(Math.max(raw, 0), 1 - Number.EPSILON) : 0;
    const j = Math.floor(u * (i + 1));
    [next[i], next[j]] = [next[j], next[i]];
  }
  return next;
}

/** Shuffles a playlist, placing unwatched titles ahead of watched ones when any unwatched titles exist. */
export function shuffleUnwatchedFirst(
  items: readonly PlaylistItem[],
  watchedIds?: ReadonlySet<string>,
  rng: () => number = Math.random,
): PlaylistItem[] {
  if (items.length <= 1) return items.slice();
  if (!watchedIds || watchedIds.size === 0) return shufflePlaylistItems(items, rng);
  const unwatched: PlaylistItem[] = [];
  const watched: PlaylistItem[] = [];
  for (const item of items) {
    if (watchedIds.has(item.id)) watched.push(item);
    else unwatched.push(item);
  }
  if (unwatched.length === 0) return shufflePlaylistItems(items, rng);
  return [...shufflePlaylistItems(unwatched, rng), ...shufflePlaylistItems(watched, rng)];
}

/** Computes watched count, completion percentage, and total remaining minutes for unwatched items. */
export function computePlaylistProgress(
  items: readonly PlaylistItem[],
  watchedIds: ReadonlySet<string>,
  runtimesById?: ReadonlyMap<string, number>,
): PlaylistProgress {
  const total = items.length;
  if (total === 0) return { total: 0, watched: 0, percent: 0, remainingMinutes: 0 };

  let watched = 0;
  let remaining = 0;
  for (const item of items) {
    if (watchedIds.has(item.id)) {
      watched++;
    } else if (runtimesById) {
      const mins = runtimesById.get(item.id);
      if (typeof mins === "number" && Number.isFinite(mins) && mins > 0) remaining += mins;
    }
  }
  const percent = Math.min(100, Math.max(0, Math.round((watched / total) * 100)));
  return { total, watched, percent, remainingMinutes: Math.round(remaining) };
}

/** Formats remaining playlist runtime minutes into a compact human string (e.g. `2h 15m left` or `45m left`). */
export function formatRemainingMinutes(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes <= 0) return "";
  const total = Math.round(minutes);
  const h = Math.floor(total / 60);
  const m = total % 60;
  if (h && m) return `${h}h ${m}m left`;
  if (h) return `${h}h left`;
  return `${Math.max(1, m)}m left`;
}

/** Formats a playlist as a clean Markdown checklist (`# <Name>\n\n- [x] Title (2024)\n- [ ] Title 2`). */
export function formatPlaylistMarkdown(
  playlist: Pick<Playlist, "name" | "items">,
  facts?: ReadonlyMap<string, PlaylistFactInfo>,
  watchedIds?: ReadonlySet<string>,
): string {
  const title = playlist.name.trim() || "Untitled Playlist";
  if (playlist.items.length === 0) return `# ${title}`;
  const lines = playlist.items.map((item) => {
    const info = facts?.get(item.id);
    const done = watchedIds?.has(item.id) || !!info?.watched;
    const label = item.name?.trim() || item.id;
    const year = info?.year ? ` (${info.year})` : "";
    return `- [${done ? "x" : " "}] ${label}${year}`;
  });
  return `# ${title}\n\n${lines.join("\n")}`;
}

/** Formats a playlist as a clean, portable JSON export string (`version: 1, name, exportedAt, items`). */
export function formatPlaylistJson(
  playlist: Pick<Playlist, "name" | "items">,
  exportedAt = new Date().toISOString(),
): string {
  return JSON.stringify(
    {
      version: 1,
      name: playlist.name,
      exportedAt,
      items: playlist.items.map(({ id, type, name, poster }) => ({
        id,
        type,
        ...(name ? { name } : {}),
        ...(poster ? { poster } : {}),
      })),
    },
    null,
    2,
  );
}

/** Checks whether two playlist item sequences have identical ID ordering. */
export function samePlaylistOrder(a: readonly PlaylistItem[], b: readonly PlaylistItem[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i].id !== b[i].id) return false;
  }
  return true;
}

/** Builds a safe filename stem for playlist downloads. */
export function playlistFileSlug(name: string): string {
  const slug = name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return slug || "playlist";
}
