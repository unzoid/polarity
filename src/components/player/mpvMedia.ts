import { errorCode, errorMessage, warnFailed } from "../../lib/errors";
import { call, on } from "../../lib/platform";
import { mpvVolume, type StartStage, type StepTone } from "../../lib/playback";
import { WATCH_LOG } from "../../lib/playback/watchLog";
import type { MpvStatsSnapshot } from "../../lib/playback/statsHud";
import { getPrefs } from "../../lib/settings/prefs";
import { MediaAdapter, type MediaLike } from "../shared/player/mediaAdapter";
import { playingTrack } from "./trackChoice";
import { listenProbe, nextProbeId, probeStep } from "./useStartLog";

export type { MediaLike };

export interface MpvChapter { title?: string; time: number; }
export interface MpvTrack {
  id: number; type: "video" | "audio" | "sub"; title?: string; lang?: string; codec?: string;
  external?: boolean; "external-filename"?: string; selected?: boolean; "main-selection"?: number;
  "demux-channel-count"?: number; forced?: boolean; "hearing-impaired"?: boolean; "visual-impaired"?: boolean;
  "codec-profile"?: string; "dolby-vision-profile"?: number;
}
export interface StepDetail { text: string; tone?: StepTone; stage?: StartStage; key?: string; }

const SEEK_STALE_MS = 3500, SEEK_LANDED_S = 1, STEP_TIMEOUT_MS = 1500, STEP_POLL_MS = 25;
const REMOTE_HTTP_RE = /^https?:\/\//i;
const LOOPBACK_RE = /^https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?(?:\/|$)/i;
const needsProbe = (url: string) => REMOTE_HTTP_RE.test(url) && !LOOPBACK_RE.test(url);

/**
 * Returns true when an EOF occurs well before the known duration (or on an unknown/zero duration after
 * playback has progressed), indicating a dropped/truncated network stream rather than a normal end.
 */
export function isPrematureEof(time: number, dur: number): boolean {
  if (!Number.isFinite(time) || time < 0) return false;
  if (Number.isFinite(dur) && dur > 60) {
    return time < dur - Math.max(30, dur * 0.05);
  }
  return (!Number.isFinite(dur) || dur <= 0) && time > 0;
}
let made = 0;
const newOwner = () => Date.now() * 1000 + (made++ % 1000);
const FRAME_COUNTS: Record<string, string> = {
  "frame-drop-count": "frames dropped by the output",
  "decoder-frame-drop-count": "frames dropped by the decoder",
  "vo-delayed-frame-count": "frames shown late",
};

export class MpvMedia extends MediaAdapter {
  private isPaused = true; private buffering = false; private mpvSeeking = false; private seekPending = false;
  private seekStarted = false; private waitingVisual = false; private isEnded = false; private cacheEnd = 0;
  private lastBufferPct = -1;
  private lastRawTimePos: number | null = null;
  private advancingTicksWhileStuck = 0;
  private stuckRecoveryOrigin: number | null = null;
  private bufferingAt = 0;
  private loaded = false; private fileLoaded = false; private playbackStarted = false;
  private staleAudio = false; private running = false; private activeLoad = false; private ipcReady = false; private stepping = false;
  private held = false; private reportedTracks = false; private turn = 0; private seekAt = 0;
  private seekSeq = 0;
  private seekAcked = false;
  private seekMode: "exact" | "keyframes" = "exact";
  private seenLoad = 0;
  private minLoad = 0;
  private early = new Map<string, unknown>();
  private seekTarget: number | null = null;
  private frameCounts: Record<string, number> = {};
  private fileFormat: string | undefined;
  private listening: Promise<void> = Promise.resolve();
  private queue: Promise<unknown> = Promise.resolve();
  private readonly owner = newOwner();

  tracks: MpvTrack[] = [];
  chapters: MpvChapter[] = [];
  aid: number | "no" | "auto" | null = null;
  sid: number | "no" | "auto" | null = null;
  error: { code: number; message: string; playerExited?: boolean; prematureEof?: boolean } | null = null;

