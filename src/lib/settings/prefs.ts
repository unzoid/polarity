import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { isRecord, likeTemplate, storedJson } from "../parse";
import { createStore } from "../store";
import { settingsChanged } from "./changes";
import { earlierCropMode, type CropMode } from "./cropMode";

export type SoundPack = "ambient" | "soft" | "wood" | "glass" | "pluck" | "classic";
export type DrcProfile = "pure" | "livingRoom" | "lateNight";
export type DebandMode = "off" | "auto" | "on";
export type FrameRateMatch = "off" | "seamless" | "always";
export type ShareSetup = "none" | "account" | "device";

export const TORRENT_UPLOAD_MBPS = 4;

export interface Prefs {
  uiSounds: boolean; uiSoundVolume: number; uiSoundPack: SoundPack; controllerAlerts: boolean; suggestTvMode: boolean;
  padLabels: "auto" | "xbox" | "playstation" | "nintendo"; padHints: boolean; padStick: boolean;
  padStickSensitivity: "low" | "normal" | "high"; padRepeat: "slow" | "normal" | "fast";
  preferFileChapters: boolean; autoSkipDelay: number; loadingDetails: boolean; holdSpeed: number; swipeGestures: boolean;
  pauseShowsControls: boolean; showPlayingFormat: boolean; pauseDetails: boolean; askRating: boolean;
  uiScale: number; pauseOnMinimize: boolean; discordPresence: "off" | "app" | "title"; discordJoin: "nobody" | "ask" | "anyone";
  stremioLinks: boolean; shareSetup: ShareSetup; dialogueBoost: boolean; volumeLeveling: boolean; drcProfile: DrcProfile;
  maxVolume: number; passthrough: boolean; hdrOutput: "auto" | "screen" | "sdr"; subtitleHdrPeak: "auto" | "sdr" | "dim";
  preferSdh: boolean; secondSubtitles: boolean; secondSubtitleLanguage: string; hwdec: boolean; deband: DebandMode;
  frameRateMatch: FrameRateMatch; cropMode: CropMode; autocropLookahead: boolean; autocropEveryFrame: boolean;
  buffer: "small" | "normal" | "large"; mpvUserConfig: boolean; torrentCacheGb: number; torrentSpeedMbps: number;
  torrentUploadMbps: number; torrentNotice: boolean; torrentKeepSharing: boolean; torrentMobileData: boolean;
  saveRecentSearches: boolean; searchSuggestions: boolean; autoDownloadUpdates: boolean; showTvButton: boolean;
  classicDesktop: boolean; notifyEpisodes: boolean; notifySeasons: boolean; notifyDownloads: boolean;
  autoDownloadNext: number; autoDownloadRemoveWatched: boolean; notifyScope: "library" | "started";
  notifyPacing: "quiet" | "balanced" | "all"; matureContent: "show" | "blur" | "hide"; viewingLimit: number;
  viewingHideUnrated: boolean; animeEnabled: boolean; animeHiddenShelves: string; animeCardTitles: boolean;
  animeCardPeek: boolean; animeCardScores: boolean; animeCardCountdown: boolean; animeSeparateEntries: boolean;
  animeReadOn: "myanimelist" | "anilist"; animeHideUnplayable: boolean; animeScoreFormat: "ten" | "percent";
  animeScheduleAll: boolean; animeHideRecaps: boolean; animeTitles: "romaji" | "english" | "native";
  animeVoices: "japanese" | "english"; animeSkipFiller: boolean; animeSpoilerTags: boolean; animeNo4k: boolean;
  animePreferredGroups: string; addonCatalogsHome: string; hideWatched: boolean; hiddenTitles: string;
  pageBackdrop: boolean; pageBackdropIntensity: number;
}

const DEFAULTS: Prefs = {
  uiSounds: true, uiSoundVolume: 0.5, uiSoundPack: "soft", controllerAlerts: true, suggestTvMode: true,
  padLabels: "auto", padHints: true, padStick: true, padStickSensitivity: "normal", padRepeat: "normal",
  preferFileChapters: true, autoSkipDelay: 5, loadingDetails: false, holdSpeed: 2, swipeGestures: true,
  pauseShowsControls: true, showPlayingFormat: true, pauseDetails: true, askRating: true,
  uiScale: 1, pauseOnMinimize: false, discordPresence: "app", discordJoin: "ask", stremioLinks: true,
  shareSetup: "account", dialogueBoost: false, volumeLeveling: false, drcProfile: "livingRoom", maxVolume: 1,
  passthrough: false, hdrOutput: "auto", subtitleHdrPeak: "auto", preferSdh: false, secondSubtitles: false,
  secondSubtitleLanguage: "", hwdec: true, deband: "off", frameRateMatch: "off", cropMode: "fit",
  autocropLookahead: true, autocropEveryFrame: false, buffer: "normal", mpvUserConfig: false,
  torrentCacheGb: 20, torrentSpeedMbps: 0, torrentUploadMbps: TORRENT_UPLOAD_MBPS, torrentNotice: true,
  torrentKeepSharing: false, torrentMobileData: false, saveRecentSearches: true, searchSuggestions: true,
  autoDownloadUpdates: true, showTvButton: true, classicDesktop: false,
  notifyEpisodes: false, notifySeasons: false, notifyDownloads: false, autoDownloadNext: 0,
  autoDownloadRemoveWatched: false, notifyScope: "library", notifyPacing: "balanced",
  matureContent: "show", viewingLimit: 0, viewingHideUnrated: false,
  animeEnabled: true, animeHiddenShelves: "", animeCardTitles: true, animeCardPeek: true, animeCardScores: true,
  animeCardCountdown: true, animeSeparateEntries: false, animeReadOn: "myanimelist", animeHideUnplayable: false,
  animeScoreFormat: "ten", animeScheduleAll: false, animeHideRecaps: false, animeTitles: "english",
  animeVoices: "japanese", animeSkipFiller: false, animeSpoilerTags: false, animeNo4k: true,
  animePreferredGroups: "", addonCatalogsHome: "", hideWatched: false, hiddenTitles: "",
  pageBackdrop: true, pageBackdropIntensity: 60,
};

