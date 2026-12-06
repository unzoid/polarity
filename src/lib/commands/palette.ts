import { storeLocal } from "../errors";
import { storedJson, strings } from "../parse";
import { PAGE_LABELS, sectionOf, type PageId } from "../settings/pages";
import { SETTINGS } from "../settings/schema";
import type { Prefs } from "../settings/prefs";
import type { Download } from "../library/downloads";
import type { Playlist } from "../library/playlists";
import type { QueueItem } from "../playback/playQueue";
import type { ContentType, LibraryItem, MetaPreview, Progress, Settings } from "../types";

export const APP_SHORTCUTS_EVENT = "dk-shortcuts";

export function openAppShortcuts(): void {
  if (typeof window !== "undefined") window.dispatchEvent(new Event(APP_SHORTCUTS_EVENT));
}

export type PaletteScope = "all" | "library" | "navigate" | "settings" | "actions";

export const PALETTE_SCOPES: readonly { id: PaletteScope; label: string }[] = [
  { id: "all", label: "All" },
  { id: "library", label: "Library" },
  { id: "navigate", label: "Navigate" },
  { id: "settings", label: "Settings" },
  { id: "actions", label: "Actions" },
];

export type CommandGroup =
  | "recent"
  | "continue"
  | "navigate"
  | "actions"
  | "library"
  | "playlists"
  | "downloads"
  | "settings";

export type CommandIcon =
  | "play"
  | "film"
  | "tv"
  | "home"
  | "anime"
  | "library"
  | "download"
  | "calendar"
  | "search"
  | "tvMode"
  | "playlist"
  | "settings"
  | "theme"
  | "eyeOff"
  | "check"
  | "fastForward"
  | "sparkles"
  | "folder"
  | "shuffle"
  | "keyboard";

export type CommandPayload =
  | { kind: "resume"; type: ContentType; metaId: string; videoId: string; name: string }
  | { kind: "detail"; type: ContentType; id: string; preview?: MetaPreview }
  | { kind: "playlist"; id: string }
  | { kind: "playDownload"; download: Download }
  | { kind: "navHome"; view: "all" | "series" | "movie" }
  | { kind: "navTab"; tab: "anime" | "library" | "calendar" | "search" }
  | { kind: "navDownloads" }
  | { kind: "tvMode" }
  | { kind: "openSettings"; page?: PageId; settingId?: string }
  | { kind: "cycleColorScheme" }
  | { kind: "setColorScheme"; scheme: "dark" | "light" | "system" }
  | { kind: "toggleBlurThumbs" }
  | { kind: "toggleHideWatched" }
  | { kind: "toggleSkipFiller" }
  | { kind: "cycleReduceMotion" }
  | { kind: "openFile" }
  | { kind: "pickForMe" }
  | { kind: "openShortcuts" }
  | { kind: "playQueue" };

export interface CommandItem {
  id: string;
  title: string;
  subtitle?: string;
  /** Right-aligned tabular metric (e.g. "S2:E4", "12 titles", "1080p"). */
  meta?: string;
  /** Watch progress 0–1, drawn as a bar under the subtitle for resume rows. */
  progress?: number;
  /** Compact state badge for toggles (e.g. "On", "Off", "Dark"). */
  badge?: string;
  /** Native shortcut keycap tokens (from comboLabel). */
  shortcut?: string[];
  poster?: string;
  icon: CommandIcon;
  scope: Exclude<PaletteScope, "all">;
  group: CommandGroup;
  /** Settings page id for settings deep-links (used for grouping in Settings scope). */
  settingsPage?: PageId;
  /** Extra searchable text (keywords, episode codes, page names, etc.). */
  keywords?: string;
  /** Tie-breaker priority (higher ranks earlier). */
  priority?: number;
  payload: CommandPayload;
}

export interface ScoredCommand {
  item: CommandItem;
  score: number;
  /** Sorted character indices inside `item.title` that matched the query. */
  matches: number[];
}

export interface CommandSection {
  id: string;
  label: string;
  items: { entry: ScoredCommand; index: number }[];
}

