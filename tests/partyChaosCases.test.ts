// Scripted regressions found by tests/partyChaos.test.ts on the fault-injecting server.
import { expect, test } from "bun:test";
import { ECHO_MISSES, GHOST_MS, GONE_MS, HEAL_MS, PING_MS, PRESENCE_WINDOW_MS, STALL_HOLD_MAX_MS, STALL_WINDOW_MS } from "../src/lib/party/room";
import { stallShownAfter } from "../src/components/player/partyFollower";
import { ChaosHub, rng } from "./partyChaos";
import { MEDIA, setup, stall, statusOf, type Member } from "./partySim";

const id = (i: number) => `member-${i + 1}`;
const timeline = (m: Member) => { const p = m.room.getParty()?.playback; return p && { v: p.v, by: p.by, paused: p.paused }; };
const held = (m: Member) => !!m.room.getParty()!.playback!.held;
const leave = (m: Member) => { m.stop!(); m.room.leaveParty(); };

function openRoom() {
  const s = setup((sim) => new ChaosHub(sim, rng(1)));
  const [a, b] = [s.member(), s.member()];
  s.watch(a, 100);
  s.sim.run(2000);
  a.room.startParty(MEDIA, 100, false, { name: "Ash", avatar: "" });
  s.sim.run(1000);
  return { ...s, a, b, code: a.room.getParty()!.code };
}

function party(n: number) {
  const s = setup((sim) => new ChaosHub(sim, rng(1)));
  const ms: Member[] = Array.from({ length: n }, () => s.member());
  const first = s.watch(ms[0], 100);
  s.sim.run(2000);
  ms[0].room.startParty(MEDIA, first.currentTime, false, { name: "Ash", avatar: "" });
  s.sim.run(1000);
  const code = ms[0].room.getParty()!.code;
  for (const m of ms.slice(1)) {
    m.room.joinParty(code, { name: "Guest", avatar: "" }).catch(() => {});
    s.sim.run(1500);
    expect(m.room.getParty()?.playback).toBeTruthy();
    s.watch(m, m.room.partyPosition(MEDIA.videoId)!);
  }
  s.sim.run(5000);
  return { ...s, ms };
}

function stallParty(on: boolean) {
  const p = party(3);
  p.ms[0].room.setRules({ stall: on });
  p.sim.run(3000);
  return p;
}

function watchHeld(sim: ReturnType<typeof party>["sim"], a: Member, fn: () => void, step = 100) {
  let seen = false;
  const stop = sim.every(() => (seen ||= held(a)), step);
  fn();
  stop();
  return seen;
}

test("an action the host missed still reaches it when the host's heartbeat carries someone else's timeline", () => {
  const { sim, hub, ms } = party(3);
  ms[1].media!.currentTime += 60;
  sim.run(3000);
  hub.lost.add(`${id(2)}>*`);
  ms[2].media!.pause();
  sim.run(500);
  hub.lost.clear();
  sim.run(12_000);
  for (const m of ms) expect(timeline(m)).toEqual(timeline(ms[2]));
  expect(ms.every((m) => m.media!.paused)).toBe(true);
});

test("a member who missed an action takes it from the host after its author has left", () => {
  const { sim, hub, ms } = party(3);
  hub.lost.add(`${id(1)}>${id(2)}`);
  ms[1].media!.pause();
  sim.run(1000);
  leave(ms[1]);
  sim.run(1000);
  hub.lost.clear();
  sim.run(12_000);
  expect(timeline(ms[2])).toEqual(timeline(ms[0]));
  expect(ms[2].media!.paused).toBe(true);
});

test("a member can't pass off its own timeline as a member's who's still here", () => {
  const { sim, hub, ms } = party(3);
  const before = timeline(ms[0])!, p = ms[0].room.getParty()!.playback!;
  hub.inject(id(2), { t: "state", from: id(2), tl: { v: p.v + 1, by: id(0), media: p.media, paused: true, held: false, position: 10, lag: 0 } });
  sim.run(2000);
  expect([timeline(ms[0]), timeline(ms[1])]).toEqual([before, before]);
});

