import { appUpdates, type FoundUpdate } from "./platform/updates";
import { inShell } from "./platform/bridge";
import { buildChannel } from "./platform/build";
import { isRecord, str, storedJson } from "./parse";
import { errorMessage } from "./errors";
import { getPrefs } from "./settings/prefs";
import { createStore } from "./store";
import { compareVersions, parseDevBuilds, type DevBuild } from "./updateFeed";

export { compareVersions, parseDevBuilds, type DevBuild };

export type UpdateState =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "current"; checkedAt: number }
  | { phase: "available"; version: string; name: string; notes: string }
  | { phase: "downloading"; version: string; name: string; notes: string; progress: number | null }
  | { phase: "ready"; version: string; name: string; notes: string }
  | { phase: "installing"; version: string; name: string }
  | { phase: "error"; message: string };

export type WhatsNew = { version: string; previous: string; notes: string };

const RELEASES = "https://github.com/unzoid/polarity/releases";
const PAUSED = "polar.devUpdatesPaused";
const LAST_VERSION = "polar.lastVersion";
const PENDING_NOTES = "polar.updateNotes";

export const releaseUrl = (version?: string) =>
  buildChannel === "dev" ? `${RELEASES}/tag/dev` : version ? `${RELEASES}/tag/v${version}` : RELEASES;

const readPaused = () => {
  if (buildChannel !== "dev") return false;
  try { return localStorage.getItem(PAUSED) === "1"; } catch { return false; }
};

const stateStore = createStore<UpdateState>({ phase: "idle" });
const dismissedStore = createStore<string | null>(null);
const pausedStore = createStore<boolean>(readPaused());
let update: FoundUpdate | null = null;
let checking = false;
let opSeq = 0;

export const useUpdate = stateStore.use;
export const useUpdateDismissed = dismissedStore.use;
export const dismissUpdate = () => {
  const s = stateStore.get();
  dismissedStore.set("version" in s ? s.version : null);
};

const describe = (e: unknown) => {
  const s = errorMessage(e);
  return /network|dns|connect|timed out|offline/i.test(s) ? "Couldn't reach the update server. Check your connection." : s;
};
const fail = (e: unknown) => stateStore.set({ phase: "error", message: describe(e) });
const offer = (found: FoundUpdate) => {
  update = found;
  stateStore.set({ phase: "available", version: found.version, name: found.name, notes: found.notes });
};

export async function checkForUpdates({ quiet = false } = {}) {
  if (!inShell || !appUpdates.canUpdate || (quiet && devUpdatesPaused())) return;
  const phase = stateStore.get().phase;
  if (checking || phase === "checking" || phase === "downloading" || phase === "ready" || phase === "installing") return;
  checking = true;
  const seq = ++opSeq;
  if (!quiet) stateStore.set({ phase: "checking" });
  try {
    const found = await appUpdates.check();
    const nowPhase = stateStore.get().phase;
    if (seq !== opSeq || nowPhase === "downloading" || nowPhase === "ready" || nowPhase === "installing") return;
    if (!found) {
      update = null;
      stateStore.set({ phase: "current", checkedAt: Date.now() });
      return;
    }
    offer(found);
    if (getPrefs().autoDownloadUpdates) void downloadUpdate();
  } catch (e) {
    const nowPhase = stateStore.get().phase;
    if (!quiet && seq === opSeq && nowPhase !== "downloading" && nowPhase !== "ready" && nowPhase !== "installing") fail(e);
  } finally {
    checking = false;
  }
}

export async function downloadUpdate() {
  const cur = stateStore.get();
  if (!update || cur.phase !== "available") return;
  ++opSeq;
  const { version, name, notes } = cur;
  stateStore.set({ phase: "downloading", version, name, notes, progress: null });
  try {
    await update.download((got, total) => total && stateStore.set({ phase: "downloading", version, name, notes, progress: Math.min(1, got / total) }));
    stateStore.set({ phase: "ready", version, name, notes });
  } catch (e) { fail(e); }
}

