import { storeLocal } from "../errors";
import { useSyncExternalStore } from "react";
import { isRecord, likeTemplate, storedJson } from "../parse";
import { settingsChanged } from "./changes";
import { earlierCropMode, type CropMode } from "./cropMode";

/** TV mode's interface sound packs (tv/sounds.ts renders them). */
export type SoundPack = "ambient" | "soft" | "wood" | "glass" | "pluck" | "classic";

/** Dynamic range compression profile: Pure preserves full cinema dynamics, Living Room applies mild leveling when enabled, Late Night enables full DRC. */
export type DrcProfile = "pure" | "livingRoom" | "lateNight";
/** Debanding mode: Off, Auto (CAMBI banding detector), or On. */
export type DebandMode = "off" | "auto" | "on";
/** Match display refresh rate / motion cadence during full-screen playback (#515). */
export type FrameRateMatch = "off" | "seamless" | "always";

/**
 * Preferences that only the interface reads (TV sounds, controller alerts),
 * kept in localStorage. Most describe this machine and its controllers, so
 * they stay on it; the few in SYNCED_PREFS follow the profile.
 */
export interface Prefs {
  /** Interface sounds in TV mode. */
  uiSounds: boolean;
  /** 0..1. */
  uiSoundVolume: number;
  /** Which set of interface sounds to play. */
  uiSoundPack: SoundPack;
  /** A notice when a controller connects or disconnects. */
  controllerAlerts: boolean;
  /** In desktop mode, offer TV mode when a controller connects. */
  suggestTvMode: boolean;
  /** Whose button labels to show: the controller in use ("auto"), or always one maker's. */
  padLabels: "auto" | "xbox" | "playstation" | "nintendo";
  /** The strip of button hints along the bottom of TV mode. */
  padHints: boolean;
  /** The left stick moves around (and seeks in the player), like the D-pad. */
  padStick: boolean;
  /** How far the stick has to tilt before it counts. */
  padStickSensitivity: "low" | "normal" | "high";
  /** How quickly a held direction repeats. */
  padRepeat: "slow" | "normal" | "fast";
  /** Take intro, recap and credits from the file's own chapters before IntroDB. */
  preferFileChapters: boolean;
  /** Seconds the Skip button counts down before an automatic intro or recap skip; 0 = skip at once. */
  autoSkipDelay: number;
  /** While a video loads, the list of loading steps with their times under the one line that says how far it got (#469). */
  loadingDetails: boolean;
  /** Press and hold on the picture plays this much faster until let go; 0 = off. */
  holdSpeed: number;
  /** Phones and tablets: a finger swiped up or down the picture sets the volume (right half) and brightness (left). This device's own. */
  swipeGestures: boolean;
  /** Pausing brings the controls up. Off: the picture stays clear, the controls come with the mouse or a key. */
  pauseShowsControls: boolean;
  /** Under the title in the player: what's playing ("4K · Dolby Vision · Dolby Atmos · English 5.1"). */
  showPlayingFormat: boolean;
  /** Paused and left alone, the frame dims and shows the title, its overview and cast (components/player/PauseScreen.tsx). */
  pauseDetails: boolean;
  /** A film or a show's last released episode finished: a card asks for a rating on the linked Trakt or Simkl. */
  askRating: boolean;