test("a joiner whose connection drops while it waits to be let in still gets in", () => {
  const { sim, hub, b, code } = openRoom();
  let result = "";
  b.room.joinParty(code, { name: "Bea", avatar: "" }).then(() => (result = "joined"), (e: Error) => (result = e.message));
  sim.run(300);
  hub.drop(id(1), 4000, 1000);
  sim.run(10_000);
  expect(b.room.getParty()?.knocking).toBe(false);
  expect(b.room.getParty()?.playback).toBeTruthy();
  return Promise.resolve().then(() => expect(result).toBe("joined"));
});

test("a member who said bye stays gone, even if a presence list still has it", () => {
  const { sim, hub, ms } = party(3);
  hub.missPresence.add(id(0));
  const seen: string[][] = [];
  const watch = sim.every(() => seen.push(ms[0].room.getParty()!.members.map((m) => m.id)), 100);
  leave(ms[1]);
  sim.run(500);
  hub.missPresence.clear();
  ms[2].room.setPartyBuffering(true);
  sim.run(GHOST_MS);
  watch();
  const after = seen.slice(seen.findIndex((list) => !list.includes(id(1))));
  expect(after.length).toBeGreaterThan(0);
  expect(after.some((list) => list.includes(id(1)))).toBe(false);
  expect(ms[0].room.getParty()!.hostId).toBe(id(0));
});

test("a new host that never got the room's rules still ends up with the same rules as everyone", () => {
  const { sim, hub, ms } = party(3);
  hub.lost.add(`${id(0)}>${id(1)}`);
  ms[0].room.setRules({ wait: false });
  sim.run(1000);
  leave(ms[0]);
  sim.run(1000);
  hub.lost.clear();
  sim.run(15_000);
  const [b, c] = [ms[1].room.getParty()!, ms[2].room.getParty()!];
  expect([b.hostId, c.hostId]).toEqual([id(1), id(1)]);
  expect(c.rules).toEqual(b.rules);
});

test("a status update one member missed is noticed from the pings and sent again", () => {
  const { sim, hub, ms: [a, b] } = party(2);
  hub.missPresence.add(id(0));
  b.stop!();
  sim.run(500);
  hub.missPresence.clear();
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Watching");
  sim.run(5000 + HEAL_MS + 1000);
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Away");
});

test("a member missing from one device's presence but still talking is shown as connected, and its entry comes back", () => {
  const { sim, hub, ms: [a] } = party(2);
  const shown: string[] = [];
  const watch = sim.every(() => shown.push(statusOf(a.room.getParty()!, id(1))), 100);
  hub.lose(id(1));
  sim.run(500);
  expect(a.room.getParty()!.members.find((m) => m.id === id(1))).toBeTruthy();
  hub.missPresence.add(id(0));
  sim.run(HEAL_MS * 2);
  hub.missPresence.clear();
  sim.run(PRESENCE_WINDOW_MS);
  watch();
  expect(shown).not.toContain("Disconnected");
  expect(shown).not.toContain("gone");
  expect(a.room.partyLog()).toContain(`${id(1)} back in presence`);
});

test("a member whose leaving nobody heard of is taken as gone once it's been silent long enough", () => {
  const { sim, hub, ms } = party(3);
  hub.lost.add(`${id(2)}>${id(1)}`);
  hub.missPresence.add(id(1));
  leave(ms[2]);
  sim.run(1000);
  hub.missPresence.clear();
  hub.lost.clear();
  expect(ms[1].room.getParty()!.members.map((m) => m.id)).toContain(id(2));
  sim.run(GHOST_MS + GONE_MS + 3000);
  expect(ms[1].room.getParty()!.members.map((m) => m.id)).not.toContain(id(2));
});

