import { expect, test } from "bun:test";
import { YouTubeMedia, youtubeError } from "../src/components/player/youtubeMedia";
import { CAPTIONS_OFF, captionChoices, speedChoices } from "../src/lib/playback/youtubeMenus";

function setup() {
  const sent: { event: string; func?: string; args?: unknown[] }[] = [];
  const media = new YouTubeMedia((m) => sent.push(JSON.parse(m)));
  const events: string[] = [];
  for (const name of ["play", "pause", "waiting", "playing", "loadedmetadata", "timeupdate", "ended", "error", "seeking", "seeked", "titlechange"]) {
    media.addEventListener(name, () => events.push(name));
  }
  const say = (event: string, info?: unknown) => media.receive(JSON.stringify({ event, info }));
  const commands = () => sent.filter((m) => m.event === "command").map((m) => [m.func, ...(m.args ?? [])]);
  return { media, sent, events, say, commands };
}

test("commands wait until ready; starts playing or paused where requested; onReady is idempotent", () => {
  const { media, say, commands } = setup();
  let ready = 0;
  media.addEventListener("playerready", () => ready++);
  expect(media.playerReady).toBe(false);
  media.volume = 0.5;
  media.load(42);
  expect(commands()).toEqual([]);
  say("onReady");
  expect(commands()).toEqual([
    ["addEventListener", "onStateChange"], ["addEventListener", "onError"], ["addEventListener", "onPlaybackRateChange"],
    ["setVolume", 50], ["unMute"], ["seekTo", 42, true], ["playVideo"],
  ]);
  say("onReady");
  expect(commands()).toHaveLength(7);
  expect(ready).toBe(1);
  expect(media.playerReady).toBe(true);

  const p = setup();
  p.media.pause();
  p.media.load(null);
  p.say("onReady");
  expect(p.commands().at(-1)).toEqual(["pauseVideo"]);
});

test("reports become video element events and controls become commands", () => {
  const { media, say, events } = setup();
  say("onReady");
  say("infoDelivery", { duration: 600, currentTime: 0, playerState: 3, videoData: { title: "An Open Film" } });
  expect([media.duration, media.readyState, media.title, media.paused]).toEqual([600, 4, "An Open Film", false]);
  say("onStateChange", 1);
  say("infoDelivery", { currentTime: 12.5, videoLoadedFraction: 0.5 });
  expect(media.currentTime).toBeGreaterThanOrEqual(12.5);
  expect(media.buffered.end(0)).toBe(300);
  say("onStateChange", 2);
  expect(media.paused).toBe(true);
  say("onStateChange", 1);
  say("onStateChange", 0);
  expect(media.ended).toBe(true);
  expect(events).toEqual(["loadedmetadata", "titlechange", "play", "waiting", "timeupdate", "playing", "timeupdate", "pause", "play", "playing", "pause", "ended"]);

  const c = setup();
  c.say("onReady");
  const before = c.commands().length;
  c.media.pause(); void c.media.play(); c.media.muted = true; c.media.volume = 0.25; c.media.playbackRate = 1.5; c.media.currentTime = 90;
  expect(c.commands().slice(before)).toEqual([["pauseVideo"], ["playVideo"], ["mute"], ["setVolume", 25], ["setPlaybackRate", 1.5], ["seekTo", 90, true]]);
  expect(c.events.at(-1)).toBe("seeking");
  expect(c.media.currentTime).toBe(90);
});

test("a report from before a seek landed doesn't move the time back", () => {
  const { media, say, events } = setup();
  say("onReady");
  say("infoDelivery", { duration: 600, currentTime: 10, playerState: 2 });
  media.currentTime = 300;
  say("infoDelivery", { currentTime: 10.2 });
  expect(media.currentTime).toBe(300);
  say("infoDelivery", { currentTime: 300.1 });
  expect(media.currentTime).toBe(300.1);
  expect(events.filter((e) => e === "seeked")).toHaveLength(1);
});

test("errors say why, and junk messages are dropped", () => {
  const { media, say, events } = setup();
  for (const junk of ["not json", "null", "[]", '{"event":5}', '{"event":"infoDelivery","info":"x"}', '{"event":"infoDelivery","info":{"duration":"600","currentTime":null}}']) {
    media.receive(junk);
  }
  media.receive({ event: "onStateChange", info: "1" });
  expect(events).toEqual([]);
  expect(media.duration).toBeNaN();
  say("onError", 150);
  expect(events).toEqual(["error"]);
  expect(media.error).toEqual({ code: 150, message: youtubeError(150) });
  expect(youtubeError(100)).toContain("private");
  expect(youtubeError(999)).toContain("999");
});

