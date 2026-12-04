import { redact } from "./startLog";

export const WATCH_LOG: boolean = import.meta.env.VITE_POLAR_CHANNEL === "dev" || import.meta.env.MODE !== "production";
export interface WatchLine { at: number; position?: number; text: string }

const MAX_LINES = 3000;
const clock = (s: number) =>
  `${Math.floor(s / 3600)}:${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}:${(s % 60).toFixed(1).padStart(4, "0")}`;

export function createWatchLog(max = MAX_LINES) {
  let lines: WatchLine[] = [];
  let start: { wall: number; at: number } | null = null;
  let dropped = false;
  return {
    reset(wall: number, at: number) { lines = []; dropped = false; start = { wall, at }; },
    add(at: number, text: string, position?: number) {
      if (!start) return;
      lines.push({ at: at - start.at, text: redact(text), ...(position !== undefined && Number.isFinite(position) ? { position } : {}) });
      if (lines.length > max) { lines = lines.slice(-max); dropped = true; }
    },
    lines: () => lines,
    text(head: string[] = []) {
      if (!start) return "Nothing played yet.";
      return [
        "Polarity watch log", ...head,
        `Started ${new Date(start.wall).toISOString()}; each line has the seconds since then and the position in the video.`,
        ...(dropped ? ["(older lines dropped)"] : []), "",
        ...lines.map((l) => `+${(l.at / 1000).toFixed(3).padStart(9)}  ${(l.position !== undefined ? clock(l.position) : "-").padStart(10)}  ${l.text}`),
      ].join("\n");
    },
  };
}

export type WatchLog = ReturnType<typeof createWatchLog>;
export const watchLog: WatchLog | null = WATCH_LOG ? createWatchLog() : null;

let playing: { currentTime: number } | null = null;
export const watchMedia = (media: { currentTime: number } | null) => void (playing = media);
export const watch = (text: string) => void watchLog?.add(performance.now(), text, playing?.currentTime);
