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