export interface PaletteDataInput {
  continueWatching?: readonly Progress[];
  library?: readonly LibraryItem[];
  playlists?: readonly Playlist[];
  downloads?: readonly Download[];
  playQueue?: readonly QueueItem[];
  settings?: Partial<Settings>;
  prefs?: Partial<Prefs>;
  tvModeAvailable?: boolean;
  canOpenFiles?: boolean;
  shortcuts?: {
    search?: string[];
    toggleTv?: string[];
    openFile?: string[];
  };
}

export const RECENT_STORAGE_KEY = "polar.commandPalette.recent";
export const MAX_RECENT_COMMANDS = 8;

const EMPTY_LIMITS = {
  recent: 5,
  continue: 6,
  library: 6,
  playlists: 4,
  downloads: 4,
} as const;

const MAX_SEARCH_RESULTS = 60;

export function nextScope(current: PaletteScope, backwards = false): PaletteScope {
  const idx = PALETTE_SCOPES.findIndex((s) => s.id === current);
  const start = idx >= 0 ? idx : 0;
  const next = (start + (backwards ? -1 : 1) + PALETTE_SCOPES.length) % PALETTE_SCOPES.length;
  return PALETTE_SCOPES[next].id;
}

export function formatEpisodeTag(season?: number | null, episode?: number | null): string | null {
  if (season == null || episode == null) return null;
  return `S${season}:E${episode}`;
}

export function formatProgressPercent(position?: number | null, duration?: number | null): string | null {
  if (!duration || duration <= 0 || position == null || position < 0) return null;
  const pct = Math.min(100, Math.max(0, Math.round((position / duration) * 100)));
  return `${pct}%`;
}

export function nextColorScheme(current?: string): "dark" | "light" | "system" {
  if (current === "dark") return "light";
  if (current === "light") return "system";
  return "dark";
}

export function nextReduceMotion(current?: string): "system" | "on" | "off" {
  if (current === "system") return "on";
  if (current === "on") return "off";
  return "system";
}

const schemeLabel = (scheme?: string) => (scheme === "light" ? "Light" : scheme === "system" ? "System" : "Dark");
const reduceMotionLabel = (mode?: string) => (mode === "on" ? "On" : mode === "off" ? "Off" : "System");

export function readRecentCommands(storage: Pick<Storage, "getItem"> | undefined = typeof localStorage !== "undefined" ? localStorage : undefined): string[] {
  const raw = storedJson(storage, RECENT_STORAGE_KEY);
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const id of strings(raw)) {
    if (!id || seen.has(id)) continue;
    seen.add(id);
    out.push(id);
    if (out.length >= MAX_RECENT_COMMANDS) break;
  }
  return out;
}

export function recordRecentCommand(
  id: string,
  storage?: Pick<Storage, "getItem" | "setItem">,
): string[] {
  const store = storage ?? (typeof localStorage !== "undefined" ? localStorage : undefined);
  const next = [id, ...readRecentCommands(store).filter((x) => x !== id)].slice(0, MAX_RECENT_COMMANDS);
  if (storage) {
    try {
      storage.setItem(RECENT_STORAGE_KEY, JSON.stringify(next));
    } catch {
      // Ignore storage quota / private-mode write failures.
    }
  } else {
    storeLocal(RECENT_STORAGE_KEY, JSON.stringify(next));
  }
  return next;
}

export function clearRecentCommands(storage: Pick<Storage, "removeItem"> | undefined = typeof localStorage !== "undefined" ? localStorage : undefined): void {
  try {
    storage?.removeItem(RECENT_STORAGE_KEY);
  } catch {
    // Ignore storage removal errors.
  }
}

function isWordBoundary(text: string, index: number): boolean {
  if (index === 0) return true;
  const prev = text.charCodeAt(index - 1);
  // Space, punctuation, separators (- _ / : . ·)
  return !(
    (prev >= 48 && prev <= 57) ||
    (prev >= 65 && prev <= 90) ||
    (prev >= 97 && prev <= 122)
  );
}

export interface FuzzyResult {
  score: number;
  matches: number[];
}

/**
 * Pure fuzzy matcher for a single normalized token against a candidate string.
 * Rewards exact matches, prefixes, word boundaries, contiguous runs, and compact spans.
 */
