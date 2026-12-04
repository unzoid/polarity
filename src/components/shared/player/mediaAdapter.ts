export interface MediaLike extends EventTarget {
  currentTime: number;
  readonly duration: number;
  readonly paused: boolean;
  readonly ended: boolean;
  readonly readyState: number;
  readonly buffered: TimeRanges;
  volume: number;
  muted: boolean;
  playbackRate: number;
  play(): Promise<void>;
  pause(): void;
}

export abstract class MediaAdapter extends EventTarget implements MediaLike {
  protected time = 0;
  protected stamp = performance.now();
  protected dur = NaN;
  protected rate = 1;
  protected vol = 1;
  protected isMuted = false;

  protected emit(type: string) { this.dispatchEvent(new Event(type)); }
  protected interpolated(active: boolean) {
    if (!active) return this.time;
    const t = this.time + ((performance.now() - this.stamp) / 1000) * this.rate;
    return Number.isFinite(this.dur) ? Math.min(t, this.dur) : t;
  }
  protected ranges(loaded: boolean, end: number): TimeRanges {
    return { length: loaded ? 1 : 0, start: () => 0, end: () => end } as TimeRanges;
  }

  abstract get currentTime(): number;
  abstract set currentTime(t: number);
  get duration() { return this.dur; }
  abstract get paused(): boolean;
  abstract get ended(): boolean;
  abstract get readyState(): number;
  abstract get buffered(): TimeRanges;
  get volume() { return this.vol; }
  set volume(v: number) { this.vol = v; }
  get muted() { return this.isMuted; }
  set muted(m: boolean) { this.isMuted = m; }
  get playbackRate() { return this.rate; }
  set playbackRate(r: number) { this.rate = r; }
  abstract play(): Promise<void>;
  abstract pause(): void;
}