  // This machine's screen, speakers and GPU:
  /** Interface zoom, 1 = 100%. */
  uiScale: number;
  /** Pause when the window is minimized. */
  pauseOnMinimize: boolean;
  /** What the user's Discord profile shows while something plays: nothing, that Polarity is in use, or the title.
   * Starts at "app" (#150); a value already stored, Off included, stays as it was. */
  discordPresence: "off" | "app" | "title";
  /** Who may join a watch party from Join on the user's Discord profile (#154, #357). */
  discordJoin: "nobody" | "ask" | "anyone";
  /** Links meant for Stremio (`stremio://`) open in Polarity on this device (#163): its own choice, so it never syncs. */
  stremioLinks: boolean;
  /**
   * What a profile new to this device starts with (#80, #429). "none": its own add-ons and API keys from the
   * account, or none. "account": another profile of the same account's set on this device, if there is one, else
   * as "none". "device": whatever add-ons and keys are on the device, whoever's they are.
   */
  shareSetup: ShareSetup;
  /** mpv: louder dialogue on stereo (vocal EQ) and surround (centre-channel boost). */
  dialogueBoost: boolean;
  /** mpv: even out loud and quiet scenes. */
  volumeLeveling: boolean;
  /** mpv: dynamic range profile (Pure, Living Room, Late Night). */
  drcProfile: DrcProfile;
  /** The loudest the volume goes, as a slider position: 1 (100%), 1.5 or 2 (lib/playback/volume.ts). Past 100% with mpv only. */
  maxVolume: number;
  /** mpv: Dolby and DTS go to an AV receiver undecoded (`audio-spdif`). */
  passthrough: boolean;
  /** mpv: HDR video as mpv picks, in HDR on a screen that takes it, or always converted to SDR. */
  hdrOutput: "auto" | "screen" | "sdr";
  /** mpv, HDR video shown in HDR: how bright subtitles are. "auto" as bright as the picture allows, "sdr" paper white, "dim" below it. */
  subtitleHdrPeak: "auto" | "sdr" | "dim";
  /** Subtitles picked by language: the ones for the deaf and hard of hearing (SDH) when the file has both. */
  preferSdh: boolean;
  /** mpv: a second subtitle at the top of the picture, picked in the player's Second Subtitles column. */
  secondSubtitles: boolean;
  /** The second subtitle's language, put on by itself like the first ("" = none). */
  secondSubtitleLanguage: string;
  /** mpv: hardware decoding. */
  hwdec: boolean;
  /** mpv: smooth colour banding (off, auto CAMBI detection, or always on). */
  deband: DebandMode;
  /** Match display refresh rate / cadence during full-screen playback (#515). */
  frameRateMatch: FrameRateMatch;
  /** Fit, Crop black bars (mpv's autocrop) or Fill window (#330, cropMode.ts). */
  cropMode: CropMode;
  /** mpv, with autocrop: read ahead so a change of bars lands on the cut. */
  autocropLookahead: boolean;
  /** mpv, with autocrop, Windows, Linux and Android: our detector reads every frame (macOS and iOS always do). */
  autocropEveryFrame: boolean;
  /** mpv read-ahead. */
  buffer: "small" | "normal" | "large";
  /** Desktop: mpv reads mpv.conf, input.conf, scripts and shaders from Polarity's own mpv folder (src-tauri player/mod.rs). */
  mpvUserConfig: boolean;
  /** Torrent sources: most GB their cache on this device may hold; 0 = no limit. */
  torrentCacheGb: number;
  /** Torrent sources: download cap in Mbit/s; 0 = none. (Before #137 it capped upload too.) */
  torrentSpeedMbps: number;
  /** Torrent sources: upload cap in Mbit/s; 0 = none. */
  torrentUploadMbps: number;
  /** Torrent sources: explain torrent playback before the next one plays (Play in that notice turns it off). */
  torrentNotice: boolean;
  /** Torrent sources: keep sharing what was played until the app quits. Off: stop and delete it when playback ends. */
  torrentKeepSharing: boolean;
  /** Android: torrent sources may play on mobile data (#207). Off: they don't start there and say why. */
  torrentMobileData: boolean;
  /** Keep the last few searches. */
  saveRecentSearches: boolean;
  /** Genres under the empty search field. */
  searchSuggestions: boolean;
  /** Fetch new versions in the background; installing still waits for a restart. */
  autoDownloadUpdates: boolean;
  /** The TV mode button in the navbar (Settings → Controls & TV). */
  showTvButton: boolean;
  /** On a computer or tablet, the previous layout (top bar, pages) instead of the Netflix-style one (src/desk). */
  classicDesktop: boolean;

  // Notifications (#209), on this device: each kind off until switched on (phones ask for permission then).
  /** A series being followed has a new episode out. */
  notifyEpisodes: boolean;
  /** A series being followed has a new season out. */
  notifySeasons: boolean;
  /** A download finished or failed. */
  notifyDownloads: boolean;
  /** On this device: how many episodes after a finished downloaded one stay downloaded (0: off; lib/library/autoDownloads.ts). */
  autoDownloadNext: number;
  /** On this device: a downloaded episode's file goes once it's watched and the player is closed. */
  autoDownloadRemoveWatched: boolean;
  /** Which series count as followed: the library and what's been started, or only what's been started. */
  notifyScope: "library" | "started";
  /** Notification pacing policy (#642): quiet (<=3/wk), balanced (<=1/day, <=5/wk), or all. */
  notifyPacing: "quiet" | "balanced" | "all";

  /** Ecchi anime (AniList's adult titles never show): as is, blurred, or left out. Synced. */
  matureContent: "show" | "blur" | "hide";
  /** Titles rated for older than this age leave browsing and can't be opened or played; 0 for no limit. Synced. Read only through useViewingLimit (lib/catalog/viewingLimit.ts). */
  viewingLimit: number;
  /** With a limit, titles without an age rating go too. Synced. */
  viewingHideUnrated: boolean;