  attach(): Promise<() => void> {
    const p = Promise.all([
      on<{ name: string; data: unknown; held?: boolean; owner?: number; load?: number }>("mpv://property", (e) => this.onProperty(e)),
      on<{ event: string; reason?: string; file_error?: string; owner?: number; load?: number }>("mpv://event", (e) => this.onEvent(e)),
      ...(WATCH_LOG ? [on<{ text: string }>("mpv://watch", (e) => this.note(e.text))] : []),
    ]);
    this.listening = p.then(() => undefined);
    return p.then((fns) => () => fns.forEach((u) => u()));
  }

  stop() {
    const turn = ++this.turn;
    const hadLoad = this.activeLoad || this.running;
    this.activeLoad = false;
    this.running = false;
    this.ipcReady = false;
    this.fileLoaded = false;
    this.playbackStarted = false;
    this.buffering = false;
    this.mpvSeeking = false;
    this.seekPending = false;
    this.seekStarted = false;
    this.seekAcked = false;
    this.seekTarget = null;
    this.waitingVisual = false;
    this.held = false;
    this.lastRawTimePos = null;
    this.advancingTicksWhileStuck = 0;
    this.stuckRecoveryOrigin = null;
    this.bufferingAt = 0;
    if (hadLoad) void call("mpv_stop", { owner: this.owner, turn }).catch(() => {});
  }

  private enqueue<T>(fn: () => Promise<T>) {
    const next = this.queue.then(fn, fn);
    this.queue = next.catch(() => {});
    return next;
  }

