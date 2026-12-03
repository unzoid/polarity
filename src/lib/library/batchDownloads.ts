import { useSyncExternalStore } from "react";
import { findWrongTitles } from "../playback/titleMatch";
import type { MetaPreview, RankedStream, Video } from "../types";
import type { DownloadState } from "./downloads";
import { isReleased } from "../format";

/**
 * A whole season or show downloaded as one batch (#24): one episode at a time, in order, each
 * taking the first source that can be downloaded, found only when its turn comes (links from
 * add-ons can expire while they wait). Episodes already downloaded are skipped; one already coming
 * down is waited for. The batch pauses, resumes and cancels as a whole: pausing pauses the episode
 * coming down, cancelling removes it (finished ones stay). Kept while the app runs.
 */

export type BatchState = "running" | "paused" | "finished" | "cancelled";

export interface Batch {
  key: string;
  state: BatchState;
  total: number;
  /** Downloaded, by this batch or before it. */
  done: number;
  /** Episodes with no source that could be downloaded, or whose download failed. */
  failed: number;
  /** The episode coming down now, and how far it is (0–1, when known). */
  current?: string;
  fraction?: number;
  /** Why the last episode couldn't be downloaded (shown in tooltips/status so failures aren't silent). */
  lastError?: string;
  /** Why it isn't starting the next episode (`BatchDeps.hold`): waiting, or stopped for good. */
  held?: Hold;
}

/** `wait`: asked again in a while; `stop`: the batch ends there. */
export type Hold = { kind: "wait" | "stop"; reason: string };

/** What the runner needs from the app; tests pass their own. */
export interface BatchDeps {
  /** The ranked sources of one episode. */
  sources(video: Video): Promise<RankedStream[]>;
  /** Starts a download; resolves with why it couldn't, or null. */
  start(item: MetaPreview, video: Video, pick: RankedStream): Promise<string | null>;
  /** Where a download stands, how far it is, and why it failed (if failed). */
  status(id: string): Promise<{ state: DownloadState; fraction?: number; error?: string } | undefined>;
  pause(id: string): Promise<void>;
  resume(id: string): Promise<void>;
  remove(id: string): Promise<void>;
  sleep(ms: number): Promise<void>;
  /** Asked before an episode is started: null to go ahead (left out: always). */
  hold?(): Promise<Hold | null>;
}