  // Anime:
  /** The Anime section at all: off removes its tab in desktop and TV mode. */
  animeEnabled: boolean;
  /** Comma-separated shelves left off the Anime page (lib/anime/shelves.ts). */
  animeHiddenShelves: string;
  /** Show title and compact metadata below each anime poster (independent of Home/Movies/Shows). */
  animeCardTitles: boolean;
  /** Show a floating synopsis & genre preview after resting the pointer on an anime card. */
  animeCardPeek: boolean;
  /** The AniList score on anime posters. */
  animeCardScores: boolean;
  /** "Ep 5 in 2d" on posters of shows on air. */
  animeCardCountdown: boolean;
  /** Each AniList entry (season, part, film) as its own card and page, not one per franchise. Display only (#22). */
  animeSeparateEntries: boolean;
  /** Where a manga, novel or other entry Polarity can't play opens from Also in This Franchise (#192). */
  animeReadOn: "myanimelist" | "anilist";
  /** Also in This Franchise leaves out what isn't an anime series or film Polarity can play (#192). */
  animeHideUnplayable: boolean;
  /** AniList scores out of ten (8.6) or as a percentage (86%). */
  animeScoreFormat: "ten" | "percent";
  /** The schedule lists everything airing, not just shows people are following. */
  animeScheduleAll: boolean;
  /** Leave recap episodes out of the episode list. */
  animeHideRecaps: boolean;
  /** Which title to show: "romaji" (Garasu no Tou), "english" (Tower of Glass) or "native" (ガラスの塔). */
  animeTitles: "romaji" | "english" | "native";
  /** Whose voices to list beside the characters. */
  animeVoices: "japanese" | "english";
  /** Autoplay and Next Episode pass over filler episodes. */
  animeSkipFiller: boolean;
  /** Show tags that give the story away. */
  animeSpoilerTags: boolean;
  /** Leave 4K sources out for anime: nearly all are AI upscales of a 1080p master. */
  animeNo4k: boolean;
  /** Release groups whose anime sources go to the top, comma-separated, most preferred first (lib/anime/groups.ts). */
  animePreferredGroups: string;

  /** Which add-ons' catalogs are Home rows, and their order: JSON (lib/catalog/addonCatalogs.ts, #206). */
  addonCatalogsHome: string;

  /** Leave titles the profile has watched out of Home, Discover and recommendations (lib/catalog/browseFilter.ts). */
  hideWatched: boolean;
  /** Titles hidden from browsing: JSON (lib/library/hiddenTitles.ts). */
  hiddenTitles: string;

  /** Title pages: keep a soft blurred backdrop behind the scrolled page. Off: progressive blur at the hero edge into a solid page background. */
  pageBackdrop: boolean;
  /** Title pages, when pageBackdrop is on: how strongly the blurred artwork shows behind the scrolled page (10..100). */
  pageBackdropIntensity: number;
}

/**
 * Torrent sources' upload cap until the user changes it: 4 Mbit/s (500 KB/s). That's about what a
 * 1080p stream needs, so peers get back roughly what playback takes, and it stays under half of a
 * slow cable or DSL line's upload (10 Mbit/s and less), leaving room for the download's own traffic.
 */
export type ShareSetup = "none" | "account" | "device";

export const TORRENT_UPLOAD_MBPS = 4;