  load(url: string, start?: number, headers: Record<string, string> | null = null, link = false, startPaused = false) {
    this.loaded = this.fileLoaded = this.playbackStarted = this.isEnded = this.held = this.reportedTracks = false;
    this.buffering = this.mpvSeeking = this.seekPending = this.seekStarted = this.seekAcked = false;
    this.waitingVisual = true;
    this.activeLoad = true;
    this.ipcReady = false;
    this.cacheEnd = 0;
    this.lastBufferPct = -1;
    this.lastRawTimePos = null;
    this.advancingTicksWhileStuck = 0;
    this.stuckRecoveryOrigin = null;
    this.bufferingAt = 0;
    this.minLoad = this.seenLoad > 0 ? this.seenLoad + 1 : 0;
    this.seekTarget = this.error = null;
    this.seekSeq++;
    this.frameCounts = {};
    this.fileFormat = undefined;
    this.time = start ?? 0; this.stamp = performance.now(); this.dur = NaN;
    this.tracks = []; this.chapters = []; this.emit("chapters");
    const probeId = nextProbeId(), turn = ++this.turn;
    let sentEarly: Map<string, unknown> | null = null;
    this.enqueue(async () => {
      await this.listening;
      if (turn !== this.turn) return;
      const pausedEarly = startPaused || this.early.get("pause") === true;
      const initialProps: Record<string, unknown> = {};
      for (const [name, value] of this.early) {
        if (name !== "pause") initialProps[name] = value;
      }
      sentEarly = new Map(this.early);
      this.early.clear();
      this.running = true;
      this.isPaused = pausedEarly;
      this.stamp = performance.now();
      const unlisten = needsProbe(url) ? await listenProbe(probeId, (e) => this.step(...probeStep(e))) : null;
      try {
        await call("mpv_load", {
          url, start, probeId, headers, link, owner: this.owner, turn, userConfig: getPrefs().mpvUserConfig,
          ...(Object.keys(initialProps).length ? { initialProps } : {}),
          ...(pausedEarly ? { startPaused: true } : {}),
        });
      } finally {
        unlisten?.();
      }
      if (turn !== this.turn || !this.running) return;
      this.ipcReady = true;
      sentEarly = null;
      const pausedNow = this.early.has("pause") ? this.early.get("pause") === true : pausedEarly;
      for (const [name, value] of this.early) void this.set(name, value);
      this.early.clear();
      this.step("Handed to mpv, opening the file", "info", "player");
      this.isPaused = pausedNow; this.stamp = performance.now();
      this.emit(pausedNow ? "pause" : "play");
      if (this.loaded && pausedNow && !this.buffering && !this.mpvSeeking) this.emitCanPlay();
    }).catch((e) => {
      if (turn !== this.turn) return;
      if (sentEarly && !this.ipcReady) {
        for (const [k, v] of sentEarly) {
          if (!this.early.has(k)) this.early.set(k, v);
        }
      }
      this.running = false;
      this.activeLoad = false;
      this.ipcReady = false;
      const message = errorMessage(e), code = errorCode(e);
      this.step(message, "fail", code === "source" ? "server" : "player");
      this.fail(message, code === "player" && /couldn't load libmpv|libmpv lacks|this build has no libmpv|mpv_create failed|mpv_initialize/i.test(message));
    });
  }

  command(...args: unknown[]) { return call("mpv_command", { args, owner: this.owner }); }
  set(name: string, value: unknown) {
    if (!this.ipcReady) { this.early.set(name, value); return Promise.resolve(); }
    return call("mpv_set", { name, value, owner: this.owner }).catch(warnFailed(`mpv_set ${name}`));
  }

  async frameStep(direction: 1 | -1) {
    const from = this.time;
    this.stepping = true;
    try {
      await this.command("frame-step", direction, "seek").catch(() => this.command(direction > 0 ? "frame-step" : "frame-back-step"));
      for (const until = performance.now() + STEP_TIMEOUT_MS; performance.now() < until; ) {
        await new Promise((r) => window.setTimeout(r, STEP_POLL_MS));
        const t = await this.command("get_property", "time-pos").catch(() => null);
        if (typeof t === "number" && t !== from) {
          this.time = t; this.stamp = performance.now(); this.seekTarget = null; this.emit("timeupdate"); break;
        }
      }
    } finally { this.stepping = false; }
  }

  async frameRate(): Promise<number | null> {
    for (const name of ["container-fps", "estimated-vf-fps"]) {
      const fps = await this.command("get_property", name).catch(() => null);
      if (typeof fps === "number" && fps > 1 && fps < 500) return fps;
    }
    return null;
  }

  /** Reads a safe, non-invasive telemetry snapshot from cached state and mpv properties. */
  async getStatsSnapshot(): Promise<MpvStatsSnapshot> {
    const posNum = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : undefined);
    const nonNegNum = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : undefined);
    const str = (v: unknown) => (typeof v === "string" && v.trim() ? v.trim() : undefined);

    const videoTrack = this.tracks.find((t) => t.type === "video" && t.selected) ?? this.tracks.find((t) => t.type === "video");
    const audioTrack = this.playing("audio");
    const cachedBufferAhead = this.loaded && this.cacheEnd > this.currentTime ? Math.max(0, this.cacheEnd - this.currentTime) : undefined;

    const base: MpvStatsSnapshot = {
      engine: "mpv",
      videoCodec: str(videoTrack?.codec),
      dolbyVision: posNum(videoTrack?.["dolby-vision-profile"]),
      droppedFrames: nonNegNum(this.frameCounts["frame-drop-count"]),
      decoderDroppedFrames: nonNegNum(this.frameCounts["decoder-frame-drop-count"]),
      audioCodec: str(audioTrack?.codec),
      audioProfile: str(audioTrack?.["codec-profile"]),
      audioChannels: posNum(audioTrack?.["demux-channel-count"]),
      bufferAheadSec: cachedBufferAhead,
      playbackRate: this.rate,
      readyState: this.readyState,
      container: this.fileFormat,
      currentTime: this.currentTime,
      duration: Number.isFinite(this.dur) ? this.dur : undefined,
      paused: this.isPaused,
    };

    if (!this.running || !this.ipcReady) return base;