test("#383: canplay on paused/cued stops, single play across buffer, and party play forwarding", async () => {
  const { media, say } = setup();
  const ready: number[] = [];
  media.addEventListener("canplay", () => ready.push(media.currentTime));
  say("onReady");
  say("onStateChange", 2);
  expect(ready).toHaveLength(0);
  say("infoDelivery", { duration: 600, currentTime: 0 });
  expect(ready).toHaveLength(1);
  say("onStateChange", 1); say("onStateChange", 3); say("onStateChange", 2);
  expect(ready).toHaveLength(2);
  expect(media.paused).toBe(true);
  say("onStateChange", 5);
  expect(ready).toHaveLength(3);

  const b = setup();
  b.say("onReady");
  b.say("infoDelivery", { duration: 600, currentTime: 0, playerState: 2 });
  b.events.length = 0;
  b.say("onStateChange", 3); b.say("onStateChange", 1); b.say("onStateChange", 3); b.say("onStateChange", 1);
  expect(b.events).toEqual(["play", "waiting", "playing", "waiting", "playing"]);

  const { createPartyFollower } = await import("../src/components/player/partyFollower");
  const p = setup();
  p.say("onReady");
  p.say("infoDelivery", { duration: 600, currentTime: 12, playerState: 2 });
  let t = 0;
  const room = { v: 1, by: "a", media: { videoId: "yt:abc", type: "movie" }, paused: true, held: false, position: 12, lag: 0 } as never;
  const acts: { paused?: boolean }[] = [];
  const f = createPartyFollower({ media: p.media, videoId: "yt:abc", room: () => room, act: (x) => void acts.push(x), expected: () => 12, now: () => t, started: () => true, buffering: () => false });
  p.media.addEventListener("play", f.onPlayPause);
  p.media.addEventListener("pause", f.onPlayPause);
  f.tick();
  t = 5000;
  p.media.play();
  p.say("onStateChange", 3);
  p.say("onStateChange", 1);
  expect(acts).toContainEqual(expect.objectContaining({ paused: false }));
});

test("#434: speeds, reload restoration, and Captions menu ordering", () => {
  const { media, say, commands } = setup();
  const changes: string[] = [];
  media.addEventListener("ratechange", () => changes.push(`rate ${media.playbackRate}`));
  media.addEventListener("speedschange", () => changes.push(`speeds ${media.playbackRates.join()}`));
  say("onReady");
  expect(media.playbackRates).toEqual([]);
  say("infoDelivery", { availablePlaybackRates: [2, 0.25, 1, "x", 1.5, -1, 0.5] });
  expect(media.playbackRates).toEqual([0.25, 0.5, 1, 1.5, 2]);
  media.playbackRate = 1.25;
  expect(commands().at(-1)).toEqual(["setPlaybackRate", 1.25]);
  say("onPlaybackRateChange", 1);
  expect(media.playbackRate).toBe(1);
  say("infoDelivery", { playbackRate: 1.5, availablePlaybackRates: [0.25, 0.5, 1, 1.5, 2] });
  expect(media.playbackRate).toBe(1.5);
  expect(changes).toEqual(["speeds 0.25,0.5,1,1.5,2", "rate 1.25", "rate 1", "rate 1.5"]);
  expect(speedChoices(media.playbackRates, [1, 2])).toEqual([0.25, 0.5, 1, 1.5, 2]);
  expect(speedChoices([], [1, 2])).toEqual([1, 2]);

  const r = setup();
  r.say("onReady");
  r.say("infoDelivery", { duration: 600, currentTime: 80, playerState: 2 });
  r.media.playbackRate = 1.5;
  r.media.reload();
  const before = r.commands().length;
  r.media.volume = 0.3;
  expect(r.commands()).toHaveLength(before);
  r.say("onReady");
  expect(r.commands().slice(before)).toEqual([
    ["addEventListener", "onStateChange"], ["addEventListener", "onError"], ["addEventListener", "onPlaybackRateChange"],
    ["setVolume", 30], ["unMute"], ["setPlaybackRate", 1.5], ["seekTo", 80, true], ["pauseVideo"],
  ]);
  expect(r.media.playerReady).toBe(true);

  const choices = captionChoices("ja");
  expect(choices[0]).toEqual({ id: CAPTIONS_OFF, label: "Off" });
  expect(choices[1].id).toBe("ja");
  expect(choices.filter((c) => c.id === "ja")).toHaveLength(1);
  expect(captionChoices("original")[1].id).toBe("en");
  expect(captionChoices("")[1].id).toBe("en");
});