const DEFAULTS: Prefs = {
  uiSounds: true,
  uiSoundVolume: 0.5,
  uiSoundPack: "soft",
  controllerAlerts: true,
  suggestTvMode: true,
  padLabels: "auto",
  padHints: true,
  padStick: true,
  padStickSensitivity: "normal",
  padRepeat: "normal",
  preferFileChapters: true,
  autoSkipDelay: 5,
  loadingDetails: false,
  holdSpeed: 2,
  swipeGestures: true,
  pauseShowsControls: true,
  showPlayingFormat: true,
  pauseDetails: true,
  askRating: true,
  uiScale: 1,
  pauseOnMinimize: false,
  discordPresence: "app",
  discordJoin: "ask",
  stremioLinks: true,
  shareSetup: "account",
  dialogueBoost: false,
  volumeLeveling: false,
  drcProfile: "livingRoom",
  maxVolume: 1,
  passthrough: false,
  hdrOutput: "auto",
  subtitleHdrPeak: "auto",
  preferSdh: false,
  secondSubtitles: false,
  secondSubtitleLanguage: "",
  hwdec: true,
  deband: "off",
  frameRateMatch: "off",
  cropMode: "fit",
  autocropLookahead: true,
  autocropEveryFrame: false,
  buffer: "normal",
  mpvUserConfig: false,
  torrentCacheGb: 20,
  torrentSpeedMbps: 0,
  torrentUploadMbps: TORRENT_UPLOAD_MBPS,
  torrentNotice: true,
  torrentKeepSharing: false,
  torrentMobileData: false,
  saveRecentSearches: true,
  searchSuggestions: true,
  autoDownloadUpdates: true,
  showTvButton: true,
  classicDesktop: false,
  notifyEpisodes: false,
  notifySeasons: false,
  notifyDownloads: false,
  autoDownloadNext: 0,
  autoDownloadRemoveWatched: false,
  notifyScope: "library",
  notifyPacing: "balanced",
  matureContent: "show",
  viewingLimit: 0,
  viewingHideUnrated: false,
  animeEnabled: true,
  animeHiddenShelves: "",
  animeCardTitles: true,
  animeCardPeek: true,
  animeCardScores: true,
  animeCardCountdown: true,
  animeSeparateEntries: false,
  animeReadOn: "myanimelist",
  animeHideUnplayable: false,
  animeScoreFormat: "ten",
  animeScheduleAll: false,
  animeHideRecaps: false,
  animeTitles: "english",
  animeVoices: "japanese",
  animeSkipFiller: false,
  animeSpoilerTags: false,
  animeNo4k: true,
  animePreferredGroups: "",
  addonCatalogsHome: "",
  hideWatched: false,
  hiddenTitles: "",
  pageBackdrop: true,
  pageBackdropIntensity: 60,
};

const STORAGE = "polar.prefs";

const stored = storedJson(localStorage, STORAGE);
let prefs: Prefs = {
  ...DEFAULTS,
  ...earlierShare(stored),
  ...earlierUpload(stored),
  ...readPrefs(stored),
  ...earlierCrop(stored),
  ...earlierDeband(stored),
};
const allListeners = new Set<() => void>();
const keyListeners = new Map<keyof Prefs, Set<() => void>>();
const PREF_KEYS = Object.keys(DEFAULTS) as (keyof Prefs)[];

export const getPrefs = () => prefs;

/**
 * The sharing switch from before #429: Off is "none"; On, and installs from before the switch (#80, which
 * shared), are "account", the safer of the two choices that keep sharing.
 */
function earlierShare(stored: unknown): Partial<Prefs> {
  if (!isRecord(stored) || "shareSetup" in stored) return {};
  return stored.shareAddonsAndKeys === false ? { shareSetup: "none" } : {};
}

/** Before #137 the speed limit capped upload too: one set then keeps upload at most that low. */
function earlierUpload(stored: unknown): Partial<Prefs> {
  if (!isRecord(stored) || "torrentUploadMbps" in stored) return {};
  const speed = stored.torrentSpeedMbps;
  return typeof speed === "number" && speed > 0 ? { torrentUploadMbps: Math.min(speed, TORRENT_UPLOAD_MBPS) } : {};
}

/** The crop mode from prefs stored before #330 (autocrop and Fill), or one stored that isn't a mode. */
function earlierCrop(stored: unknown): Partial<Prefs> {
  if (!isRecord(stored)) return {};
  return { cropMode: earlierCropMode(stored) ?? DEFAULTS.cropMode };
}

/** Migrates legacy boolean `deband` values (`true` -> `"on"`, `false` -> `"off"`). */
function earlierDeband(stored: unknown): Partial<Prefs> {
  if (!isRecord(stored)) return {};
  if (stored.deband === true) return { deband: "on" };
  if (stored.deband === false) return { deband: "off" };
  return {};
}

/** Stored or synced prefs: the known ones, each of the kind its default is (critique M9). */
export function readPrefs(v: unknown): Partial<Prefs> {
  return { ...likeTemplate(DEFAULTS, v), ...earlierDeband(v) };
}

/** The ones that follow the profile rather than the machine (account/settingsSync.ts). */
export const SYNCED_PREFS = [
  "preferFileChapters",
  "autoSkipDelay",
  "holdSpeed",
  "pauseShowsControls",
  "showPlayingFormat",
  "pauseDetails",
  "askRating",
  "preferSdh",
  "secondSubtitles",
  "secondSubtitleLanguage",
  "saveRecentSearches",
  "searchSuggestions",
  "matureContent",
  "viewingLimit",
  "viewingHideUnrated",
  "animeEnabled",
  "animeHiddenShelves",
  "animeCardTitles",
  "animeCardPeek",
  "animeCardScores",
  "animeCardCountdown",
  "animeSeparateEntries",
  "animeReadOn",
  "animeHideUnplayable",
  "animeScoreFormat",
  "animeScheduleAll",
  "animeHideRecaps",
  "animeTitles",
  "animeVoices",
  "animeSkipFiller",
  "animeSpoilerTags",
  "animeNo4k",
  "animePreferredGroups",
  "addonCatalogsHome",
  "hideWatched",
  "hiddenTitles",
  "pageBackdrop",
  "pageBackdropIntensity",
] as const satisfies readonly (keyof Prefs)[];