export async function installUpdate() {
  const cur = stateStore.get();
  if (!update || cur.phase !== "ready") return;
  ++opSeq;
  const { version, name, notes } = cur;
  try { localStorage.setItem(PENDING_NOTES, JSON.stringify({ version, notes })); } catch {}
  stateStore.set({ phase: "installing", version, name });
  try {
    await update.install();
    await appUpdates.relaunch();
  } catch (e) { fail(e); }
}

export const devUpdatesPaused = readPaused;
export function setDevUpdatesPaused(paused: boolean) {
  try { paused ? localStorage.setItem(PAUSED, "1") : localStorage.removeItem(PAUSED); } catch {}
  pausedStore.set(buildChannel === "dev" && paused);
}
export const useDevUpdatesPaused = pausedStore.use;

export async function devBuilds(): Promise<DevBuild[]> {
  return buildChannel === "dev" && inShell && appUpdates.canUpdate ? parseDevBuilds((await appUpdates.devFeed()).feed) : [];
}

export async function installDevBuild(build: number) {
  const phase = stateStore.get().phase;
  if (buildChannel !== "dev" || !inShell || !appUpdates.canUpdate || phase === "checking" || phase === "downloading" || phase === "installing") return;
  const seq = ++opSeq;
  stateStore.set({ phase: "checking" });
  try {
    const found = (await appUpdates.devFeed(build)).update;
    if (seq !== opSeq || stateStore.get().phase !== "checking") return;
    offer(found);
    await downloadUpdate();
  } catch (e) {
    if (seq === opSeq && stateStore.get().phase === "checking") fail(e);
  }
}

let started = false;
export function startUpdateChecks() {
  if (started || !inShell || !appUpdates.canUpdate) return;
  started = true;
  window.setTimeout(() => void checkForUpdates({ quiet: true }), 5_000);
  window.setInterval(() => void checkForUpdates({ quiet: true }), 6 * 60 * 60 * 1000);
}

export interface WhatsNewDeps {
  inShell: boolean;
  channel: string;
  version: () => Promise<string>;
  storage: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  fetchNotes?: (url: string) => Promise<Response>;
}

export function createWhatsNewTaker(deps: WhatsNewDeps): () => Promise<WhatsNew | null> {
  let session: Promise<WhatsNew | null> | null = null;
  return () => {
    if (!deps.inShell) return Promise.resolve(null);
    if (session) return session;
    session = (async () => {
      const version = await deps.version();
      const previous = deps.storage.getItem(LAST_VERSION);
      if (!previous || compareVersions(version, previous) <= 0) {
        deps.storage.setItem(LAST_VERSION, version);
        return null;
      }

      const saved = storedJson(deps.storage, PENDING_NOTES);
      let notes = isRecord(saved) && saved.version === version ? (str(saved.notes) ?? "") : "";
      if (!notes && deps.channel === "release") {
        try {
          const doFetch = deps.fetchNotes ?? fetch;
          const res = await doFetch(`https://api.github.com/repos/unzoid/polarity/releases/tags/v${version}`);
          if (res.ok) {
            const release: unknown = await res.json();
            const body = (isRecord(release) && str(release.body)) || "";
            const m = body.match(/#+\s*What's new\s*\n([\s\S]*?)(?=\n#+\s|\n\s*mpv is still bundled|$)/i);
            notes = (m ? m[1] : body).trim();
          }
        } catch {}
      }
      deps.storage.setItem(LAST_VERSION, version);
      deps.storage.removeItem(PENDING_NOTES);
      return { version, previous, notes };
    })().catch((e) => {
      session = null;
      throw e;
    });
    return session;
  };
}

export const takeWhatsNew: () => Promise<WhatsNew | null> = createWhatsNewTaker({
  inShell,
  channel: buildChannel,
  version: () => appUpdates.version(),
  storage: {
    getItem: (k) => localStorage.getItem(k),
    setItem: (k, v) => localStorage.setItem(k, v),
    removeItem: (k) => localStorage.removeItem(k),
  },
});

export const appVersion = () => (inShell ? appUpdates.version() : Promise.resolve("dev"));
