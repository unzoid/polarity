import { MediaAdapter } from "../shared/player/mediaAdapter";

export const YOUTUBE_ORIGINS = ["https://www.youtube-nocookie.com", "https://www.youtube.com"];
const LISTEN_MS = 250, ENDED = 0, PLAYING = 1, PAUSED = 2, BUFFERING = 3, CUED = 5;
const YT_ERRORS: Record<number, string> = {
  2: "YouTube says this link's video id isn't valid.",
  5: "YouTube's player couldn't play this video here.",
  100: "This video isn't on YouTube any more, or it's private.",
  101: "The video's owner doesn't allow it to be played outside YouTube.",
  150: "The video's owner doesn't allow it to be played outside YouTube.",
  153: "YouTube's player wouldn't start here (error 153).",
};
export const youtubeError = (code: number) => YT_ERRORS[code] ?? `YouTube's player stopped (error ${code}).`;

const finite = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x);
const isRecord = (x: unknown): x is Record<string, unknown> => typeof x === "object" && x !== null && !Array.isArray(x);

export class YouTubeMedia extends MediaAdapter {
  private state = -1; private loadedFraction = 0; private speeds: number[] = [];
  private ready = false; private loaded = false; private seekAt = 0;
  private startAt: number | null = null; private wantPaused: boolean | null = null; private seekTarget: number | null = null;
  title: string | null = null;
  error: { code: number; message: string } | null = null;

  constructor(private post: (message: string) => void = () => {}) { super(); }

  attach(frame: HTMLIFrameElement, win: Window = window): () => void {
    const frameOrigin = new URL(frame.src).origin;
    this.post = (message) => frame.contentWindow?.postMessage(message, frameOrigin);
    const onMessage = (e: MessageEvent) => { if (e.source === frame.contentWindow && (e.origin === frameOrigin || YOUTUBE_ORIGINS.includes(e.origin))) this.receive(e.data); };
    win.addEventListener("message", onMessage);
    const listen = () => !this.ready && this.send({ event: "listening", id: 1, channel: "widget" });
    frame.addEventListener("load", listen);
    const timer = win.setInterval(listen, LISTEN_MS);
    listen();
    return () => { win.removeEventListener("message", onMessage); frame.removeEventListener("load", listen); win.clearInterval(timer); this.post = () => {}; };
  }

  reload() { if (!this.ready) return; this.ready = false; this.startAt = this.currentTime; this.wantPaused = this.paused; }
  load(start: number | null) { this.startAt = start; if (this.ready) this.begin(); }

  receive(data: unknown) {
    let msg: unknown;
    try { msg = typeof data === "string" ? JSON.parse(data) : data; } catch { return; }
    if (!isRecord(msg) || typeof msg.event !== "string") return;
    switch (msg.event) {
      case "onReady":
        if (this.ready) return;
        this.ready = true;
        for (const name of ["onStateChange", "onError", "onPlaybackRateChange"]) this.command("addEventListener", name);
        this.begin(); this.emit("playerready"); break;
      case "initialDelivery": case "infoDelivery": if (isRecord(msg.info)) this.info(msg.info); break;
      case "onStateChange": if (finite(msg.info)) this.setState(msg.info); break;
      case "onPlaybackRateChange": if (finite(msg.info)) this.reportRate(msg.info); break;
      case "onError": if (finite(msg.info)) { this.error = { code: msg.info, message: youtubeError(msg.info) }; this.emit("error"); } break;
    }
  }

  private begin() {
    this.command("setVolume", Math.round(this.vol * 100));
    this.command(this.isMuted ? "mute" : "unMute");
    if (this.rate !== 1) this.command("setPlaybackRate", this.rate);
    if (this.startAt != null && this.startAt > 0) this.command("seekTo", this.startAt, true);
    this.command(this.wantPaused === true ? "pauseVideo" : "playVideo");
  }