    const get = (prop: string) => this.command("get_property", prop).catch(() => undefined);
    const [
      videoParamsRaw,
      estFps,
      containerFps,
      videoCodec,
      hwdec,
      frameDrop,
      decoderDrop,
      audioCodecName,
      audioParamsRaw,
      demuxerCacheDur,
      cacheSpeed,
      videoBitrate,
      audioBitrate,
    ] = await Promise.all([
      get("video-params"),
      get("estimated-vf-fps"),
      get("container-fps"),
      get("video-codec"),
      get("hwdec-current"),
      get("frame-drop-count"),
      get("decoder-frame-drop-count"),
      get("audio-codec-name"),
      get("audio-params"),
      get("demuxer-cache-duration"),
      get("cache-speed"),
      get("video-bitrate"),
      get("audio-bitrate"),
    ]);

    const vp = (videoParamsRaw && typeof videoParamsRaw === "object" ? videoParamsRaw : null) as {
      w?: unknown; h?: unknown; colormatrix?: unknown; primaries?: unknown; gamma?: unknown;
    } | null;
    const ap = (audioParamsRaw && typeof audioParamsRaw === "object" ? audioParamsRaw : null) as {
      samplerate?: unknown; "channel-count"?: unknown;
    } | null;

    let width = posNum(vp?.w);
    let height = posNum(vp?.h);
    if (width == null || height == null) {
      const [wFallback, hFallback] = await Promise.all([
        width == null ? get("video-params/w") : undefined,
        height == null ? get("video-params/h") : undefined,
      ]);
      width = width ?? posNum(wFallback);
      height = height ?? posNum(hFallback);
    }

    let bufferAheadSec = nonNegNum(demuxerCacheDur);
    if (bufferAheadSec == null) {
      bufferAheadSec = nonNegNum(await get("cache-duration")) ?? base.bufferAheadSec;
    }

