import type { MediaLike } from "./mpvMedia";

interface AirPlayElement extends HTMLVideoElement {
  webkitShowPlaybackTargetPicker?: () => void;
  readonly webkitCurrentPlaybackTargetIsWireless?: boolean;
}

const AVAILABILITY = "webkitplaybacktargetavailabilitychanged";
const WIRELESS = "webkitcurrentplaybacktargetiswirelesschanged";

export const airPlaySupported = (): boolean => typeof window !== "undefined" && "WebKitPlaybackTargetAvailabilityEvent" in window;

export function castableUrl(url: string, headers?: Record<string, string> | null): boolean {
  if (headers && Object.keys(headers).length) return false;
  let u: URL;
  try { u = new URL(url); } catch { return false; }
  if (u.protocol !== "http:" && u.protocol !== "https:") return false;
  const host = u.hostname.replace(/^\[|\]$/g, "").toLowerCase();
  return !(host === "localhost" || host.endsWith(".localhost") || host === "::1" || /^127\./.test(host) || host === "0.0.0.0");
}

export interface CastState {
  available: boolean;
  casting: boolean;
}

export class AirPlayCast extends EventTarget {
  private state: CastState = { available: false, casting: false };
  private receiver = false;
  private playable: boolean;
  private readonly off: (() => void)[] = [];

  constructor(private readonly base: MediaLike, readonly el: HTMLVideoElement, url?: string) {
    super();
    el.setAttribute("x-webkit-airplay", "allow");
    const own = (el as MediaLike) !== base;
    this.playable = !own;
    this.listen(AVAILABILITY, (e) => {
      this.receiver = (e as Event & { availability?: string }).availability === "available";
      this.update();
    });
    this.listen(WIRELESS, () => this.onWireless());
    if (own) {
      this.listen("loadedmetadata", () => { this.playable = true; this.update(); });
      this.listen("error", () => { this.playable = false; this.update(); });
      el.preload = "metadata";
      if (url) el.src = url;
    }
  }

  get current(): CastState { return this.state; }
  get media(): MediaLike | null { return this.state.casting && (this.el as MediaLike) !== this.base ? this.el : null; }
  pick() { (this.el as AirPlayElement).webkitShowPlaybackTargetPicker?.(); }

  dispose() {
    this.off.splice(0).forEach((f) => f());
    if ((this.el as MediaLike) !== this.base) {
      this.el.pause();
      this.el.removeAttribute("src");
      this.el.load();
    }
  }

  private listen(type: string, fn: (e: Event) => void) {
    this.el.addEventListener(type, fn);
    this.off.push(() => this.el.removeEventListener(type, fn));
  }

  private onWireless() {
    const wireless = !!(this.el as AirPlayElement).webkitCurrentPlaybackTargetIsWireless;
    if (wireless === this.state.casting) return;
    if ((this.el as MediaLike) !== this.base) {
      const [from, to] = wireless ? [this.base, this.el as MediaLike] : [this.el as MediaLike, this.base];
      const { currentTime: at, paused } = from;
      from.pause();
      to.currentTime = at;
      if (!paused) to.play().catch(() => {});
    }
    this.state = { ...this.state, casting: wireless };
    this.update(true);
  }

  private update(force = false) {
    const available = this.state.casting || (this.receiver && this.playable);
    if (!force && available === this.state.available) return;
    this.state = { ...this.state, available };
    this.dispatchEvent(new Event("change"));
  }
}