export function fuzzyMatchToken(candidate: string, rawToken: string): FuzzyResult | null {
  const token = rawToken.trim().toLowerCase();
  if (!token) return { score: 0, matches: [] };
  if (!candidate) return null;

  const lower = candidate.toLowerCase();
  const len = lower.length;
  const tlen = token.length;
  if (tlen > len) return null;

  // 1. Exact match
  if (lower === token) {
    return {
      score: 1000,
      matches: Array.from({ length: tlen }, (_, i) => i),
    };
  }

  // 2. Prefix match
  if (lower.startsWith(token)) {
    return {
      score: 860 - Math.min(80, len - tlen),
      matches: Array.from({ length: tlen }, (_, i) => i),
    };
  }

  // 3. Contiguous substring match (prefer earliest word-boundary hit)
  let bestSub = -1;
  let searchFrom = 0;
  while (searchFrom <= len - tlen) {
    const pos = lower.indexOf(token, searchFrom);
    if (pos < 0) break;
    if (isWordBoundary(lower, pos)) {
      bestSub = pos;
      break;
    }
    if (bestSub < 0) bestSub = pos;
    searchFrom = pos + 1;
  }

  if (bestSub >= 0) {
    const boundary = isWordBoundary(lower, bestSub);
    const base = boundary ? 740 : 620;
    const score = base - Math.min(90, bestSub * 2) - Math.min(40, Math.floor((len - tlen) / 2));
    return {
      score,
      matches: Array.from({ length: tlen }, (_, i) => bestSub + i),
    };
  }

  // 4. Ordered subsequence fuzzy match (preferring word boundaries & consecutive characters)
  // Quick feasibility check
  let scan = 0;
  for (let i = 0; i < tlen; i++) {
    const next = lower.indexOf(token[i], scan);
    if (next < 0) return null;
    scan = next + 1;
  }

  // Greedy word-boundary-aware alignment: try matching at word boundaries first, fallback to earliest
  const matches: number[] = [];
  let cursor = 0;
  let score = 360;
  let consecutive = 0;

  for (let i = 0; i < tlen; i++) {
    const ch = token[i];
    // Prefer immediate continuation if available
    if (cursor < len && lower[cursor] === ch) {
      matches.push(cursor);
      consecutive++;
      score += 22 + Math.min(24, consecutive * 6);
      if (isWordBoundary(lower, cursor)) score += 16;
      cursor++;
      continue;
    }

    // Otherwise look for a word-boundary match before falling back to first occurrence
    const first = lower.indexOf(ch, cursor);
    if (first < 0) return null;

    let chosen = first;
    let probe = first;
    while (probe >= 0 && probe - first <= 18) {
      if (isWordBoundary(lower, probe)) {
        // Ensure remaining characters still fit after `probe`
        let rest = probe + 1;
        let ok = true;
        for (let r = i + 1; r < tlen; r++) {
          const p = lower.indexOf(token[r], rest);
          if (p < 0) {
            ok = false;
            break;
          }
          rest = p + 1;
        }
        if (ok) {
          chosen = probe;
          break;
        }
      }
      probe = lower.indexOf(ch, probe + 1);
    }

    const gap = chosen - cursor;
    consecutive = 0;
    score -= Math.min(48, gap * 3);
    if (isWordBoundary(lower, chosen)) score += 28;
    if (chosen === 0) score += 24;
    matches.push(chosen);
    cursor = chosen + 1;
  }

  const span = matches[matches.length - 1] - matches[0] + 1;
  score -= Math.min(60, Math.max(0, span - tlen) * 2);
  score -= Math.min(40, Math.floor((len - tlen) / 3));

  return { score: Math.max(120, score), matches };
}

/**
 * Scores a command item against a user query (supports single- and multi-token queries).
 * Returns null when the item does not match.
 */
