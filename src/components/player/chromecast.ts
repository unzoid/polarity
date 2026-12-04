import { warnFailed } from "../../lib/errors";
import { call, on, type Unlisten } from "../../lib/platform";
import { MediaAdapter } from "../shared/player/mediaAdapter";

export interface CastDevice { id: string; name: string; model: string; }
type PlayState = "loading" | "playing" | "paused" | "buffering" | "idle";
export type CastUpdate =
  | { kind: "status"; cast: number; state: PlayState; position: number; duration: number | null; volume: number | null; muted: boolean | null }
  | { kind: "failed"; cast: number; reason: string }
  | { kind: "ended"; cast: number; reason: "finished" | "stopped" };

const toTv = (amplitude: number) => Math.min(1, Math.max(0, amplitude) ** 0.6);
const fromTv = (level: number) => Math.max(0, level) ** (1 / 0.6);

export class CastMedia extends MediaAdapter {
  id: number | null = null;
  private state: PlayState = "loading";
  private isEnded = false;

  constructor(start: number, volume = 1) { super(); this.time = start; this.vol = volume; }

  update(u: CastUpdate) {
    if (u.cast !== this.id) return;
    if (u.kind !== "status") {
      if (u.kind === "ended" && u.reason === "finished") { this.isEnded = true; this.emit("ended"); }
      return;
    }
    const was = this.state;
    this.time = u.position; this.stamp = performance.now(); this.state = u.state;
    if (u.duration && u.duration !== this.dur) {
      const first = !Number.isFinite(this.dur);
      this.dur = u.duration;
      this.emit(first ? "loadedmetadata" : "durationchange");
    }
    if (u.volume != null) this.vol = fromTv(u.volume);
    if (u.muted != null) this.isMuted = u.muted;
    if (u.state !== was) {
      if (u.state === "playing") { this.emit("play"); this.emit("playing"); }
      else if (u.state === "paused") this.emit("pause");
      else if (u.state === "buffering" || u.state === "loading") this.emit("waiting");
    }
    this.emit("timeupdate");
  }

  private control(action: string, value?: number) { void call("cast_control", { action, value }).catch(warnFailed("cast_control")); }

  get currentTime() { return this.interpolated(this.state === "playing"); }
  set currentTime(t: number) {
    this.time = t; this.stamp = performance.now(); this.isEnded = false;
    this.control("seek", t); this.emit("seeking"); this.emit("timeupdate");
  }
  get paused() { return this.state !== "playing" && this.state !== "buffering" && this.state !== "loading"; }
  get ended() { return this.isEnded; }
  get readyState() { return Number.isFinite(this.dur) ? 4 : 0; }
  get buffered() { return this.ranges(true, this.currentTime); }
  get volume() { return this.vol; }
  set volume(v: number) { if (Math.abs(v - this.vol) >= 0.005) { this.vol = v; this.control("volume", toTv(v)); } }
  get muted() { return this.isMuted; }
  set muted(m: boolean) { if (m !== this.isMuted) { this.isMuted = m; this.control(m ? "mute" : "unmute"); } }
  play() { this.control("play"); return Promise.resolve(); }
  pause() { this.control("pause"); }
}

export function watchDevices(onChange: (devices: CastDevice[]) => void): () => void {
  let off: Promise<Unlisten> | undefined = on<CastDevice[]>("cast://devices", onChange);
  void call<CastDevice[] | null>("cast_devices").then((list) => onChange(list ?? []), warnFailed("cast_devices"));
  return () => { void off?.then((f) => f()); off = undefined; };
}
