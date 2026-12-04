import { expect, test } from "bun:test";
import { AirPlayCast, airPlaySupported } from "../../src/components/player/airplay";
import type { MediaLike } from "../../src/components/player/mpvMedia";

class FakePlayer extends EventTarget {
  currentTime = 0;
  paused = true;
  play() { this.paused = false; return Promise.resolve(); }
  pause() { this.paused = true; }
}

function airPlayVideo() {
  const el = document.createElement("video");
  const s = { wireless: false, picker: 0, time: 0, paused: true };
  Object.defineProperties(el, {
    webkitCurrentPlaybackTargetIsWireless: { get: () => s.wireless },
    webkitShowPlaybackTargetPicker: { value: () => s.picker++ },
    currentTime: { get: () => s.time, set: (t: number) => (s.time = t) },
    paused: { get: () => s.paused },
    play: { value: () => ((s.paused = false), Promise.resolve()) },
    pause: { value: () => void (s.paused = true) },
    load: { value: () => {} },
  });
  const fire = (type: string, extra: object = {}) => el.dispatchEvent(Object.assign(new Event(type), extra));
  return { el, s, fire, available: () => fire("webkitplaybacktargetavailabilitychanged", { availability: "available" }) };
}

test("#19: AirPlay support, mpv availability & error gating, and picker", () => {
  expect(airPlaySupported()).toBe(false);

  const v1 = airPlayVideo();
  const c1 = new AirPlayCast(new FakePlayer() as unknown as MediaLike, v1.el, "https://media.example.com/film.mp4");
  expect([v1.el.getAttribute("x-webkit-airplay"), v1.el.getAttribute("src")]).toEqual(["allow", "https://media.example.com/film.mp4"]);
  v1.available();
  expect(c1.current.available).toBe(false);
  v1.fire("loadedmetadata");
  expect(c1.current.available).toBe(true);
  c1.pick();
  expect(v1.s.picker).toBe(1);
  c1.dispose();

  const v2 = airPlayVideo();
  const c2 = new AirPlayCast(new FakePlayer() as unknown as MediaLike, v2.el, "https://media.example.com/film.mkv");
  v2.available();
  v2.fire("error");
  expect(c2.current.available).toBe(false);
  c2.dispose();
});

test("#19: mpv handoff (playing & paused) and built-in element pass-through", () => {
  const mpv = Object.assign(new FakePlayer(), { currentTime: 754, paused: false });
  const v = airPlayVideo();
  const cast = new AirPlayCast(mpv as unknown as MediaLike, v.el, "https://media.example.com/film.mp4");
  let changes = 0;
  cast.addEventListener("change", () => changes++);
  v.available();
  v.fire("loadedmetadata");

  v.s.wireless = true;
  v.fire("webkitcurrentplaybacktargetiswirelesschanged");
  expect([cast.current.casting, cast.media, mpv.paused, v.s.time, v.s.paused]).toEqual([true, v.el as unknown as MediaLike, true, 754, false]);

  v.s.time = 1500;
  v.s.wireless = false;
  v.fire("webkitcurrentplaybacktargetiswirelesschanged");
  expect([cast.current.casting, cast.media, mpv.currentTime, mpv.paused, v.s.paused]).toEqual([false, null, 1500, false, true]);
  expect(changes).toBeGreaterThanOrEqual(3);
  cast.dispose();
  expect(v.el.getAttribute("src")).toBe(null);

  const mpv2 = Object.assign(new FakePlayer(), { currentTime: 30 });
  const v2 = airPlayVideo();
  const c2 = new AirPlayCast(mpv2 as unknown as MediaLike, v2.el, "https://media.example.com/film.mp4");
  v2.s.wireless = true;
  v2.fire("webkitcurrentplaybacktargetiswirelesschanged");
  expect([v2.s.time, v2.s.paused]).toEqual([30, true]);
  c2.dispose();

  const v3 = airPlayVideo();
  v3.s.time = 99;
  const c3 = new AirPlayCast(v3.el as unknown as MediaLike, v3.el);
  expect(v3.el.getAttribute("src")).toBe(null);
  v3.available();
  expect(c3.current.available).toBe(true);
  v3.s.wireless = true;
  v3.fire("webkitcurrentplaybacktargetiswirelesschanged");
  expect([c3.current.casting, c3.media, v3.s.time]).toEqual([true, null, 99]);
  c3.dispose();
});