test("a connection that dies without a word is noticed from the pings and opened again", () => {
  const { sim, hub, ms: [a, b] } = party(2);
  hub.silent(id(1), 300_000, 10_000);
  sim.run(PING_MS * (ECHO_MISSES + 1) + 10_000);
  expect(b.room.getParty()!.status).toBe("live");
  expect(hub.connected(id(1))).toBe(true);
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Watching");
  a.media!.pause();
  sim.run(3000);
  expect(timeline(b)).toEqual(timeline(a));
});

test("a member let in without the timeline asks again instead of waiting for the heartbeat", () => {
  const { sim, hub, b, code } = openRoom();
  sim.run(2000);
  hub.lost.add(`${id(0)}>${id(1)}:state`);
  b.room.joinParty(code, { name: "Bea", avatar: "" }).catch(() => {});
  sim.run(1500);
  hub.lost.clear();
  expect(b.room.getParty()!.knocking).toBe(false);
  expect(b.room.getParty()!.playback).toBeNull();
  sim.run(HEAL_MS + 1000);
  expect(b.room.getParty()!.playback).toBeTruthy();
});

test("joining, leaving/rejoining player and server-closed channels (#227)", () => {
  const p = party(2);
  const [a, b] = p.ms;
  expect(p.hub.tracks.get(id(1))).toBeLessThanOrEqual(3);
  expect(p.hub.closedByServer).toBe(0);
  expect(b.room.getParty()!.status).toBe("live");
  expect(b.room.partyLog()).toMatch(/round trip \d+ ms/);

  for (let i = 0; i < 6; i++) {
    b.stop!(); p.sim.run(700);
    p.watch(b, b.room.partyPosition(MEDIA.videoId)!); p.sim.run(900);
  }
  p.sim.run(35_000);
  expect(p.hub.closedByServer).toBe(0);
  expect([statusOf(a.room.getParty()!, id(1)), statusOf(b.room.getParty()!, id(0))]).toEqual(["Watching", "Watching"]);
  a.media!.pause();
  p.sim.run(3000);
  expect(timeline(b)).toEqual(timeline(a));
  expect(b.media!.paused).toBe(true);

  const p2 = party(2);
  p2.hub.presenceLimit = { max: 0, windowMs: 1000 };
  p2.ms[1].room.setPartyBuffering(true);
  while (!p2.hub.closedByServer) p2.sim.run(10);
  p2.hub.presenceLimit = null;
  p2.sim.run(3000);
  expect(p2.hub.closedByServer).toBe(1);
  expect(p2.hub.connected(id(1))).toBe(true);
  expect(p2.ms[1].room.partyLog()).toContain("closed by the server");
  p2.ms[0].media!.pause();
  p2.sim.run(2000);
  expect(timeline(p2.ms[1])).toEqual(timeline(p2.ms[0]));
});

test("a change the host refused doesn't survive: the member goes back to the host's timeline", () => {
  const { sim, hub, watch, a, b, code } = openRoom();
  a.media!.pause();
  sim.run(2000);
  expect(timeline(a)!.paused).toBe(true);
  b.room.joinParty(code, { name: "Bea", avatar: "" }).catch(() => {});
  while (!a.room.partyLog().includes(`let ${id(1)} in`)) sim.run(10);
  hub.missPresence.add(id(0));
  sim.run(1500);
  watch(b, b.room.partyPosition(MEDIA.videoId)!);
  sim.run(3000);
  b.media!.play();
  sim.run(3000);
  hub.missPresence.clear();
  b.room.setPartyBuffering(true); sim.run(500); b.room.setPartyBuffering(false);
  sim.run(15_000);
  expect(timeline(b)).toEqual(timeline(a));
  expect(timeline(a)!.by).toBe(id(0));
  expect(a.media!.paused && b.media!.paused).toBe(true);
  sim.run(PRESENCE_WINDOW_MS);
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Paused");
});