    return {
      ...base,
      width,
      height,
      fps: posNum(estFps),
      containerFps: posNum(containerFps),
      videoCodec: str(videoCodec) ?? base.videoCodec,
      hwdec: typeof hwdec === "string" ? hwdec.trim() : undefined,
      colormatrix: str(vp?.colormatrix),
      primaries: str(vp?.primaries),
      gamma: str(vp?.gamma),
      droppedFrames: nonNegNum(frameDrop) ?? base.droppedFrames,
      decoderDroppedFrames: nonNegNum(decoderDrop) ?? base.decoderDroppedFrames,
      audioCodec: str(audioCodecName) ?? base.audioCodec,
      audioChannels: posNum(ap?.["channel-count"]) ?? base.audioChannels,
      audioSampleRate: posNum(ap?.samplerate),
      bufferAheadSec,
      cacheSpeedBps: nonNegNum(cacheSpeed),
      videoBitrateBps: posNum(videoBitrate),
      audioBitrateBps: posNum(audioBitrate),
    };
  }

  playing(type: "audio" | "sub") { return playingTrack(this.tracks, type, type === "audio" ? this.aid : this.sid); }

  get isBuffering() { return this.buffering; }
  get currentTime() { return this.interpolated(!this.isPaused && !this.held && !this.buffering && !this.mpvSeeking && !this.seekPending && !this.isEnded); }
  set currentTime(t: number) { this.applySeek(t, "exact"); }
  /** Jumps straight to the nearest keyframe (used for chapter navigation so high-bitrate streams seek without multi-second exact frame decoding). */
  seekFast(t: number) { this.applySeek(t, "keyframes"); }
  private applySeek(t: number, mode: "exact" | "keyframes") {
    if (this.isEnded && Number.isFinite(this.dur) && t < this.dur) this.isEnded = false;
    this.time = t;
    this.stamp = this.seekAt = performance.now();
    this.seekTarget = t;
    this.seekMode = mode;
    this.seekPending = true;
    this.seekStarted = false;
    this.seekAcked = false;
    this.advancingTicksWhileStuck = 0;
    this.stuckRecoveryOrigin = null;
    const seq = ++this.seekSeq;
    void this.command("seek", t, mode === "keyframes" ? "absolute+keyframes" : "absolute+exact").then(
      () => {
        if (this.seekSeq === seq) this.seekAcked = true;
      },
      () => {
        if (this.seekSeq === seq) {
          this.seekTarget = null;
          this.seekPending = false;
          this.seekStarted = false;
          this.seekAcked = false;
          if (this.waitingVisual && !this.mpvSeeking && !this.buffering) {
            if (this.canEmitPlaying()) this.emitPlaying();
            else if (this.isPaused && this.loaded) this.emitCanPlay();
          }
        }
      },
    );
    this.emit("seeking");
  }
  get paused() { return this.isPaused; }
  get ended() { return this.isEnded; }
  get readyState() { return this.loaded ? 4 : 0; }
  get buffered() { return this.ranges(this.loaded, Math.max(this.cacheEnd, this.time)); }
  get volume() { return this.vol; }
  set volume(v: number) { if (v !== this.vol && this.isPaused && this.loaded) this.staleAudio = true; this.vol = v; void this.set("volume", mpvVolume(v)); }
  get muted() { return this.isMuted; }
  set muted(m: boolean) { if (m !== this.isMuted && this.isPaused && this.loaded) this.staleAudio = true; this.isMuted = m; void this.set("mute", m); }
  get playbackRate() { return this.rate; }
  set playbackRate(r: number) {
    if (!Number.isFinite(r) || r <= 0) return;
    const changed = r !== this.rate;
    this.time = this.currentTime;
    this.stamp = performance.now();
    this.rate = r;
    void this.set("speed", r);
    if (changed) this.emit("ratechange");
  }
  play() {
    this.time = this.currentTime; this.stamp = performance.now();
    if (this.staleAudio) { this.staleAudio = false; void this.command("seek", this.time, "absolute+exact").catch(warnFailed("mpv seek")); }
    return this.set("pause", false) as Promise<void>;
  }
  pause() { this.time = this.currentTime; this.stamp = performance.now(); void this.set("pause", true); }

  private note(text: string) { this.dispatchEvent(new CustomEvent<string>("watch", { detail: text })); }
  private step(text: string, tone?: StepTone, stage?: StartStage, key?: string) { this.dispatchEvent(new CustomEvent<StepDetail>("step", { detail: { text, tone, stage, key } })); }
  private fail(message: string, playerExited = false, prematureEof = false) {
    this.error = { code: 4, message, playerExited, ...(prematureEof ? { prematureEof: true } : {}) };
    this.emit("error");
  }

  private emitWaiting() {
    this.waitingVisual = true;
    this.emit("waiting");
  }

  private emitCanPlay() {
    this.waitingVisual = false;
    this.emit("canplay");
  }

  private emitPlaying() {
    this.waitingVisual = false;
    this.emit("playing");
  }

  private canEmitPlaying() {
    return this.running && this.fileLoaded && this.playbackStarted && !this.isPaused && !this.buffering && !this.mpvSeeking;
  }

  private acceptMessage(owner?: number, load?: number): boolean {
    if (!this.running) return false;
    if (owner !== undefined && owner !== this.owner) return false;
    if (load !== undefined) {
      if (load < this.minLoad || load < this.seenLoad) return false;
      this.seenLoad = load;
    }
    return true;
  }

  private onProperty(e: { name: string; data: unknown; held?: boolean; owner?: number; load?: number }) {
    if (!this.acceptMessage(e.owner, e.load)) return;
    const { name, data, held = false } = e;
    switch (name) {
      case "time-pos": {
        if (typeof data !== "number") break;
        const now = performance.now();
        let recoveredSeek = false;
        let recoveredBuffering = false;
        if ((this.mpvSeeking || this.buffering) && !this.isPaused) {
          const dt = this.lastRawTimePos != null ? data - this.lastRawTimePos : 0;
          const maxStep = 2.0 * Math.max(1, this.rate);
          if (dt > 0.02 && dt < maxStep) {
            const seekReady = !this.mpvSeeking || now - this.seekAt >= SEEK_STALE_MS;
            const bufReady = !this.buffering || now - this.bufferingAt >= 1000;
            if (seekReady && bufReady) {
              if (this.stuckRecoveryOrigin == null) this.stuckRecoveryOrigin = this.lastRawTimePos;
              this.advancingTicksWhileStuck++;
              const advanced = data - (this.stuckRecoveryOrigin ?? data);
              if (this.mpvSeeking && !this.buffering && this.advancingTicksWhileStuck >= 2 && advanced >= 0.3) {
                this.mpvSeeking = false;
                this.seekPending = false;
                this.seekStarted = false;
                this.seekTarget = null;
                this.advancingTicksWhileStuck = 0;
                this.stuckRecoveryOrigin = null;
                recoveredSeek = true;
              } else if (this.buffering && this.advancingTicksWhileStuck >= 3 && advanced >= 0.5) {
                if (this.mpvSeeking) {
                  this.mpvSeeking = false;
                  this.seekPending = false;
                  this.seekStarted = false;
                  this.seekTarget = null;
                  recoveredSeek = true;
                }
                this.buffering = false;
                this.advancingTicksWhileStuck = 0;
                this.stuckRecoveryOrigin = null;
                recoveredBuffering = true;
              }
            }
          } else if (dt < -0.02 || dt >= maxStep) {
            this.advancingTicksWhileStuck = 0;
            this.stuckRecoveryOrigin = null;
          }
        } else {
          this.advancingTicksWhileStuck = 0;
          this.stuckRecoveryOrigin = null;
        }
        this.lastRawTimePos = data;
        if (this.seekTarget != null) {
          const far = Math.abs(data - this.seekTarget) > SEEK_LANDED_S;
          const fresh = now - this.seekAt < SEEK_STALE_MS;
          if (far && (this.mpvSeeking || fresh)) break;
          this.seekTarget = null;
          this.seekPending = false;
          this.seekStarted = false;
        }
        const prevTime = this.time;
        this.time = data; this.stamp = now;
        if (recoveredSeek) this.emit("seeked");
        if (this.fileLoaded && !this.playbackStarted && data > 0) {
          this.playbackStarted = true;
          if (this.canEmitPlaying()) this.emitPlaying();
        } else if ((recoveredSeek || recoveredBuffering || (this.waitingVisual && data > prevTime + 0.05)) && this.canEmitPlaying()) {
          this.emitPlaying();
        }
        this.emit("timeupdate"); break;
      }
      case "duration":
        if (typeof data === "number" && data > 0) {
          this.dur = data;
          if (!this.loaded) {
            this.loaded = true;
            this.emit("loadedmetadata");
            if (!this.buffering && !this.mpvSeeking && (this.ipcReady || !this.isPaused)) this.emitCanPlay();
          } else this.emit("durationchange");
        }
        break;
      case "pause":
        if (held && !(data !== true && this.isPaused)) {
          this.time = this.currentTime; this.stamp = performance.now(); this.held = data === true;
          if (WATCH_LOG) this.note(this.held ? "autocrop held playback" : "autocrop played on");
          break;
        }
        // Ignore mpv's internal pre-probe pause while mpv_load is still running autocrop opening probe.
        if (!this.ipcReady && data === true && !this.isPaused) break;
        this.held = false;
        if (this.stepping && data !== true) break;
        this.time = this.currentTime; this.stamp = performance.now(); this.isPaused = data === true;
        this.emit(this.isPaused ? "pause" : "play");
        if (this.canEmitPlaying()) this.emitPlaying();
        break;
      case "paused-for-cache":
        this.advancingTicksWhileStuck = 0;
        this.stuckRecoveryOrigin = null;
        this.buffering = data === true;
        this.stamp = performance.now();
        if (this.buffering) {
          this.bufferingAt = this.stamp;
          this.emitWaiting();
        } else if (this.canEmitPlaying()) this.emitPlaying();
        else if (this.isPaused && this.loaded && !this.mpvSeeking) this.emitCanPlay();
        break;
      case "seeking":
        this.advancingTicksWhileStuck = 0;
        this.stuckRecoveryOrigin = null;
        if (data === true) {
          this.mpvSeeking = true;
          if (this.seekPending) this.seekStarted = true;
          this.stamp = performance.now();
          this.emitWaiting();
        } else {
          const wasMpvSeeking = this.mpvSeeking;
          this.mpvSeeking = false;
          // Ignore a stale `seeking=false` emitted for a superseded seek while a newer seek IPC is still in flight.
          if (this.seekPending && !this.seekStarted && !this.seekAcked && performance.now() - this.seekAt < SEEK_STALE_MS) break;
          const wasSeeking = wasMpvSeeking || this.seekPending;
          this.seekPending = false;
          this.seekStarted = false;
          if (this.seekMode === "keyframes") this.seekTarget = null;
          this.stamp = performance.now();
          if (wasSeeking) {
            this.emit("seeked");
            if (this.isPaused && this.loaded && !this.buffering) this.emitCanPlay();
          }
          if (this.canEmitPlaying()) this.emitPlaying();
        }
        break;
      case "eof-reached":
        if (data === true && this.loaded) {
          const at = this.currentTime;
          if (isPrematureEof(at, this.dur)) {
            if (!this.error) {
              this.time = at; this.stamp = performance.now();
              this.step("Stream ended unexpectedly", "warn", "player");
              this.fail("Stream ended unexpectedly.", false, true);
            }
          } else if (!this.isEnded && !this.error) {
            this.isEnded = true;
            this.emit("ended");
          }
        } else if (data === false) {
          this.isEnded = false;
        }
        break;
      case "demuxer-cache-time":
        if (typeof data === "number") {
          const prev = this.cacheEnd;
          this.cacheEnd = data;
          if (!this.playbackStarted && data > prev + 0.1) this.emit("progress");
        }
        break;
      case "cache-buffering-state":
        if (typeof data === "number") {
          if (data < 100 || this.buffering) this.step(`Buffering ${Math.round(data)}%`, "info", "player", "buffer");
          if (!this.playbackStarted && data > this.lastBufferPct && data > 0) {
            this.lastBufferPct = data;
            this.emit("progress");
          }
        }
        break;
      case "file-format": if (typeof data === "string" && data) { this.fileFormat = data; this.step(`Container: ${data}`, "info", "player"); } break;
      case "track-list":
        this.tracks = Array.isArray(data) ? (data as MpvTrack[]) : [];
        if (this.tracks.length && !this.reportedTracks) { this.reportedTracks = true; this.step(describeTracks(this.tracks), "info", "player"); }
        this.emit("tracks"); break;
      case "chapter-list": this.chapters = Array.isArray(data) ? (data as MpvChapter[]) : []; this.emit("chapters"); break;
      case "frame-drop-count": case "decoder-frame-drop-count": case "vo-delayed-frame-count":
        if (typeof data === "number") {
          const was = this.frameCounts[name] ?? 0;
          this.frameCounts[name] = data;
          if (WATCH_LOG && data > was) this.note(`${FRAME_COUNTS[name]}: ${data - was} more (${data} in all)`);
        }
        break;
      case "aid": case "sid":
        this[name] = typeof data === "number" ? data : data === false || data === "no" ? "no" : data === "auto" ? "auto" : null;
        this.emit("tracks"); break;
    }
  }

  private onEvent(e: { event: string; reason?: string; file_error?: string; owner?: number; load?: number }) {
    if (!this.acceptMessage(e.owner, e.load)) return;
    if (WATCH_LOG) this.note(`mpv: ${e.event}${e.reason ? ` (${e.reason})` : ""}`);
    if (e.event === "file-loaded") {
      this.fileLoaded = true;
      this.step("mpv opened the file", "ok", "player");
      if (!this.loaded) {
        this.loaded = true;
        this.emit("loadedmetadata");
        if (!this.buffering && !this.mpvSeeking && (this.ipcReady || !this.isPaused)) this.emitCanPlay();
      }
      this.emit("progress");
    }
    if (e.event === "playback-restart") {
      this.fileLoaded = true;
      this.playbackStarted = true;
      this.advancingTicksWhileStuck = 0;
      this.stuckRecoveryOrigin = null;
      const staleSuperseded = this.seekPending && !this.seekStarted && !this.seekAcked && performance.now() - this.seekAt < SEEK_STALE_MS;
      const finishedSeek = (this.mpvSeeking || this.seekPending) && !staleSuperseded;
      if (finishedSeek) {
        this.mpvSeeking = false;
        this.seekPending = false;
        this.seekStarted = false;
        if (this.seekMode === "keyframes") this.seekTarget = null;
      }
      if (!this.loaded) {
        this.loaded = true;
        this.emit("loadedmetadata");
      }
      if (finishedSeek) this.emit("seeked");
      if (!this.buffering && !this.mpvSeeking && (this.ipcReady || !this.isPaused)) this.emitCanPlay();
      if (this.canEmitPlaying()) this.emitPlaying();
    }
    if (e.event === "end-file") {
      if (e.reason === "error") {
        if (!this.error) {
          this.step(`mpv couldn't play it: ${e.file_error ?? "unknown error"}`, "fail", "player");
          this.fail(e.file_error ?? "mpv couldn't open this file");
        }
      } else if (e.reason === "eof") {
        const at = this.currentTime;
        if (!this.loaded || isPrematureEof(at, this.dur)) {
          if (!this.error) {
            this.time = at; this.stamp = performance.now();
            this.step("Stream ended unexpectedly", "warn", "player");
            this.fail(e.file_error ?? "Stream ended unexpectedly.", false, true);
          }
        } else if (!this.isEnded && !this.error) {
          this.isEnded = true;
          this.emit("ended");
        }
      } else if (e.reason === "unknown") {
        if (!this.error) {
          this.step(`Stream stopped unexpectedly${e.file_error ? `: ${e.file_error}` : ""}`, "fail", "player");
          this.fail(e.file_error ?? "Stream stopped unexpectedly.", false, this.loaded);
        }
      }
    }
    if (e.event === "shutdown") {
      const hadError = !!this.error;
      this.activeLoad = false;
      this.running = false;
      this.ipcReady = false;
      this.fileLoaded = false;
      this.playbackStarted = false;
      this.buffering = false;
      this.mpvSeeking = false;
      this.seekPending = false;
      this.seekStarted = false;
      this.seekAcked = false;
      this.seekTarget = null;
      this.waitingVisual = false;
      this.held = false;
      this.lastRawTimePos = null;
      this.advancingTicksWhileStuck = 0;
      this.stuckRecoveryOrigin = null;
      this.bufferingAt = 0;
      this.seenLoad = 0;
      this.minLoad = 0;
      if (!hadError) {
        this.step("mpv stopped unexpectedly", "fail", "player");
        this.fail("The player stopped unexpectedly.", true);
      }
    }
  }
}

function describeTracks(tracks: MpvTrack[]) {
  const of = (t: MpvTrack["type"]) => tracks.filter((x) => x.type === t);
  const codecs = (ts: MpvTrack[]) => [...new Set(ts.map((t) => t.codec).filter(Boolean))].join(", ");
  const [video, audio, subs] = [of("video"), of("audio"), of("sub")];
  const parts = [video.length ? `video ${codecs(video) || "?"}` : "no video"];
  if (audio.length) parts.push(`${audio.length} audio${codecs(audio) ? ` (${codecs(audio)})` : ""}`);
  if (subs.length) parts.push(`${subs.length} subtitle${subs.length > 1 ? "s" : ""}`);
  return `Tracks: ${parts.join(", ")}`;
}

export const isMpv = (media: MediaLike | null): media is MpvMedia => media instanceof MpvMedia;