/** Direct file URL check: skips segmented playlists (HLS `.m3u8` / DASH `.mpd`) that can't be saved as a single file. */
export function isDirectDownloadUrl(url?: string): boolean {
  if (!url) return false;
  const path = url.split(/[?#]/, 1)[0]?.toLowerCase() ?? "";
  return !path.endsWith(".m3u8") && !path.endsWith(".mpd");
}

/** Episodes some run is finding a source for and starting right now: another run waits, then follows that download. */
const claimed = new Set<string>();

const batches = new Map<string, Batch>();
const wakers = new Map<string, Set<() => void>>();
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
const wake = (key: string) => {
  const set = wakers.get(key);
  if (!set) return;
  for (const fn of [...set]) fn();
};
const put = (b: Batch) => {
  batches.set(b.key, { ...b });
  for (const l of listeners) l();
};

/** A batch by key (`<show id>`, `<show id>:<season>` or `<show id>:anilist-<entry>`), while the app runs. */
export const batchFor = (key: string) => batches.get(key);
export const useBatch = (key: string) => useSyncExternalStore(subscribe, () => batches.get(key));

/** The episodes a season or show download takes (#24): released ones, specials aside, in order. */
export const downloadableEpisodes = (videos: Video[]) =>
  videos.filter((v) => v.season > 0 && isReleased(v)).sort((a, b) => a.season - b.season || a.episode - b.episode);

/** The key of a season's batch, or the show's; an anime season tab's is keyed by its AniList entry (#352). */
export const batchKey = (showId: string, season?: number | string) => (season === undefined ? showId : `${showId}:${season}`);

export function pauseBatch(key: string) {
  const b = batches.get(key);
  if (b?.state === "running") {
    put({ ...b, state: "paused" });
    wake(key);
  }
}
export function resumeBatch(key: string) {
  const b = batches.get(key);
  if (b?.state === "paused") {
    put({ ...b, state: "running" });
    wake(key);
  }
}
export function cancelBatch(key: string) {
  const b = batches.get(key);
  if (b && (b.state === "running" || b.state === "paused")) {
    put({ ...b, state: "cancelled" });
    wake(key);
  }
}

/** Cancel every running or paused batch at once (e.g. "Stop all" on Downloads). */
export function cancelAllBatches() {
  for (const [key, b] of batches) {
    if (b.state === "running" || b.state === "paused") {
      put({ ...b, state: "cancelled" });
      wake(key);
    }
  }
}

const POLL_MS = 1000;
/** How often a held batch asks again. */
const HOLD_MS = 15_000;
/** How many ranked direct sources to try per episode before giving up on that episode. */
const MAX_CANDIDATES = 3;

const isDiskFullError = (err?: string) => !!err && /low disk space|no space left/i.test(err);

/**
 * Downloads `videos` of `item` as the batch `key`. Starting a batch that's running or paused does
 * nothing; a finished or cancelled one starts over (skipping what's downloaded).
 */
export async function runBatch(key: string, item: MetaPreview, videos: Video[], deps: BatchDeps): Promise<Batch> {
  const running = batches.get(key);
  if (running && (running.state === "running" || running.state === "paused")) return running;
  let b: Batch = { key, state: "running", total: videos.length, done: 0, failed: 0 };
  put(b);
  const now = () => batches.get(key)!;
  const update = (patch: Partial<Batch>) => put((b = { ...now(), ...patch }));

  /** Sleep that wakes immediately when the batch is paused, resumed, or cancelled. */
  const wait = (ms: number) =>
    new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        if (settled) return;
        settled = true;
        wakers.get(key)?.delete(done);
        resolve();
      };
      let set = wakers.get(key);
      if (!set) wakers.set(key, (set = new Set()));
      set.add(done);
      void deps.sleep(ms).then(done);
    });

  /** Waits out a pause; false once cancelled. */
  const go = async (current?: string) => {
    if (now().state === "paused" && current) await deps.pause(current);
    while (now().state === "paused") await wait(POLL_MS);
    if (now().state === "cancelled") return false;
    return true;
  };

  /** Waits while `deps.hold` says so; true when the batch ends here (stopped by it, or cancelled). */
  const holdOff = async () => {
    for (;;) {
      if (!(await go())) return true;
      const held = (await deps.hold?.()) ?? null;
      if (!held) {
        if (now().held) update({ held: undefined });
        return false;
      }
      update({ held });
      if (held.kind === "stop") return true;
      await wait(HOLD_MS);
    }
  };

  /** Wait for an active download of `video.id` to finish, fail, or be cancelled. */
  const follow = async (videoId: string): Promise<"done" | "cancelled" | { failed: string | undefined }> => {
    let ended = false;
    for (;;) {
      const s = await deps.status(videoId);
      if (!s || s.state === "failed" || s.state === "done") {
        ended = true;
        if (s?.state === "done") return "done";
        return { failed: s?.error };
      }
      update({ fraction: s.fraction });
      if (now().state === "paused") {
        await deps.pause(videoId);
        if (!(await go())) break;
        await deps.resume(videoId);
      }
      if (now().state === "cancelled") break;
      await wait(POLL_MS);
      if (now().state === "cancelled") break;
    }
    if (!ended) await deps.remove(videoId);
    return "cancelled";
  };

  for (const video of videos) {
    if (!(await go())) break;
    let before = await deps.status(video.id);
    if (before?.state === "done") {
      update({ done: now().done + 1 });
      continue;
    }

    // Already downloading or paused (from an earlier run or manual start): follow it first.
    if (before && (before.state === "downloading" || before.state === "paused")) {
      if (before.state === "paused") await deps.resume(video.id);
      update({ current: video.id, fraction: before.fraction });
      const res = await follow(video.id);
      if (res === "done") {
        update({ done: now().done + 1, current: undefined, fraction: undefined });
        continue;
      }
      if (res === "cancelled") {
        update({ current: undefined, fraction: undefined });
        break;
      }
      // If the pre-existing download failed, fall through below to try fresh sources.
    }

    if (await holdOff()) break;

    // One run at a time finds an episode its source; another waits, then follows the download it started.
    while (claimed.has(video.id)) {
      if (now().state === "cancelled") break;
      await wait(POLL_MS);
    }
    if (now().state === "cancelled") break;

    claimed.add(video.id);
    let candidates: RankedStream[] = [];
    let startedHere = false;
    let existingAfterWait: { state: DownloadState; fraction?: number; error?: string } | undefined;
    try {
      existingAfterWait = await deps.status(video.id);
      if (!existingAfterWait || existingAfterWait.state === "failed") {
        const all = await deps.sources(video).catch(() => []);
        const wrongTitles = findWrongTitles(
          all,
          item.name ? { names: [item.name], episodeTitle: video.title || null, isSeries: item.type === "series" } : undefined,
        );
        candidates = all
          .filter((s) => isDirectDownloadUrl(s.stream.url) && !s.otherEpisode && !wrongTitles.has(s))
          .slice(0, MAX_CANDIDATES);
        // Start the first viable candidate while holding the claim so another concurrent run sees it.
        if (now().state !== "cancelled" && candidates.length > 0) {
          let lastErr: string | undefined;
          while (candidates.length > 0 && !startedHere) {
            if (now().state === "cancelled") break;
            const pick = candidates.shift()!;
            const why = await deps.start(item, video, pick);
            if (!why) {
              startedHere = true;
            } else {
              lastErr = why;
            }
          }
          if (!startedHere && now().state !== "cancelled") {
            update({ failed: now().failed + 1, lastError: lastErr ?? "No downloadable direct source found." });
            continue;
          }
          existingAfterWait = undefined;
        }
      }
    } finally {
      claimed.delete(video.id);
    }

    if (now().state === "cancelled") {
      // Clean up if a download started right before cancellation took effect.
      if (startedHere) await deps.remove(video.id);
      update({ current: undefined, fraction: undefined });
      break;
    }

    if (existingAfterWait?.state === "done") {
      update({ done: now().done + 1 });
      continue;
    }
    if (!existingAfterWait && !startedHere) {
      update({ failed: now().failed + 1, lastError: "No downloadable direct source found." });
      continue;
    }
    if (existingAfterWait?.state === "paused") {
      await deps.resume(video.id);
    }

    update({ current: video.id, fraction: undefined });
    let outcome = await follow(video.id);
    let lastError: string | undefined = typeof outcome === "object" ? outcome.failed : undefined;

    // Automatic fallback: if the first source failed mid-transfer, try the next ranked direct sources.
    while (typeof outcome === "object" && candidates.length > 0 && now().state !== "cancelled" && !isDiskFullError(lastError)) {
      const nextPick = candidates.shift()!;
      const why = await deps.start(item, video, nextPick);
      if (why) {
        lastError = why;
        continue;
      }
      update({ current: video.id, fraction: undefined });
      outcome = await follow(video.id);
      lastError = typeof outcome === "object" ? outcome.failed : undefined;
    }

    if (outcome === "done") {
      update({ done: now().done + 1, current: undefined, fraction: undefined });
      continue;
    }
    if (outcome === "cancelled") {
      update({ current: undefined, fraction: undefined });
      break;
    }
    update({
      failed: now().failed + 1,
      current: undefined,
      fraction: undefined,
      lastError: lastError ?? "Download failed.",
    });
    if (isDiskFullError(lastError)) {
      update({ held: { kind: "stop", reason: lastError! } });
      break;
    }
  }
  wakers.delete(key);
  if (now().state !== "cancelled") update({ state: "finished", current: undefined, fraction: undefined });
  return now();
}

/** The whole batch's progress, 0–1: finished episodes plus the one coming down. */
export const batchFraction = (b: Batch) => (b.total ? Math.min(1, (b.done + b.failed + (b.fraction ?? 0)) / b.total) : 0);