export function scoreCommand(item: CommandItem, rawQuery: string): ScoredCommand | null {
  const normalized = rawQuery.trim().replace(/\s+/g, " ");
  if (!normalized) return { item, score: 0, matches: [] };

  const secondary = [item.subtitle, item.meta, item.keywords].filter(Boolean).join(" ");

  // Single-token or full-phrase direct match on title first
  const fullTitle = fuzzyMatchToken(item.title, normalized);
  const tokens = normalized.split(" ");

  if (tokens.length === 1) {
    const secHit = secondary ? fuzzyMatchToken(secondary, normalized) : null;
    if (!fullTitle && !secHit) return null;
    const titleScore = fullTitle?.score ?? -1;
    // Scale secondary matches below strong title matches so title hits always win
    const secScore = secHit ? Math.round(secHit.score * 0.48) : -1;
    const score = Math.max(titleScore, secScore) + (fullTitle && secHit ? 20 : 0);
    return {
      item,
      score,
      matches: fullTitle ? fullTitle.matches : [],
    };
  }

  // Multi-token query: every token must match either title or secondary text
  let totalScore = 0;
  const matchSet = new Set<number>();
  let titleHits = 0;

  for (const tok of tokens) {
    const tHit = fuzzyMatchToken(item.title, tok);
    const sHit = secondary ? fuzzyMatchToken(secondary, tok) : null;
    if (!tHit && !sHit) return null;
    if (tHit && (!sHit || tHit.score >= sHit.score * 0.55)) {
      totalScore += tHit.score;
      titleHits++;
      for (const idx of tHit.matches) matchSet.add(idx);
    } else if (sHit) {
      totalScore += Math.round(sHit.score * 0.52);
    }
  }

  const avgScore = Math.round(totalScore / tokens.length);
  const phraseBonus = fullTitle ? Math.round(fullTitle.score * 0.25) : 0;
  const allInTitleBonus = titleHits === tokens.length ? 45 : 0;

  return {
    item,
    score: avgScore + phraseBonus + allInTitleBonus,
    matches: fullTitle && fullTitle.matches.length >= matchSet.size
      ? fullTitle.matches
      : [...matchSet].sort((a, b) => a - b),
  };
}

