import { expect, test } from "bun:test";
import { GONE_MS, SETTLE_MS } from "../src/lib/party/room";
import { partyOfTwo, statusOf } from "./partySim";

test("joining a paused party stays paused at the same frame", () => {
  const { sim, a, b, ma, mb } = partyOfTwo({}, { pauseFirst: true });
  const playedA: boolean[] = [];
  const unsub = a.room.getParty() && sim.every(() => playedA.push(!a.room.getParty()!.playback!.paused, !ma.paused), 50);
  mb.addEventListener("started", () => sim.after(() => mb.report(true), 100), { once: true });
  sim.run(15_000);
  unsub?.();
  expect(playedA.some(Boolean)).toBe(false);
  expect(b.room.getParty()!.playback!.paused && ma.paused && mb.paused).toBe(true);
  expect(Math.abs(ma.currentTime - mb.currentTime)).toBeLessThan(0.5);
  expect([statusOf(a.room.getParty()!, "member-2"), statusOf(b.room.getParty()!, "member-1")]).toEqual(["Paused", "Paused"]);
});

test("ten minutes of play with pauses and seeks keeps drifting players within a second", () => {
  const { sim, ma, mb } = partyOfTwo({ skew: 1.01, engineLag: 120, seekMs: 900 });
  (ma as unknown as { o: { skew: number } }).o.skew = 0.998;
  sim.run(10_000);
  let worst = 0, quietUntil = 0;
  const actions: [number, () => void][] = [
    [60, () => ma.pause()], [70, () => mb.play()], [150, () => (mb.currentTime += 300)], [260, () => mb.pause()],
    [275, () => ma.play()], [380, () => (ma.currentTime -= 120)], [470, () => mb.pause()], [480, () => mb.play()],
  ];
  for (let s = 1; s <= 600; s++) {
    for (const [at, act] of actions) if (at === s) { act(); quietUntil = s + 6; }
    sim.run(1000);
    if (s > quietUntil) worst = Math.max(worst, Math.abs(ma.currentTime - mb.currentTime));
  }
  expect(worst).toBeLessThan(1);
  expect(Math.abs(ma.currentTime - mb.currentTime)).toBeLessThan(0.65);
});

test("dropped actions, Away presence recovery, Leave Party, and dropped Loading updates", () => {
  const dropped = partyOfTwo();
  dropped.sim.run(5000);
  dropped.hub.dropMessages.add("member-2");
  dropped.mb.pause();
  dropped.sim.run(300);
  dropped.hub.dropMessages.clear();
  dropped.sim.run(15_000);
  expect(dropped.b.room.getParty()!.playback!.paused && dropped.ma.paused && dropped.mb.paused).toBe(true);
  expect(Math.abs(dropped.ma.currentTime - dropped.mb.currentTime)).toBeLessThan(0.5);

  const away = partyOfTwo();
  away.sim.run(5000);
  expect(statusOf(away.a.room.getParty()!, "member-2")).toBe("Watching");
  away.b.stop!();
  away.sim.run(SETTLE_MS + 1000);
  expect([statusOf(away.a.room.getParty()!, "member-2"), statusOf(away.b.room.getParty()!, "member-2")]).toEqual(["Away", "Away"]);
  const notes: string[] = [];
  const watchNotes = away.sim.every(() => away.a.room.getParty()!.notes.forEach((n) => notes.push(n.text)), 100);
  away.hub.lose("member-2");
  away.sim.run(GONE_MS * 3);
  watchNotes();
  expect(notes).not.toContain("left");
  expect(statusOf(away.a.room.getParty()!, "member-2")).toBe("Away");
  expect(away.b.room.getParty()!.members.map((m) => m.id)).toEqual(away.a.room.getParty()!.members.map((m) => m.id));

  away.b.room.leaveParty();
  expect(away.b.room.getParty()).toBeNull();
  away.sim.run(500);
  expect(statusOf(away.a.room.getParty()!, "member-2")).toBe("gone");
  expect(away.a.room.getParty()!.notes.map((n) => n.text)).toContain("left");

  const track = partyOfTwo();
  track.hub.dropTracks.add("member-2");
  track.sim.run(3000);
  expect(statusOf(track.b.room.getParty()!, "member-2")).toBe("Watching");
  track.hub.dropTracks.clear();
  track.sim.run(8000);
  expect(statusOf(track.a.room.getParty()!, "member-2")).toBe("Watching");
  expect(track.a.room.getParty()!.playback!.held).toBe(false);
});

test("remote pause acknowledges once, immediate local play/pause works even with unknown duration, and a hold stays temporary", () => {
  const { sim, a, b, mb } = partyOfTwo();
  sim.run(6000);
  mb.duration = 0;
  a.room.partyAct({ paused: true });
  sim.run(500);
  expect(mb.paused).toBe(true);
  const before = b.room.getParty()!.playback!.v;
  mb.report(true);
  mb.report(false);
  expect(b.room.getParty()!.playback).toMatchObject({ v: before + 2, paused: true });
  sim.run(2000);
  a.room.partyAct({ paused: false });
  sim.run(2000);
  b.room.setPartyWaiting(true);
  sim.run(3000);
  expect(b.room.getParty()!.playback).toMatchObject({ held: true, paused: false });
  mb.report(true);
  mb.report(false);
  expect(b.room.getParty()!.playback).toMatchObject({ held: true, paused: false });
  b.room.setPartyWaiting(false);
  sim.run(4000);
  expect(mb.paused).toBe(false);
});

test("a viewer seek waits for buffering, catch-up clamps to duration, and a host rewind can restart an ended player", () => {
  const { sim, a, b, mb } = partyOfTwo({ seekMs: 3000 });
  sim.run(8000);
  const v = b.room.getParty()!.playback!.v;
  mb.currentTime = 500;
  sim.run(2500);
  expect(b.room.getParty()!.playback!.v).toBe(v);
  sim.run(1500);
  expect(a.room.getParty()!.playback!.position).toBeCloseTo(500, 0);
  mb.duration = 510;
  a.room.partyAct({ position: 509.9, paused: true });
  sim.run(500);
  expect(mb.currentTime).toBe(509.5);
  sim.run(6500);
  mb.ended = true;
  a.room.partyAct({ position: 42, paused: false });
  sim.run(1000);
  expect(mb.ended).toBe(false);
  expect(mb.currentTime).toBeLessThan(44);
  sim.run(5000);
  expect(mb.paused).toBe(false);
  expect(mb.stats.echoes).toBe(0);
});
