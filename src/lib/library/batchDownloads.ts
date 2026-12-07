import { useSyncExternalStore } from "react";
import { findWrongTitles } from "../playback/titleMatch";
import { createListeners } from "../store";
import type { MetaPreview, RankedStream, Video } from "../types";
import { bySeasonEpisode, regularReleased } from "./_shared";
import type { DownloadState } from "./downloads";

export type BatchState = "running" | "paused" | "finished" | "cancelled";
export type Hold = { kind: "wait" | "stop"; reason: string };
export interface Batch {
  key: string; state: BatchState; total: number; done: number; failed: number;
  current?: string; fraction?: number; lastError?: string; held?: Hold;
}
export interface BatchDeps {
  sources(video: Video): Promise<RankedStream[]>;
  start(item: MetaPreview, video: Video, pick: RankedStream): Promise<string | null>;
  status(id: string): Promise<{ state: DownloadState; fraction?: number; error?: string } | undefined>;
  pause(id: string): Promise<void>;
  resume(id: string): Promise<void>;
  remove(id: string): Promise<void>;
  sleep(ms: number): Promise<void>;
  hold?(): Promise<Hold | null>;
}

export function isDirectDownloadUrl(url?: string): boolean {
  const path = url?.split(/[?#]/, 1)[0]?.toLowerCase() ?? "";
  return !!url && !path.endsWith(".m3u8") && !path.endsWith(".mpd");
}

const claimed = new Set<string>();
const batches = new Map<string, Batch>();
const activeRuns = new Map<string, symbol>();
const wakers = new Map<string, Set<() => void>>();
const listeners = createListeners();

const put = (b: Batch) => {
  batches.set(b.key, { ...b });
  listeners.emit();
};
const transition = (key: string, from: BatchState[], to: BatchState) => {
  const b = batches.get(key);
  if (!b || !from.includes(b.state)) return;
  put({ ...b, state: to });
  wakers.get(key)?.forEach((fn) => fn());
};

export const batchFor = (key: string) => batches.get(key);
export const useBatch = (key: string) => useSyncExternalStore(listeners.subscribe, () => batches.get(key));
export const downloadableEpisodes = (videos: Video[]) => regularReleased(videos).sort(bySeasonEpisode);
export const batchKey = (showId: string, season?: number | string) => (season === undefined ? showId : `${showId}:${season}`);
export const pauseBatch = (key: string) => transition(key, ["running"], "paused");
export const resumeBatch = (key: string) => transition(key, ["paused"], "running");
export const cancelBatch = (key: string) => transition(key, ["running", "paused"], "cancelled");
export const cancelAllBatches = () => batches.forEach((_, key) => cancelBatch(key));
export const batchFraction = (b: Batch) => (b.total ? Math.min(1, (b.done + b.failed + (b.fraction ?? 0)) / b.total) : 0);

const [POLL_MS, HOLD_MS, MAX_CANDIDATES] = [1000, 15_000, 3];
const CLEAR = { current: undefined, fraction: undefined };
const isDiskFullError = (err?: string) => !!err && /low disk space|no space left/i.test(err);

export async function runBatch(key: string, item: MetaPreview, videos: Video[], deps: BatchDeps): Promise<Batch> {
  const running = batches.get(key);
  if (running && (running.state === "running" || running.state === "paused")) return running;
  const prevWakers = wakers.get(key);
  const runToken = Symbol(key);
  activeRuns.set(key, runToken);
  const myWakers = new Set<() => void>();
  wakers.set(key, myWakers);
  prevWakers?.forEach((fn) => fn());
  let lastBatch: Batch = { key, state: "running", total: videos.length, done: 0, failed: 0 };
  put(lastBatch);
  const isCurrent = () => activeRuns.get(key) === runToken;
  const now = (): Batch => (isCurrent() ? (batches.get(key) ?? lastBatch) : { ...lastBatch, state: "cancelled" });
  const isCancelled = () => !isCurrent() || now().state === "cancelled";
  const update = (patch: Partial<Batch>) => {
    if (!isCurrent()) return;
    lastBatch = { ...now(), ...patch };
    put(lastBatch);
  };
  const done = () => {
    update({ done: now().done + 1, ...CLEAR });
    return true;
  };
  const stop = (held?: Hold) => {
    update({ ...CLEAR, ...(held && { held }) });
    return false;
  };
  const fail = (lastError: string) => {
    update({ failed: now().failed + 1, ...CLEAR, lastError });
    return isDiskFullError(lastError) ? stop({ kind: "stop", reason: lastError }) : true;
  };

  const wait = (ms: number) =>
    new Promise<void>((resolve) => {
      if (isCancelled()) return resolve();
      const wake = () => { if (myWakers.delete(wake)) resolve(); };
      myWakers.add(wake);
      void deps.sleep(ms).then(wake);
    });

  const go = async () => {
    while (isCurrent() && now().state === "paused") await wait(POLL_MS);
    return !isCancelled();
  };

  const holdOff = async () => {
    for (;;) {
      if (!(await go())) return true;
      const held = (await deps.hold?.()) ?? null;
      if (isCancelled()) return true;
      if (!held) {
        if (now().held) update({ held: undefined });
        return false;
      }
      update({ held });
      if (held.kind === "stop") return true;
      await wait(HOLD_MS);
    }
  };

  const follow = async (videoId: string): Promise<"done" | "cancelled" | { failed: string | undefined }> => {
    for (;;) {
      const s = await deps.status(videoId);
      if (isCancelled()) break;
      if (!s || s.state === "failed" || s.state === "done") return s?.state === "done" ? "done" : { failed: s?.error };
      update({ fraction: s.fraction });
      if (now().state === "paused") {
        await deps.pause(videoId);
        if (!(await go())) break;
        await deps.resume(videoId);
      }
      if (isCancelled()) break;
      await wait(POLL_MS);
      if (isCancelled()) break;
    }
    if (isCurrent()) await deps.remove(videoId);
    return "cancelled";
  };

  const resumeAndFollow = async (videoId: string, paused?: boolean, fraction?: number) => {
    if (paused) await deps.resume(videoId);
    if (isCancelled()) return "cancelled" as const;
    update({ current: videoId, fraction });
    return follow(videoId);
  };

  const tryStart = async (video: Video, list: RankedStream[]) => {
    let error: string | undefined;
    while (list.length > 0 && !isCancelled()) {
      const why = await deps.start(item, video, list.shift()!);
      if (!why) return { started: true, error };
      error = why;
    }
    return { started: false, error };
  };

  const processVideo = async (video: Video): Promise<boolean> => {
    if (!(await go())) return false;
    const before = await deps.status(video.id);
    if (isCancelled()) return false;
    if (before?.state === "done") return done();
    if (before && (before.state === "downloading" || before.state === "paused")) {
      const res = await resumeAndFollow(video.id, before.state === "paused", before.fraction);
      if (res === "done") return done();
      if (res === "cancelled") return stop();
    }
    if (await holdOff()) return false;
    while (claimed.has(video.id) && !isCancelled()) await wait(POLL_MS);
    if (isCancelled()) return false;

    claimed.add(video.id);
    let candidates: RankedStream[] = [];
    let startedHere = false;
    let existing: { state: DownloadState; fraction?: number; error?: string } | undefined;
    let startErr: string | undefined;
    try {
      existing = await deps.status(video.id);
      if (!isCancelled() && (!existing || existing.state === "failed")) {
        const all = await deps.sources(video).catch(() => []);
        const wrong = findWrongTitles(all, item.name ? { names: [item.name], episodeTitle: video.title || null, isSeries: item.type === "series" } : undefined);
        candidates = all.filter((s) => isDirectDownloadUrl(s.stream.url) && !s.otherEpisode && !wrong.has(s)).slice(0, MAX_CANDIDATES);
        if (!isCancelled() && candidates.length > 0) {
          ({ started: startedHere, error: startErr } = await tryStart(video, candidates));
          if (startedHere) existing = undefined;
        }
      }
    } finally {
      claimed.delete(video.id);
    }

    if (isCancelled()) {
      if (startedHere && isCurrent()) await deps.remove(video.id);
      return stop();
    }
    if (existing?.state === "done") return done();
    if (!startedHere && (!existing || existing.state === "failed")) return fail(startErr ?? "No downloadable direct source found.");

    let outcome = await resumeAndFollow(video.id, existing?.state === "paused");
    let lastError = typeof outcome === "object" ? outcome.failed : undefined;
    while (typeof outcome === "object" && candidates.length > 0 && !isCancelled() && !isDiskFullError(lastError)) {
      const next = await tryStart(video, candidates);
      if (!next.started) {
        lastError = next.error ?? lastError;
        break;
      }
      outcome = await resumeAndFollow(video.id);
      lastError = typeof outcome === "object" ? outcome.failed : undefined;
    }
    return outcome === "done" ? done() : outcome === "cancelled" ? stop() : fail(lastError ?? "Download failed.");
  };

  for (const video of videos) if (isCancelled() || !(await processVideo(video))) break;
  if (wakers.get(key) === myWakers) wakers.delete(key);
  if (isCurrent()) {
    if (now().state !== "cancelled") update({ state: "finished", ...CLEAR });
    const result = now();
    activeRuns.delete(key);
    return result;
  }
  return { ...lastBatch, state: "cancelled" };
}