/** Builds the complete, 100% local list of searchable commands from current app state. */
export function buildPaletteCommands(input: PaletteDataInput): CommandItem[] {
  const commands: CommandItem[] = [];
  const {
    continueWatching = [],
    library = [],
    playlists = [],
    downloads = [],
    playQueue = [],
    settings = {},
    prefs = {},
    tvModeAvailable = false,
    canOpenFiles = false,
    shortcuts = {},
  } = input;

  // 1. Continue Watching
  const seenCw = new Set<string>();
  continueWatching.forEach((p, idx) => {
    const key = `${p.metaId}:${p.videoId}`;
    if (seenCw.has(key)) return;
    seenCw.add(key);

    const epTag = p.type === "series" ? formatEpisodeTag(p.season, p.episode) : null;
    const progress = p.duration && p.duration > 0 && p.position != null ? Math.min(1, Math.max(0, p.position / p.duration)) : undefined;
    const meta = epTag ?? undefined;
    const subtitle = p.episodeTitle?.trim() || "Resume watching";
    const compactEp =
      p.season != null && p.episode != null
        ? `s${p.season}e${p.episode} s${String(p.season).padStart(2, "0")}e${String(p.episode).padStart(2, "0")} season ${p.season} episode ${p.episode}`
        : "";

    commands.push({
      id: `cw:${p.metaId}:${p.videoId}`,
      title: p.name,
      subtitle,
      meta,
      ...(progress != null ? { progress } : {}),
      poster: p.poster ?? p.background,
      icon: "play",
      scope: "library",
      group: "continue",
      keywords: `continue watching resume play ${p.type} ${epTag ?? ""} ${compactEp} ${p.episodeTitle ?? ""}`.trim(),
      priority: 95 - Math.min(30, idx),
      payload: { kind: "resume", type: p.type, metaId: p.metaId, videoId: p.videoId, name: p.name },
    });
  });

  // 2. Navigation
  const animeEnabled = prefs.animeEnabled ?? true;
  commands.push(
    {
      id: "nav:home",
      title: "Home",
      subtitle: "Navigate",
      icon: "home",
      scope: "navigate",
      group: "navigate",
      keywords: "go home start browse featured",
      priority: 90,
      payload: { kind: "navHome", view: "all" },
    },
    {
      id: "nav:shows",
      title: "Shows",
      subtitle: "Navigate · Series",
      icon: "tv",
      scope: "navigate",
      group: "navigate",
      keywords: "tv series shows browse",
      priority: 88,
      payload: { kind: "navHome", view: "series" },
    },
    {
      id: "nav:movies",
      title: "Movies",
      subtitle: "Navigate · Films",
      icon: "film",
      scope: "navigate",
      group: "navigate",
      keywords: "movies films cinema browse",
      priority: 87,
      payload: { kind: "navHome", view: "movie" },
    },
  );

  if (animeEnabled) {
    commands.push({
      id: "nav:anime",
      title: "Anime",
      subtitle: "Navigate",
      icon: "anime",
      scope: "navigate",
      group: "navigate",
      keywords: "anime seasonal airing browse",
      priority: 86,
      payload: { kind: "navTab", tab: "anime" },
    });
  }

  commands.push(
    {
      id: "nav:library",
      title: "Library",
      subtitle: "Navigate · My List & Playlists",
      icon: "library",
      scope: "navigate",
      group: "navigate",
      keywords: "library my list saved bookmarks watched playlists",
      priority: 85,
      payload: { kind: "navTab", tab: "library" },
    },
    {
      id: "nav:downloads",
      title: "Downloads",
      subtitle: "Navigate · Offline Library",
      meta: downloads.length ? `${downloads.length}` : undefined,
      icon: "download",
      scope: "navigate",
      group: "navigate",
      keywords: "downloads offline saved files",
      priority: 84,
      payload: { kind: "navDownloads" },
    },
    {
      id: "nav:calendar",
      title: "Calendar",
      subtitle: "Navigate · Upcoming Episodes",
      icon: "calendar",
      scope: "navigate",
      group: "navigate",
      keywords: "calendar schedule air dates upcoming episodes",
      priority: 83,
      payload: { kind: "navTab", tab: "calendar" },
    },
    {
      id: "nav:search",
      title: "Search",
      subtitle: "Navigate · Find Titles",
      shortcut: shortcuts.search,
      icon: "search",
      scope: "navigate",
      group: "navigate",
      keywords: "search find discover titles",
      priority: 82,
      payload: { kind: "navTab", tab: "search" },
    },
  );

  if (tvModeAvailable) {
    commands.push({
      id: "nav:tv-mode",
      title: "TV Mode",
      subtitle: "Switch to 10-foot interface",
      shortcut: shortcuts.toggleTv,
      icon: "tvMode",
      scope: "navigate",
      group: "navigate",
      keywords: "tv mode couch fullscreen remote big picture",
      priority: 81,
      payload: { kind: "tvMode" },
    });
  }

  // 3. Quick Actions / Toggles
  const currentScheme = settings.colorScheme ?? "dark";
  const blurThumbs = !!settings.hideEpisodeThumbs;
  const hideWatched = !!prefs.hideWatched;
  const skipFiller = !!prefs.animeSkipFiller;
  const reduceMotion = settings.reduceMotion ?? "system";

  if (playQueue.length > 0) {
    const first = playQueue[0];
    commands.push({
      id: "action:play-queue",
      title: "Play Up Next Queue",
      subtitle: `Start with ${first.name}`,
      meta: `${playQueue.length} queued`,
      icon: "play",
      scope: "actions",
      group: "actions",
      keywords: `play queue up next watch next ${first.name}`,
      priority: 81,
      payload: { kind: "playQueue" },
    });
  }

  commands.push(
    {
      id: "action:pick-for-me",
      title: "Pick Something to Watch",
      subtitle: "Choose one title from your library",
      icon: "shuffle",
      scope: "actions",
      group: "actions",
      keywords: "random roulette decide watchlist pick for me",
      priority: 80,
      payload: { kind: "pickForMe" },
    },
    {
      id: "action:keyboard-shortcuts",
      title: "Keyboard Shortcuts",
      subtitle: "View app & player hotkeys",
      shortcut: ["?"],
      icon: "keyboard",
      scope: "actions",
      group: "actions",
      keywords: "keys hotkeys keybinds cheat sheet help ?",
      priority: 79,
      payload: { kind: "openShortcuts" },
    },
    {
      id: "action:cycle-appearance",
      title: "Toggle Appearance",
      subtitle: "Cycle Dark, Light, and System",
      badge: schemeLabel(currentScheme),
      icon: "theme",
      scope: "actions",
      group: "actions",
      keywords: "theme dark light system mode appearance color colour scheme switch",
      priority: 78,
      payload: { kind: "cycleColorScheme" },
    },
    {
      id: "action:theme-dark",
      title: "Switch to Dark Mode",
      subtitle: "Appearance",
      badge: currentScheme === "dark" ? "Active" : undefined,
      icon: "theme",
      scope: "actions",
      group: "actions",
      keywords: "dark theme mode appearance color colour scheme",
      priority: 72,
      payload: { kind: "setColorScheme", scheme: "dark" },
    },
    {
      id: "action:theme-light",
      title: "Switch to Light Mode",
      subtitle: "Appearance",
      badge: currentScheme === "light" ? "Active" : undefined,
      icon: "theme",
      scope: "actions",
      group: "actions",
      keywords: "light theme mode appearance white bright color colour scheme",
      priority: 71,
      payload: { kind: "setColorScheme", scheme: "light" },
    },
    {
      id: "action:theme-system",
      title: "Use System Appearance",
      subtitle: "Appearance",
      badge: currentScheme === "system" ? "Active" : undefined,
      icon: "theme",
      scope: "actions",
      group: "actions",
      keywords: "system auto theme mode appearance color colour scheme",
      priority: 70,
      payload: { kind: "setColorScheme", scheme: "system" },
    },
    {
      id: "action:toggle-blur-thumbs",
      title: "Blur Unwatched Thumbnails",
      subtitle: "Quick toggle · Spoiler protection",
      badge: blurThumbs ? "On" : "Off",
      icon: "eyeOff",
      scope: "actions",
      group: "actions",
      keywords: "toggle blur unwatched thumbnails spoilers stills episode pictures hide",
      priority: 76,
      payload: { kind: "toggleBlurThumbs" },
    },
    {
      id: "action:toggle-hide-watched",
      title: "Hide Watched Titles",
      subtitle: "Quick toggle · Browsing filter",
      badge: hideWatched ? "On" : "Off",
      icon: "check",
      scope: "actions",
      group: "actions",
      keywords: "toggle hide watched titles seen finished filter home discover",
      priority: 75,
      payload: { kind: "toggleHideWatched" },
    },
    {
      id: "action:toggle-skip-filler",
      title: "Skip Filler Episodes",
      subtitle: "Quick toggle · Anime playback",
      badge: skipFiller ? "On" : "Off",
      icon: "fastForward",
      scope: "actions",
      group: "actions",
      keywords: "toggle skip filler episodes anime canon",
      priority: 74,
      payload: { kind: "toggleSkipFiller" },
    },
    {
      id: "action:toggle-reduce-motion",
      title: "Reduce Motion",
      subtitle: "Quick toggle · Cycle System, On, and Off",
      badge: reduceMotionLabel(reduceMotion),
      icon: "sparkles",
      scope: "actions",
      group: "actions",
      keywords: "toggle reduce motion animations accessibility instant",
      priority: 73,
      payload: { kind: "cycleReduceMotion" },
    },
  );

  if (canOpenFiles) {
    commands.push({
      id: "action:open-file",
      title: "Open Local File",
      subtitle: "Play a video file from this device",
      shortcut: shortcuts.openFile,
      icon: "folder",
      scope: "actions",
      group: "actions",
      keywords: "open local file video mkv mp4 browse computer disk",
      priority: 77,
      payload: { kind: "openFile" },
    });
  }

  commands.push({
    id: "action:open-settings",
    title: "Open Settings",
    subtitle: "Preferences & configuration",
    icon: "settings",
    scope: "actions",
    group: "actions",
    keywords: "settings preferences options configure",
    priority: 69,
    payload: { kind: "openSettings" },
  });

  // 4. Library (My List)
  library.forEach((item, idx) => {
    commands.push({
      id: `lib:${item.id}`,
      title: item.name,
      subtitle: item.type === "series" ? "My List · Series" : "My List · Movie",
      poster: item.poster,
      icon: item.type === "series" ? "tv" : "film",
      scope: "library",
      group: "library",
      keywords: `library my list saved ${item.type}`,
      priority: 60 - Math.min(20, idx),
      payload: {
        kind: "detail",
        type: item.type,
        id: item.id,
        preview: { id: item.id, type: item.type, name: item.name, poster: item.poster },
      },
    });
  });

  // 5. Playlists
  playlists.forEach((pl, idx) => {
    const count = pl.items.length;
    commands.push({
      id: `pl:${pl.id}`,
      title: pl.name,
      subtitle: "Playlist",
      meta: `${count} ${count === 1 ? "title" : "titles"}`,
      icon: "playlist",
      scope: "library",
      group: "playlists",
      keywords: `playlist list collection library`,
      priority: 58 - Math.min(15, idx),
      payload: { kind: "playlist", id: pl.id },
    });
  });

  // 6. Downloads
  downloads.forEach((d, idx) => {
    const epTag = d.type === "series" ? formatEpisodeTag(d.season, d.episode) : null;
    const pct = d.total && d.total > 0 ? Math.min(100, Math.round((d.received / d.total) * 100)) : null;
    const stateNote =
      d.state === "done"
        ? "Offline"
        : d.state === "downloading"
          ? pct != null
            ? `Downloading ${pct}%`
            : "Downloading"
          : d.state === "paused"
            ? "Paused"
            : "Failed";
    const meta = [epTag, d.quality || undefined].filter(Boolean).join(" · ") || undefined;
    const subtitle = d.episodeTitle?.trim()
      ? `Download · ${d.episodeTitle.trim()} · ${stateNote}`
      : `Download · ${stateNote}`;
    const compactEp =
      d.season != null && d.episode != null
        ? `s${d.season}e${d.episode} season ${d.season} episode ${d.episode}`
        : "";

    commands.push({
      id: `dl:${d.id}`,
      title: d.name,
      subtitle,
      meta,
      poster: d.poster ?? d.thumbnail,
      icon: "download",
      scope: "library",
      group: "downloads",
      keywords: `download offline ${d.type} ${d.quality} ${epTag ?? ""} ${compactEp} ${d.episodeTitle ?? ""}`.trim(),
      priority: 56 - Math.min(15, idx),
      payload: d.state === "done" ? { kind: "playDownload", download: d } : { kind: "navDownloads" },
    });
  });

  // 7. Settings Deep-Links (every setting in SETTINGS)
  for (const def of SETTINGS) {
    const pageLabel = PAGE_LABELS[def.page];
    const sec = sectionOf(def.page, def.id);
    const breadcrumb = sec ? `${pageLabel} · ${sec.label}` : pageLabel;
    commands.push({
      id: `set:${def.id}`,
      title: def.title,
      subtitle: `Settings · ${breadcrumb}`,
      icon: "settings",
      scope: "settings",
      group: "settings",
      settingsPage: def.page,
      keywords: `settings ${pageLabel} ${sec?.label ?? ""} ${def.keywords ?? ""} ${def.caption ?? ""}`.trim(),
      priority: 40,
      payload: { kind: "openSettings", page: def.page, settingId: def.id },
    });
  }

  return commands;
}

