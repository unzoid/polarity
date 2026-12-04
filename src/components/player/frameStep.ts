import { isMpv, type MediaLike } from "./mpvMedia";
import { FRAME_STEP_EVENT } from "./partyFollower";

export { FRAME_STEP_EVENT };
export type StepDirection = 1 | -1;
export const DEFAULT_FPS = 24;
export const STEP_TIMEOUT_MS = 1500;

export function createFrameStepper(run: (direction: StepDirection) => Promise<void>) {
  let busy = false;
  let pending: StepDirection | null = null;
  const go = async (direction: StepDirection) => {
    busy = true;
    try { await run(direction); } catch {}
    busy = false;
    const next = pending;
    pending = null;
    if (next) await go(next);
  };
  return {
    step(direction: StepDirection) { if (busy) pending = direction; else void go(direction); },
    get busy() { return busy; },
  };
}

export async function stepFrame(media: MediaLike, direction: StepDirection, fps: number) {
  if (!media.paused) media.pause();
  if (isMpv(media)) await media.frameStep(direction);
  else await seekFrame(media, direction, fps);
  media.dispatchEvent(new Event(FRAME_STEP_EVENT));
}

export const frameAt = (t: number, fps: number) => Math.max(0, Math.floor(t * fps + 0.05));

function seekFrame(media: MediaLike, direction: StepDirection, fps: number) {
  const target = (frameAt(media.currentTime, fps) + direction + 0.5) / fps;
  const end = Number.isFinite(media.duration) ? media.duration : Infinity;
  return new Promise<void>((resolve) => {
    const done = () => { clearTimeout(timer); media.removeEventListener("seeked", done); resolve(); };
    const timer = setTimeout(done, STEP_TIMEOUT_MS);
    media.addEventListener("seeked", done);
    media.currentTime = Math.min(end, Math.max(0, target));
  });
}

const COMMON_RATES = [23.976, 24, 25, 29.97, 30, 47.952, 48, 50, 59.94, 60, 119.88, 120];

export function fpsFromIntervals(gaps: number[]): number | null {
  const sorted = gaps.filter((g) => g > 0.002 && g < 0.5).sort((a, b) => a - b);
  if (sorted.length < 4) return null;
  const fps = 1 / sorted[Math.floor(sorted.length / 4)];
  return COMMON_RATES.find((r) => Math.abs(r - fps) / r < 0.01) ?? Math.round(fps * 1000) / 1000;
}

type FrameCallbackVideo = HTMLVideoElement & {
  requestVideoFrameCallback(cb: (now: number, meta: { mediaTime: number }) => void): number;
  cancelVideoFrameCallback(id: number): void;
};

export function measureFps(video: HTMLVideoElement, found: (fps: number) => void): () => void {
  if (!("requestVideoFrameCallback" in video)) return () => {};
  const v = video as FrameCallbackVideo;
  const gaps: number[] = [];
  let last = NaN;
  let id = 0;
  const onFrame = (_now: number, meta: { mediaTime: number }) => {
    if (Number.isFinite(last) && meta.mediaTime > last) gaps.push(meta.mediaTime - last);
    last = meta.mediaTime;
    const fps = gaps.length >= 12 ? fpsFromIntervals(gaps) : null;
    if (fps) found(fps);
    else if (gaps.length < 120) id = v.requestVideoFrameCallback(onFrame);
  };
  id = v.requestVideoFrameCallback(onFrame);
  return () => v.cancelVideoFrameCallback(id);
}