test("host shows talking-but-missing member as reconnecting, and presence budget avoids redundant asks", () => {
  const { sim, hub, ms: [a] } = party(2);
  hub.lose(id(1)); sim.run(200);
  hub.missPresence.add(id(0)); sim.run(HEAL_MS * 3);
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Reconnecting");
  hub.missPresence.clear(); sim.run(PRESENCE_WINDOW_MS);
  expect(statusOf(a.room.getParty()!, id(1))).toBe("Watching");

  const p2 = party(2);
  const [a2, b2] = p2.ms;
  const asks = () => a2.room.partyLog().split("\n").filter((l) => l.includes(`asked ${id(1)} for its entry`)).length;
  const seqOf = (m: Member) => m.room.getParty()!.members.find((x) => x.id === id(1))!.seq;
  p2.sim.run(PRESENCE_WINDOW_MS);
  const before = asks();
  for (let i = 0; i < 8; i++) { b2.room.setPartyBuffering(i % 2 === 0); p2.sim.run(1500); }
  const changed = seqOf(b2);
  p2.sim.run(8000);
  expect(asks()).toBe(before);
  p2.hub.inject(id(1), { t: "presence", from: id(0), to: id(1) });
  p2.sim.run(100);
  expect(seqOf(b2)).toBe(changed);
  p2.sim.run(PRESENCE_WINDOW_MS * 2);
  expect(seqOf(a2)).toBe(seqOf(b2));
  const settled = asks();
  p2.sim.run(PRESENCE_WINDOW_MS);
  expect(asks()).toBe(settled);
});

test("seeking while paused: multi-member, stepped debounce, and host-only enforcement", () => {
  const { sim, ms } = party(3);
  ms[0].media!.pause(); sim.run(3000);
  for (const [who, by] of [[1, 300], [0, 900], [2, 1.5]] as const) {
    const m = ms[who].media!, to = by < 10 ? m.currentTime + by : by;
    m.currentTime = to; sim.run(3000);
    for (const o of ms) {
      const p = o.room.getParty()!.playback!;
      expect(p.paused && o.media!.paused).toBe(true);
      expect(p.position).toBeCloseTo(to, 1);
      expect(Math.abs(o.media!.currentTime - to)).toBeLessThan(0.2);
    }
  }

  const p2 = party(2);
  p2.ms[0].media!.pause(); p2.sim.run(3000);
  const v = p2.ms[0].room.getParty()!.playback!.v, m = p2.ms[1].media!, from = m.currentTime;
  for (let i = 0; i < 8; i++) { m.currentTime += 1; p2.sim.run(100); }
  p2.sim.run(3000);
  for (const o of p2.ms) {
    const p = o.room.getParty()!.playback!;
    expect(p.v).toBe(v + 1);
    expect(p.position).toBeCloseTo(from + 8, 1);
    expect(o.media!.paused).toBe(true);
  }

  const p3 = party(2);
  p3.ms[0].room.setRules({ control: "host" }); p3.ms[0].media!.pause(); p3.sim.run(3000);
  const before = timeline(p3.ms[0]), at = p3.ms[0].room.getParty()!.playback!.position;
  p3.ms[1].media!.currentTime = at + 120; p3.sim.run(3000);
  for (const o of p3.ms) {
    expect(timeline(o)).toEqual(before);
    expect(Math.abs(o.media!.currentTime - at)).toBeLessThan(0.2);
  }
});