export interface PaletteQueryResult {
  flat: ScoredCommand[];
  sections: CommandSection[];
}

/**
 * Filters, ranks, and groups commands for a given query, scope, and recent command IDs.
 */
export function queryPaletteCommands(
  commands: readonly CommandItem[],
  query: string,
  scope: PaletteScope = "all",
  recentIds: readonly string[] = [],
): PaletteQueryResult {
  const trimmed = query.trim();
  const byId = new Map(commands.map((c) => [c.id, c]));
  const recentRank = new Map(recentIds.map((id, i) => [id, i]));

  // Active search query -> flat ranked list within scope
  if (trimmed) {
    const scored: { entry: ScoredCommand; order: number }[] = [];
    for (let i = 0; i < commands.length; i++) {
      const cmd = commands[i];
      if (scope !== "all" && cmd.scope !== scope) continue;
      const hit = scoreCommand(cmd, trimmed);
      if (!hit) continue;
      const rec = recentRank.get(cmd.id);
      const recentBoost = rec !== undefined ? Math.max(4, 24 - rec * 3) : 0;
      scored.push({
        entry: { ...hit, score: hit.score + recentBoost },
        order: i,
      });
    }

    scored.sort(
      (a, b) =>
        b.entry.score - a.entry.score ||
        (b.entry.item.priority ?? 0) - (a.entry.item.priority ?? 0) ||
        a.order - b.order,
    );

    const limited = scored.slice(0, MAX_SEARCH_RESULTS).map((s) => s.entry);
    if (!limited.length) return { flat: [], sections: [] };
    return {
      flat: limited,
      sections: [
        {
          id: "results",
          label: "",
          items: limited.map((entry, index) => ({ entry, index })),
        },
      ],
    };
  }

  // Empty query -> curated sections based on active scope
  const sections: CommandSection[] = [];
  const flat: ScoredCommand[] = [];
  const pushSection = (id: string, label: string, list: CommandItem[]) => {
    if (!list.length) return;
    const sectionItems: { entry: ScoredCommand; index: number }[] = [];
    for (const item of list) {
      const entry: ScoredCommand = { item, score: 0, matches: [] };
      const index = flat.length;
      flat.push(entry);
      sectionItems.push({ entry, index });
    }
    sections.push({ id, label, items: sectionItems });
  };

  if (scope === "all") {
    const used = new Set<string>();
    const recentItems: CommandItem[] = [];
    for (const id of recentIds) {
      const item = byId.get(id);
      if (!item || used.has(item.id)) continue;
      used.add(item.id);
      recentItems.push(item);
      if (recentItems.length >= EMPTY_LIMITS.recent) break;
    }
    pushSection("recent", "Recent", recentItems);

    const pickGroup = (group: CommandGroup, limit?: number) => {
      const out: CommandItem[] = [];
      for (const cmd of commands) {
        if (cmd.group !== group || used.has(cmd.id)) continue;
        used.add(cmd.id);
        out.push(cmd);
        if (limit !== undefined && out.length >= limit) break;
      }
      return out;
    };

    pushSection("continue", "Continue Watching", pickGroup("continue", EMPTY_LIMITS.continue));
    pushSection("navigate", "Navigate", pickGroup("navigate"));
    pushSection("actions", "Quick Actions", pickGroup("actions"));
    pushSection("library", "My List", pickGroup("library", EMPTY_LIMITS.library));
    pushSection("playlists", "Playlists", pickGroup("playlists", EMPTY_LIMITS.playlists));
    pushSection("downloads", "Downloads", pickGroup("downloads", EMPTY_LIMITS.downloads));
    return { flat, sections };
  }

  if (scope === "library") {
    pushSection("continue", "Continue Watching", commands.filter((c) => c.group === "continue"));
    pushSection("library", "My List", commands.filter((c) => c.group === "library"));
    pushSection("playlists", "Playlists", commands.filter((c) => c.group === "playlists"));
    pushSection("downloads", "Downloads", commands.filter((c) => c.group === "downloads"));
    return { flat, sections };
  }

  if (scope === "navigate") {
    pushSection("navigate", "Navigate", commands.filter((c) => c.group === "navigate"));
    return { flat, sections };
  }

  if (scope === "actions") {
    pushSection("actions", "Quick Actions", commands.filter((c) => c.group === "actions"));
    return { flat, sections };
  }

  // scope === "settings": group cleanly by settings page
  const byPage = new Map<PageId, CommandItem[]>();
  for (const cmd of commands) {
    if (cmd.group !== "settings" || !cmd.settingsPage) continue;
    let bucket = byPage.get(cmd.settingsPage);
    if (!bucket) byPage.set(cmd.settingsPage, (bucket = []));
    bucket.push(cmd);
  }
  for (const [pageId, items] of byPage) {
    pushSection(`settings:${pageId}`, PAGE_LABELS[pageId], items);
  }
  return { flat, sections };
}