const STORAGE = "polar.prefs";
const earlierDeband = (v: unknown): Partial<Prefs> => (isRecord(v) && typeof v.deband === "boolean" ? { deband: v.deband ? "on" : "off" } : {});

function migrateStored(v: unknown): Prefs {
  const rec = isRecord(v) ? v : null;
  const share: Partial<Prefs> = rec && !("shareSetup" in rec) && rec.shareAddonsAndKeys === false ? { shareSetup: "none" } : {};
  const upload: Partial<Prefs> =
    rec && !("torrentUploadMbps" in rec) && typeof rec.torrentSpeedMbps === "number" && rec.torrentSpeedMbps > 0
      ? { torrentUploadMbps: Math.min(rec.torrentSpeedMbps, TORRENT_UPLOAD_MBPS) }
      : {};
  const crop: Partial<Prefs> = rec ? { cropMode: earlierCropMode(rec) ?? DEFAULTS.cropMode } : {};
  return { ...DEFAULTS, ...share, ...upload, ...readPrefs(v), ...crop, ...earlierDeband(v) };
}

export const readPrefs = (v: unknown): Partial<Prefs> => ({ ...likeTemplate(DEFAULTS, v), ...earlierDeband(v) });

const store = createStore<Prefs>(migrateStored(storedJson(localStorage, STORAGE)));
export const getPrefs = store.get;
const keyListeners = new Map<keyof Prefs, Set<() => void>>();
const PREF_KEYS = Object.keys(DEFAULTS) as (keyof Prefs)[];

export const SYNCED_PREFS = [
  "preferFileChapters", "autoSkipDelay", "holdSpeed", "pauseShowsControls", "showPlayingFormat", "pauseDetails",
  "askRating", "preferSdh", "secondSubtitles", "secondSubtitleLanguage", "saveRecentSearches", "searchSuggestions",
  "matureContent", "viewingLimit", "viewingHideUnrated", "animeEnabled", "animeHiddenShelves", "animeCardTitles",
  "animeCardPeek", "animeCardScores", "animeCardCountdown", "animeSeparateEntries", "animeReadOn",
  "animeHideUnplayable", "animeScoreFormat", "animeScheduleAll", "animeHideRecaps", "animeTitles", "animeVoices",
  "animeSkipFiller", "animeSpoilerTags", "animeNo4k", "animePreferredGroups", "addonCatalogsHome", "hideWatched",
  "hiddenTitles", "pageBackdrop", "pageBackdropIntensity",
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
  storeLocal(STORAGE, JSON.stringify(store.get()));
}

function schedulePersist() {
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
  // Leading-edge persist for discrete changes (toggles, dropdowns), trailing-edge coalesce for rapid drags.
  if (persistTimer === undefined) {
    persistDirty = false;
    storeLocal(STORAGE, JSON.stringify(store.get()));
    persistTimer = setTimeout(() => {
      persistTimer = undefined;
      if (persistDirty) flushPrefsStorage();
    }, PERSIST_DEBOUNCE_MS);
    return;
  }
  persistDirty = true;
}

export function setPrefs(patch: Partial<Prefs>, { quiet = false } = {}) {
  const cur = store.get();
  const keys = Object.keys(patch) as (keyof Prefs)[];
  const changed: (keyof Prefs)[] = [];
  for (const k of keys) if (cur[k] !== patch[k]) changed.push(k);
  if (!changed.length) return;
  store.set({ ...cur, ...patch });
  schedulePersist();
  for (const k of changed) keyListeners.get(k)?.forEach((l) => l());
  if (!quiet && changed.some((k) => SYNCED_PREF_SET.has(k))) settingsChanged();
}

export const resetPrefs = () => setPrefs(DEFAULTS);
export const PREF_DEFAULTS: Readonly<Prefs> = DEFAULTS;
export const prefsCustomized = (p: Prefs) => PREF_KEYS.some((k) => p[k] !== DEFAULTS[k]);
export const usePrefs = store.use;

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
    snap = () => store.get()[key];
    keySnapshots.set(key, snap);
  }
  return snap as () => Prefs[K];
}

export function usePref<K extends keyof Prefs>(key: K): Prefs[K];
export function usePref<K extends keyof Prefs>(key: K | undefined): Prefs[K] | undefined;
export function usePref<K extends keyof Prefs>(key: K | undefined): Prefs[K] | undefined {
  return useSyncExternalStore(
    key !== undefined ? subscribeForKey(key) : noopSubscribe,
    key !== undefined ? snapshotForKey(key) : getUndefined,
  );
}