  private info(info: Record<string, unknown>) {
    if (finite(info.duration) && info.duration > 0 && info.duration !== this.dur) {
      this.dur = info.duration;
      if (!this.loaded) { this.loaded = true; this.emit("loadedmetadata"); if (this.state === PAUSED || this.state === CUED) this.emit("canplay"); }
      else this.emit("durationchange");
    }
    if (finite(info.videoLoadedFraction)) this.loadedFraction = info.videoLoadedFraction;
    if (finite(info.playbackRate)) this.reportRate(info.playbackRate);
    if (Array.isArray(info.availablePlaybackRates)) {
      const speeds = info.availablePlaybackRates.filter((r): r is number => finite(r) && r > 0).sort((a, b) => a - b);
      if (speeds.join() !== this.speeds.join()) { this.speeds = speeds; this.emit("speedschange"); }
    }
    if (isRecord(info.videoData) && typeof info.videoData.title === "string" && info.videoData.title && info.videoData.title !== this.title) {
      this.title = info.videoData.title.slice(0, 200); this.emit("titlechange");
    }
    if (finite(info.playerState)) this.setState(info.playerState);
    if (finite(info.currentTime)) {
      const t = info.currentTime;
      if (this.seekTarget != null) {
        if (Math.abs(t - this.seekTarget) >= 1.5 && performance.now() - this.seekAt < 1500) return;
        this.seekTarget = null; this.emit("seeked");
      }
      this.time = t; this.stamp = performance.now(); this.emit("timeupdate");
    }
  }

  private reportRate(r: number) {
    if (!(r > 0) || r === this.rate) return;
    this.time = this.currentTime; this.stamp = performance.now(); this.rate = r; this.emit("ratechange");
  }

  private setState(s: number) {
    if (s === this.state) return;
    const was = this.state;
    this.time = this.currentTime; this.stamp = performance.now(); this.state = s;
    const resumed = was !== PLAYING && was !== BUFFERING;
    if (s === PLAYING) { if (resumed) this.emit("play"); this.emit("playing"); }
    else if (s === PAUSED) this.emit("pause");
    else if (s === BUFFERING) { if (resumed) this.emit("play"); this.emit("waiting"); }
    else if (s === ENDED) { if (was === PLAYING || was === BUFFERING) this.emit("pause"); this.emit("ended"); }
    if (this.loaded && (s === PAUSED || s === CUED || (was === BUFFERING && s === ENDED))) this.emit("canplay");
  }

  get playerReady() { return this.ready; }
  get currentTime() { return this.interpolated(this.state === PLAYING); }
  set currentTime(t: number) { this.time = t; this.stamp = this.seekAt = performance.now(); this.seekTarget = t; if (this.ready) this.command("seekTo", t, true); else this.startAt = t; this.emit("seeking"); }
  get paused() { return this.state !== PLAYING && this.state !== BUFFERING; }
  get ended() { return this.state === ENDED; }
  get readyState() { return this.loaded ? 4 : 0; }
  get buffered() { return this.ranges(this.loaded, Number.isFinite(this.dur) ? Math.max(this.loadedFraction * this.dur, this.time) : this.time); }
  get volume() { return this.vol; }
  set volume(v: number) { const n = Math.min(1, Math.max(0, v)); if (n === this.vol) return; this.vol = n; if (this.ready) this.command("setVolume", Math.round(n * 100)); this.emit("volumechange"); }
  get muted() { return this.isMuted; }
  set muted(m: boolean) { if (m === this.isMuted) return; this.isMuted = m; if (this.ready) this.command(m ? "mute" : "unMute"); this.emit("volumechange"); }
  get playbackRates(): readonly number[] { return this.speeds; }
  get playbackRate() { return this.rate; }
  set playbackRate(r: number) { if (!(r > 0) || r === this.rate) return; this.time = this.currentTime; this.stamp = performance.now(); this.rate = r; if (this.ready) this.command("setPlaybackRate", r); this.emit("ratechange"); }
  play(): Promise<void> { this.wantPaused = false; if (this.ready) this.command("playVideo"); return Promise.resolve(); }
  pause() { this.wantPaused = true; if (this.ready) this.command("pauseVideo"); }

  private command(func: string, ...args: unknown[]) { this.send({ event: "command", func, args, id: 1, channel: "widget" }); }
  private send(message: object) { this.post(JSON.stringify(message)); }
}
