/** Background local-first sync for library, progress, anime links, playlists, and settings. */
import { api } from "../api";
import { queryClient } from "../net/queries";
import { onSettingsChange } from "../settings/changes";
import { backend } from ".";
import { noteAccountFull } from "./accountFull";
import { isLimit } from "./backend";
import { applying as applyingSettings, syncSettings } from "./settingsSync";
import {
  applyRemotePlaylists, markPlaylistsPushed, onPlaylistChange, playlistChanges,
  playlistsPulledAt, setPlaylistSpace, unpushedPlaylists,
} from "../library/playlists";
import { setRecentSearchesSpace } from "../catalog/recentSearches";
import { setPlayQueueSpace } from "../playback/playQueue";
import { pauseList, setListSpace } from "../lists/listSync";
import { pauseSimkl, setSimklSpace } from "../simkl/simklSync";
import { pauseTrakt, setTraktSpace } from "../trakt/traktSync";
import { keys } from "../net/queryKeys";
import { pushEach, pushSpace, unpushedCount, type PushDeps } from "./spacePush";
import { fillUntitled, type DisplayDeps } from "./titleDisplay";

const PERIOD_MS = 3 * 60_000;
const AFTER_CHANGE_MS = 5_000;
const RETRY_MS = [15_000, 60_000, 5 * 60_000];
const LOCAL_VIEW_KEYS = [keys.library, keys.continue, keys.history, keys.progressAll, keys.animeLinks];
const LOCAL_SPACES = [setPlaylistSpace, setPlayQueueSpace, setRecentSearchesSpace];
const SPACE_SETTERS = [...LOCAL_SPACES, setListSpace, setTraktSpace, setSimklSpace];

let active: string | null = null;
let running: Promise<void> | null = null;
let again = false;
let pending: number | undefined;
let interval: number | undefined;
let failures = 0;
let others: string[] = [];

const onWake = () => void run();
const onHide = () => document.visibilityState === "hidden" && pending !== undefined && void sync.flush().catch(() => {});
const setAllSpaces = (id: string | null) => SPACE_SETTERS.forEach((fn) => fn(id));
const pauseTrackers = (resetSpace = false) => {
  pauseTrakt(resetSpace);
  pauseSimkl(resetSpace);
  pauseList(resetSpace);
};
const pauseAllSpaces = () => {
  LOCAL_SPACES.forEach((fn) => fn(null));
  pauseTrackers(true);
};
const bindListeners = (on: boolean) => {
  const m = on ? "addEventListener" : "removeEventListener";
  window[m]("focus", onWake);
  window[m]("online", onWake);
  document[m]("visibilitychange", onHide);
};

async function run(): Promise<void> {
  if (!active || !backend) return;
  if (running) return (again = true), running;
  const space = active;
  const isActive = () => space === active;
  running = (async () => {
    const results = await Promise.allSettled([
      step("library and history", () => syncSpace(space, isActive)),
      step("playlists", () => syncPlaylists(space)),
      step("settings", () => syncSettings(space, backend!, isActive)),
    ]);
    void fillNames(space, isActive);
    await pushEach(others.filter((s) => s !== active), pushOne);
    for (const r of results) if (r.status === "rejected" && isLimit(r.reason)) noteAccountFull(r.reason);
    if (results.some((r) => r.status === "rejected")) {
      if (isActive()) later(RETRY_MS[Math.min(failures++, RETRY_MS.length - 1)]);
    } else failures = 0;
  })().finally(() => {
    running = null;
    if (again) { again = false; void run(); }
  });
  return running;
}

const step = (what: string, work: () => Promise<unknown>) =>
  work().catch((e) => { console.warn(`sync: ${what} failed`, e); throw e; });

async function syncSpace(space: string, isActive: () => boolean) {
  const local = await pushOne(space);
  const remote = await backend!.sync.pull(space, local.pulledAt);
  if (!isActive()) return;
  if (await api.syncApply(space, { library: remote.library, progress: remote.progress, links: remote.links }, remote.cursor)) refreshLocalViews();
  if (local.full) throw local.full;
}

async function pushPlaylists(space: string, requireNonEmpty = true) {
  const lists = playlistChanges(requireNonEmpty ? space : undefined);
  if (lists.space !== space || (requireNonEmpty && !lists.rows.length)) return;
  if (lists.rows.length) await backend!.playlists.push(space, lists.rows);
  markPlaylistsPushed(space, lists.receipt);
}

async function syncPlaylists(space: string) {
  let full: unknown;
  try { await pushPlaylists(space, false); } catch (e) { if (!isLimit(e)) throw e; full = e; }
  const pulled = await backend!.playlists.pull(space, playlistsPulledAt(space));
  applyRemotePlaylists(space, pulled.playlists, pulled.cursor);
  if (full) throw full;
}

const displayDeps: DisplayDeps = { untitled: api.untitled, fill: api.fillDisplay, meta: api.metaDisplay };
const lookupFailed = new Set<string>();
let filling = false;

async function fillNames(space: string, isActive: () => boolean) {
  if (filling) return;
  filling = true;
  try { await fillUntitled(space, displayDeps, lookupFailed, isActive, refreshLocalViews); }
  catch (e) { console.warn("sync: could not look up titles", e); }
  finally { filling = false; }
}

const pushOne = (space: string) =>
  pushSpace(space, { changes: api.syncChanges, push: (s, c) => backend!.sync.push(s, c), markPushed: api.syncMarkPushed } satisfies PushDeps);

function later(ms: number) {
  if (!active || pending !== undefined) return;
  pending = window.setTimeout(() => { pending = undefined; void run(); }, ms);
}

export const refreshLocalViews = () => LOCAL_VIEW_KEYS.forEach((queryKey) => queryClient.invalidateQueries({ queryKey }));
export const clearAccountQueries = () => queryClient.removeQueries({ queryKey: ["account"] });

export const sync = {
  start(profileId: string) {
    sync.pause();
    active = profileId;
    failures = 0;
    setAllSpaces(profileId);
    interval = window.setInterval(run, PERIOD_MS);
    bindListeners(true);
    return run();
  },
  pause() {
    active = null;
    pauseTrackers();
    window.clearInterval(interval);
    window.clearTimeout(pending);
    pending = undefined;
    bindListeners(false);
  },
  stop() {
    active = null;
    pauseAllSpaces();
    window.clearInterval(interval);
    window.clearTimeout(pending);
    pending = undefined;
    bindListeners(false);
  },
  useLocal() {
    setAllSpaces(null);
  },
  schedule: () => later(AFTER_CHANGE_MS),
  async flush() {
    window.clearTimeout(pending);
    pending = undefined;
    await run();
    while (running) await running;
  },
  setProfiles: (ids: string[]) => { others = ids; },
  async pushEverything(ids: string[], ms: number): Promise<number> {
    if (!backend) return 0;
    const all = (async () => {
      await sync.flush();
      await pushEach(ids.filter((s) => s !== active), pushOne);
      await pushEach(ids, (s) => pushPlaylists(s, true));
    })();
    await Promise.race([all, new Promise((r) => setTimeout(r, ms))]);
    return ids.reduce((n, s) => n + unpushedPlaylists(s), 0) + (await unpushedCount(ids, api.syncChanges));
  },
  async finish() {
    const was = active;
    await sync.flush();
    if (active === was) sync.stop();
  },
};

onPlaylistChange(() => sync.schedule());
onSettingsChange(() => !applyingSettings && sync.schedule());