const SYNCED_PREF_SET = new Set<keyof Prefs>(SYNCED_PREFS);

/** Coalesces rapid pref writes (e.g. volume/intensity slider drags) into one localStorage write. */
const PERSIST_DEBOUNCE_MS = 120;
let persistTimer: ReturnType<typeof setTimeout> | undefined;
let persistDirty = false;
let flushHooked = false;

export function flushPrefsStorage() {
  if (!persistDirty) return;
  persistDirty = false;
  if (persistTimer !== undefined) {
    clearTimeout(persistTimer);
    persistTimer = undefined;
  }
  storeLocal(STORAGE, JSON.stringify(prefs));
}

function schedulePersist() {
  persistDirty = true;
  if (!flushHooked) {
    flushHooked = true;
    if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
      window.addEventListener("pagehide", flushPrefsStorage);
    }
    if (typeof document !== "undefined" && typeof document.addEventListener === "function") {
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState === "hidden") flushPrefsStorage();
      });
    }
  }
  if (persistTimer !== undefined) clearTimeout(persistTimer);
  persistTimer = setTimeout(flushPrefsStorage, PERSIST_DEBOUNCE_MS);
}

export function setPrefs(patch: Partial<Prefs>, { quiet = false } = {}) {
  const keys = Object.keys(patch) as (keyof Prefs)[];
  const changed: (keyof Prefs)[] = [];
  for (const k of keys) {
    if (prefs[k] !== patch[k]) changed.push(k);
  }
  if (!changed.length) return;
  prefs = { ...prefs, ...patch };
  schedulePersist();
  allListeners.forEach((l) => l());
  for (const k of changed) {
    keyListeners.get(k)?.forEach((l) => l());
  }
  if (!quiet && changed.some((k) => SYNCED_PREF_SET.has(k))) settingsChanged();
}

export const resetPrefs = () => setPrefs(DEFAULTS);

/** Every pref as it is until changed (settings sync sends only what differs). */
export const PREF_DEFAULTS: Readonly<Prefs> = DEFAULTS;

/** True once anything differs from the defaults. */
export const prefsCustomized = (p: Prefs) => PREF_KEYS.some((k) => p[k] !== DEFAULTS[k]);

function subscribePrefs(listener: () => void) {
  allListeners.add(listener);
  return () => {
    allListeners.delete(listener);
  };
}

const noopSubscribe = () => () => {};
const getUndefined = () => undefined;
const keySubscribes = new Map<keyof Prefs, (listener: () => void) => () => void>();
const keySnapshots = new Map<keyof Prefs, () => Prefs[keyof Prefs]>();

function subscribeForKey(key: keyof Prefs): (listener: () => void) => () => void {
  let sub = keySubscribes.get(key);
  if (!sub) {
    sub = (listener: () => void) => {
      let set = keyListeners.get(key);
      if (!set) keyListeners.set(key, (set = new Set()));
      set.add(listener);
      return () => {
        const cur = keyListeners.get(key);
        if (!cur) return;
        cur.delete(listener);
        if (cur.size === 0) keyListeners.delete(key);
      };
    };
    keySubscribes.set(key, sub);
  }
  return sub;
}

function snapshotForKey<K extends keyof Prefs>(key: K): () => Prefs[K] {
  let snap = keySnapshots.get(key);
  if (!snap) {
    snap = () => prefs[key];
    keySnapshots.set(key, snap);
  }
  return snap as () => Prefs[K];
}

export function usePrefs() {
  return useSyncExternalStore(subscribePrefs, getPrefs);
}

/** Subscribe to a single pref key (or undefined to subscribe to nothing) so unrelated pref changes never wake or re-render. */
export function usePref<K extends keyof Prefs>(key: K): Prefs[K];
export function usePref<K extends keyof Prefs>(key: K | undefined): Prefs[K] | undefined;
export function usePref<K extends keyof Prefs>(key: K | undefined): Prefs[K] | undefined {
  return useSyncExternalStore(
    key !== undefined ? subscribeForKey(key) : noopSubscribe,
    key !== undefined ? snapshotForKey(key) : getUndefined,
  );
}