test("stall holding (#238, #383): hold/resume, give-up, 3-per-window cap, thresholds, paused and start/seek grace", () => {
  // Hold and resume together
  const p1 = stallParty(true);
  const [a1, b1, c1] = p1.ms;
  const stoppedAt = b1.media!.currentTime;
  stall(p1.sim, b1, 8000); p1.sim.run(4000);
  for (const m of p1.ms) expect(held(m)).toBe(true);
  expect(a1.media!.paused && c1.media!.paused).toBe(true);
  expect(a1.room.getParty()!.members.find((m) => m.id === id(1))!.buffering).toBe(true);
  expect(Math.abs(a1.room.getParty()!.playback!.position - stoppedAt)).toBeLessThan(0.3);
  p1.sim.run(3000);
  expect(Math.abs(a1.media!.currentTime - stoppedAt)).toBeLessThan(0.6);
  p1.sim.run(6000);
  for (const m of p1.ms) expect(held(m)).toBe(false);
  expect(p1.ms.every((m) => !m.media!.paused)).toBe(true);
  const at = p1.ms.map((m) => m.media!.currentTime);
  expect(Math.max(...at) - Math.min(...at)).toBeLessThan(0.5);
  expect(a1.room.partyLog()).toContain(`holding for ${id(1)}: buffering`);

  // Long stall gives up and member catches up
  const p2 = stallParty(true);
  const [a2, b2] = p2.ms;
  stall(p2.sim, b2, STALL_HOLD_MAX_MS + 20_000); p2.sim.run(5000);
  expect(held(a2)).toBe(true);
  p2.sim.run(STALL_HOLD_MAX_MS);
  for (const m of p2.ms) expect(held(m)).toBe(false);
  expect(a2.media!.paused).toBe(false);
  expect(statusOf(a2.room.getParty()!, id(1))).toBe("Buffering");
  p2.sim.run(10_000); expect(held(a2)).toBe(false);
  p2.sim.run(10_000);
  expect(statusOf(a2.room.getParty()!, id(1))).toBe("Watching");
  expect(Math.abs(b2.media!.currentTime - a2.media!.currentTime)).toBeLessThan(0.5);

  // 3 holds per window cap, then re-enables after window
  const p3 = stallParty(true);
  const [a3, b3] = p3.ms;
  const holds = Array.from({ length: 4 }, () => watchHeld(p3.sim, a3, () => { stall(p3.sim, b3, 6000); p3.sim.run(14_000); }));
  expect(holds).toEqual([true, true, true, false]);
  expect(statusOf(a3.room.getParty()!, id(1))).toBe("Watching");
  p3.sim.run(STALL_WINDOW_MS); stall(p3.sim, b3, 6000); p3.sim.run(4000);
  expect(held(a3)).toBe(true);

  // Under threshold never holds
  const p4 = stallParty(true);
  expect(watchHeld(p4.sim, p4.ms[0], () => { for (const ms_ of [800, 1300, 1500]) { stall(p4.sim, p4.ms[1], ms_); p4.sim.run(8000); } }, 50)).toBe(false);
  expect(p4.ms[0].media!.paused).toBe(false);

  // Default stall=false shows Buffering and plays on
  const p5 = stallParty(false);
  expect(p5.ms[0].room.getParty()!.rules.stall).toBe(false);
  expect(watchHeld(p5.sim, p5.ms[0], () => {
    stall(p5.sim, p5.ms[1], 8000); p5.sim.run(4000);
    expect(statusOf(p5.ms[0].room.getParty()!, id(1))).toBe("Buffering");
    p5.sim.run(10_000);
  })).toBe(false);
  expect(p5.ms[0].media!.paused).toBe(false);

  // Paused room doesn't hold on stall, and play resumes cleanly
  const p6 = stallParty(true);
  p6.ms[0].media!.pause(); p6.sim.run(3000);
  expect(watchHeld(p6.sim, p6.ms[0], () => { stall(p6.sim, p6.ms[1], 8000); p6.sim.run(10_000); })).toBe(false);
  expect(p6.ms[0].room.partyLog()).not.toContain(`holding for ${id(1)}`);
  p6.ms[0].media!.play(); p6.sim.run(3000);
  expect(p6.ms.every((m) => !m.media!.paused)).toBe(true);

  // Start/seek buffering grace vs mid-video stall
  const p7 = stallParty(true);
  expect(watchHeld(p7.sim, p7.ms[0], () => { stall(p7.sim, p7.ms[1], 2500, stallShownAfter(0)); p7.sim.run(8000); }, 50)).toBe(false);
  expect(watchHeld(p7.sim, p7.ms[0], () => { stall(p7.sim, p7.ms[1], 2500, stallShownAfter(60_000)); p7.sim.run(8000); }, 50)).toBe(true);
  expect(p7.ms.every((m) => !m.media!.paused)).toBe(true);
});
