// Scripted regressions found by tests/partyChaos.test.ts on the fault-injecting server.
import { expect, test } from "bun:test";
import { ECHO_MISSES, GHOST_MS, GONE_MS, HEAL_MS, LIVE_MS, PING_MS, PRESENCE_WINDOW_MS, STALL_HOLD_MAX_MS, STALL_WINDOW_MS } from "../src/lib/party/room";
import { stallShownAfter } from "../src/components/player/partyFollower";
import { CALM, ChaosHub, rng } from "./partyChaos";
import { MEDIA, setup, stall, statusOf, measureParty, printMetrics, type WatchMetrics, type Member } from "./partySim";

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
  s.sim.run(9000); // Last load has finished and the room cooldown has elapsed.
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
  sim.run(LIVE_MS + 12_000); // missed bye, then the newly elected host announces its rules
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

function watchability(p: ReturnType<typeof party>) {
  const measure = measureParty(p.sim, p.ms, (peer) => p.hub.connected(peer));
  return (name: string, budget: Partial<WatchMetrics> = {}) => {
    const m = measure();
    printMetrics(name, [m]);
    expect(m.samples).toBeGreaterThan(0);
    expect(m.echoes).toBe(0);
    expect(m.deadlocks).toBe(0);
    expect(m.seeksPerMin).toBeLessThanOrEqual(budget.seeksPerMin ?? 8);
    expect(m.flipsPerMin).toBeLessThanOrEqual(12);
    expect(m.freezePct).toBeLessThanOrEqual(budget.freezePct ?? 20);
    expect(m.driftP95).toBeLessThanOrEqual(budget.driftP95 ?? 1);
    expect(m.connectedP95).toBeLessThanOrEqual(budget.connectedP95 ?? 1.5);
    expect(m.roomP95).toBeLessThanOrEqual(budget.roomP95 ?? 2);
    return m;
  };
}

test("error without a library retry reconnects, and duplicate heartbeats and Hello replies cannot move an adopted revision", () => {
  const p = party(6), [host, guest] = p.ms;
  const check = watchability(p);
  const old = guest.room.getParty()!.playback!;
  for (const from of [id(0), id(2)]) {
    p.hub.inject(from, { t: "state", from, tl: { ...old, position: 0, lag: 4 } });
    p.hub.inject(from, { t: "hello", from });
  }
  p.sim.run(2000);
  expect(guest.room.getParty()!.playback).toBe(old);
  p.hub.drop(id(1), Infinity, 7000);
  expect(guest.room.getParty()!.status).toBe("error");
  p.sim.run(2000);
  expect(guest.room.getParty()!.status).toBe("live");
  expect(p.hub.connected(id(1))).toBe(true);
  host.room.partyAct({ position: 200 });
  p.sim.run(60_000);
  expect(timeline(guest)).toEqual(timeline(host));
  check("reconnect and replay");
});

test("after more than 50 partitioned edits the guest adopts the host revision and can immediately edit again", () => {
  const p = party(6), [host, guest] = p.ms;
  const check = watchability(p);
  const v = timeline(host)!.v;
  p.hub.blackout(id(1), 4500);
  for (let i = 0; i < 75; i++) {
    guest.room.partyAct({ position: 100 + i });
    p.sim.run(30);
  }
  expect(timeline(guest)!.v).toBe(v + 75);
  p.sim.run(15_000);
  expect(timeline(guest)).toEqual(timeline(host));
  expect(timeline(guest)).toMatchObject({ v: v + 50, by: id(0) });
  expect(guest.room.partyPosition(MEDIA.videoId)!).toBeLessThan(150);
  guest.room.partyAct({ position: 300 });
  p.sim.run(55_000);
  for (const m of p.ms) expect(timeline(m)).toMatchObject({ v: v + 76, by: id(1) });
  check("partition and rebase");
});

test("staggered stalls across eight peers share one budget, recoveries win reordering, and far lag cannot rewind healthy players", () => {
  const p = party(8), [host, guest] = p.ms;
  host.room.setRules({ stall: true });
  const check = watchability(p);
  const start = host.room.partyPosition(MEDIA.videoId)!;
  guest.room.reportPosition(MEDIA.videoId, start - 9, true, true);
  p.sim.run(1000);
  expect(held(host)).toBe(true);
  expect(host.room.partyPosition(MEDIA.videoId)!).toBeGreaterThanOrEqual(start);
  guest.room.reportPosition(MEDIA.videoId, start, false, false);
  p.sim.run(500);
  p.hub.inject(id(1), { t: "at", from: id(1), videoId: MEDIA.videoId, seq: 1, stalled: true, paused: true, position: start, lag: 0 });
  p.sim.run(1500);
  expect(held(host)).toBe(false);
  for (let i = 0; i < 10; i++) {
    const m = p.ms[1 + i % 7];
    stall(p.sim, m, 5500);
    p.sim.run(10_000);
  }
  expect(held(host)).toBe(false);
  expect(host.room.partyPosition(MEDIA.videoId)! - start).toBeGreaterThan(80);
  expect(p.hub.closedByServer).toBe(0);
  check("rotating stalls", { driftP95: 1.5 });
});

test("a stale stall expires even if the peer's last presence says buffering and the recovery report is lost", () => {
  const p = party(6), [host, guest] = p.ms;
  const check = watchability(p);
  host.room.setRules({ stall: true });
  guest.room.setPartyBuffering(true);
  guest.room.reportPosition(MEDIA.videoId, guest.media!.currentTime, true, true);
  p.sim.run(2000);
  expect(held(host)).toBe(true);
  p.sim.run(14_000);
  expect(held(host)).toBe(false);
  p.sim.run(70_000);
  expect(held(host)).toBe(false);
  check("stale stall");
});

test("a backward wall jump cannot extend loading and sleeping for a minute does not ghost the entire roster on wake", () => {
  const p = party(6), [host, guest, sleeper] = p.ms;
  const check = watchability(p);
  guest.room.setPartyWaiting(true);
  p.sim.run(3000);
  expect(held(host)).toBe(true);
  host.wallOffset -= 60_000;
  guest.wallOffset += 60_000;
  p.sim.run(32_000);
  expect(held(host)).toBe(false);
  guest.room.setPartyWaiting(false);
  p.sim.run(3000);
  sleeper.sleepUntil = p.sim.now() + 60_000;
  sleeper.media!.stall(60_000);
  p.hub.blackout(id(2), 60_000);
  p.sim.run(60_000);
  // A local resume handler may run before the first post-wake duty timer.
  sleeper.room.setPartyAway(true);
  sleeper.room.setPartyAway(false);
  p.sim.run(100);
  expect(sleeper.room.getParty()!.members.filter((m) => !m.lost)).toHaveLength(6);
  expect(sleeper.room.getParty()!.hostId).toBe(id(0));
  p.sim.run(85_000);
  for (const m of p.ms) {
    expect(m.room.getParty()!.members).toHaveLength(6);
    expect(m.room.getParty()!.status).toBe("live");
  }
  check("wall jump and sleep");
});

test("episode switch during buffering rejects old reports and admits a late joiner on the current video", () => {
  const p = party(6), [host, guest] = p.ms;
  const check = watchability(p);
  host.room.setRules({ stall: true });
  stall(p.sim, guest, 15_000);
  p.sim.run(3000);
  expect(held(host)).toBe(true);
  const next = { ...MEDIA, videoId: "next-episode", label: "Next episode" };
  host.room.partyAct({ media: next, position: 0, paused: false });
  p.sim.run(1000);
  for (const m of p.ms) {
    expect(m.room.getParty()!.playback?.media.videoId).toBe(next.videoId);
    m.stop!();
    p.watch(m, m.room.partyPosition(next.videoId)!, {}, 500);
  }
  guest.room.reportPosition(MEDIA.videoId, 20, true, true);
  p.sim.run(5000);
  expect(held(host)).toBe(false);
  const late = p.member(500);
  p.ms.push(late);
  void late.room.joinParty(host.room.getParty()!.code, { name: "Late", avatar: "" }).catch(() => {});
  p.sim.run(4000);
  expect(late.room.getParty()?.knocking).toBe(false);
  expect(late.room.getParty()?.playback?.media.videoId).toBe(next.videoId);
  p.watch(late, late.room.partyPosition(next.videoId)!);
  p.sim.run(65_000);
  expect(held(host)).toBe(false);
  for (const m of p.ms) expect(Math.abs(m.media!.currentTime - host.media!.currentTime)).toBeLessThan(1);
  check("episode and late join");
});

test("a cold catch-up with a 4s GOP never publishes a seek, playback recovers on a cache hit and a new host seek bypasses backoff", () => {
  const p = party(6), [host, guest] = p.ms;
  host.room.setRules({ stall: false });
  guest.stop!();
  const player = p.watch(guest, host.media!.currentTime, { seekMs: 10_000, cachedSeekMs: 300, gop: 4, download: 0.8 });
  p.sim.run(2000);
  const check = watchability(p);
  host.room.partyAct({ position: 403.2 });
  p.sim.run(11_000);
  expect(player.stats.cold).toBe(1);
  const v = timeline(host)!.v;
  expect(timeline(guest)).toEqual(timeline(host));
  expect(timeline(host)!.by).toBe(id(0));
  host.room.partyAct({ position: 421 });
  p.sim.run(1200);
  expect(player.stats.cached).toBeGreaterThan(0);
  expect(timeline(host)!.v).toBe(v + 1);
  expect(Math.abs(player.currentTime - host.media!.currentTime)).toBeLessThan(4.5);
  p.sim.run(90_000);
  expect(timeline(host)!.v).toBe(v + 1);
  check("cold GOP and cache");
});

test("clearing repeated buffering has priority even at the presence cap", () => {
  const p = party(6), [host, guest] = p.ms;
  host.room.setRules({ stall: false });
  const check = watchability(p);
  for (let i = 0; i < 8; i++) {
    guest.room.setPartyBuffering(true);
    guest.room.reportPosition(MEDIA.videoId, guest.media!.currentTime, true, true);
    p.sim.run(1400);
    expect(statusOf(host.room.getParty()!, id(1))).toBe("Buffering");
    guest.room.setPartyBuffering(false);
    guest.room.reportPosition(MEDIA.videoId, guest.media!.currentTime, false, false);
    p.sim.run(600);
    expect(statusOf(host.room.getParty()!, id(1))).toBe("Watching");
  }
  p.sim.run(45_000);
  expect(p.hub.closedByServer).toBe(0);
  expect(statusOf(host.room.getParty()!, id(1))).toBe("Watching");
  check("buffer recovery");
});

test("a lost host refusal cannot split peers when the same guest edits again", () => {
  const { sim, hub, a, b, member, code } = openRoom();
  a.room.setRules({ wait: false });
  const c = member();
  for (const guest of [b, c]) void guest.room.joinParty(code, { name: "Guest", avatar: "" }).catch(() => {});
  sim.run(4000);
  // Only the host knows about the temporary lock on controls.
  hub.lost.add(`${id(0)}>${id(1)}:rules`);
  hub.lost.add(`${id(0)}>${id(2)}:rules`);
  hub.lost.add(`${id(0)}>${id(2)}:state`);
  a.room.setRules({ control: "host" });
  expect(b.room.partyAct({ paused: true, position: 200 })).toBe(true);
  sim.run(450);
  expect(timeline(c)).toEqual({ v: 2, by: id(1), paused: true });
  expect(timeline(b)).toEqual(timeline(a));
  expect(timeline(a)!.v).toBeGreaterThan(2);
  a.room.setRules({ control: "everyone" });
  expect(b.room.partyAct({ paused: true, position: 300 })).toBe(true);
  sim.run(1500);
  for (const m of [a, b, c]) {
    expect(timeline(m)).toEqual(timeline(b));
    expect(m.room.partyPosition(MEDIA.videoId)).toBe(300);
  }
  expect(timeline(c)!.by).toBe(id(1));
});

test("a minute of OS sleep freezes monotonic time and the same playing revision resyncs within five seconds", () => {
  const { sim, hub, ms: [host, guest] } = party(3);
  const old = timeline(guest), before = guest.now();
  guest.sleep(60_000);
  hub.blackout(id(1), 60_000);
  sim.run(60_000);
  expect(guest.now()).toBe(before);
  expect(sim.wall() - before).toBe(60_000);
  sim.run(4900);
  expect(timeline(host)).toEqual(old);
  expect(timeline(guest)).toEqual(old);
  expect(Math.abs(guest.room.partyPosition(MEDIA.videoId)! - host.room.partyPosition(MEDIA.videoId)!)).toBeLessThan(0.25);
  expect(Math.abs(guest.media!.currentTime - host.media!.currentTime)).toBeLessThan(0.5);
  expect(guest.media!.stats.echoes).toBe(0);
});

test("a faster same-revision sample removes initial jitter, while a later replay and a clock glitch cannot undo it", () => {
  const { sim, hub, ms: [host, guest] } = party(2);
  hub.path(id(1), 80, 980);
  host.room.partyAct({ position: 500 });
  sim.run(1100);
  const gap = () => host.room.partyPosition(MEDIA.videoId)! - guest.room.partyPosition(MEDIA.videoId)!;
  expect(gap()).toBeGreaterThan(0.8);
  hub.path(id(1), 80, 80);
  hub.inject(id(1), { t: "hello", from: id(1) });
  sim.run(500);
  expect(Math.abs(gap())).toBeLessThan(0.15);
  const p = guest.room.getParty()!.playback!;
  hub.inject(id(0), { t: "state", from: id(0), tl: { ...p, position: 10_000 } });
  sim.run(1500);
  expect(guest.room.getParty()!.playback).toBe(p);
});

test("a new join from the same id can start presence and position sequences at one", () => {
  for (const loseBye of [true, false]) {
    const { sim, hub, ms: [host, guest] } = party(2);
    const code = host.room.getParty()!.code;
    sim.run(PRESENCE_WINDOW_MS);
    guest.room.setPartyAway(true);
    for (let i = 0; i < 10; i++) guest.room.reportPosition(MEDIA.videoId, i, false);
    sim.run(2000);
    if (loseBye) hub.lost.add(`${id(1)}>${id(0)}:bye`);
    leave(guest);
    sim.run(500);
    void guest.room.joinParty(code, { name: "Back", avatar: "" }).catch(() => {});
    sim.run(3000);
    expect(guest.room.getParty()?.knocking).toBe(false);
    expect(host.room.getParty()?.members.find(m => m.id === id(1))).toMatchObject({ name: "Back", waiting: true });
    guest.room.reportPosition(MEDIA.videoId, 120, true);
    sim.run(500);
    expect(host.room.getParty()?.positions[id(1)]).toMatchObject({ seq: 1, position: 120 });
  }
});

test("host takeover after local hold expiry mints a fresh revision so staggered peers converge", () => {
  const { sim, hub, watch, a, b, member, code } = openRoom();
  const c = member();
  void b.room.joinParty(code, { name: "Bea", avatar: "" }).catch(() => {});
  sim.run(1500);
  watch(b, b.room.partyPosition(MEDIA.videoId)!, {}, 10_000);
  sim.run(2000);
  expect(held(a)).toBe(true);
  // Third member joins four seconds into the hold, then host vanishes without releasing.
  sim.run(2500);
  void c.room.joinParty(code, { name: "Cam", avatar: "" }).catch(() => {});
  sim.run(1500);
  watch(c, c.room.partyPosition(MEDIA.videoId)!, {}, 2000);
  sim.run(500);
  // Host vanishes without delivering a bye (e.g. crashed/offline).
  hub.lost.add(`${id(0)}>*`);
  leave(a);
  sim.run(LIVE_MS + GONE_MS + 10_000);
  expect(b.room.getParty()!.hostId).toBe(id(1));
  expect(timeline(c)).toEqual(timeline(b));
  expect(timeline(b)!.by).toBe(id(1));
  expect(Math.abs(b.media!.currentTime - c.media!.currentTime)).toBeLessThan(0.5);
});

test("6-peer nightmare matrix: 0.50x downloads, 6s/8s GOPs, 1500/40ms asymmetry, 900ms jitter, 30-step scrub with host drop, 3 sequential reloads under wait:true, and -120s NTP step", () => {
  const random = rng(42);
  const { sim, hub, member, watch } = setup((clock) => new ChaosHub(clock, random));
  const peers = Array.from({ length: 6 }, (_, i) => member(30 + i * 15));
  const [host, slow6, slow8, asymDown, asymUp, healthy] = peers;
  hub.path(id(1), 1500, 40);
  hub.path(id(2), 40, 1500);
  hub.path(id(3), 40, 1500);
  hub.path(id(4), 1500, 40);

  const main = watch(host, 100, { download: 2, seekMs: 300 });
  sim.run(2000);
  const code = host.room.startParty(MEDIA, main.currentTime, false, { name: "Host", avatar: "" });
  host.room.setRules({ wait: true, stall: true });
  sim.run(500);
  for (const m of peers.slice(1)) void m.room.joinParty(code, { name: "Guest", avatar: "" }).catch(() => {});
  sim.run(12_000);
  for (const [i, m] of peers.entries()) {
    if (!i) continue;
    const pos = m.room.partyPosition(MEDIA.videoId);
    expect(pos).toBeDefined();
    watch(m, pos!, {
      download: i === 1 || i === 2 ? 0.50 : 2,
      seekMs: i === 1 || i === 2 ? 8000 : 300,
      cachedSeekMs: 300,
      gop: i === 1 ? 6 : i === 2 ? 8 : undefined,
      skew: 1 + (i - 2.5) * 0.002,
      engineLag: 80 + i * 25,
    }, 300);
  }
  sim.run(3000);
  const measure = measureParty(sim, peers, (peer) => hub.connected(peer));
  hub.faults = { jitter: 900, drop: 0.04, duplicate: 0.25, split: 0.25, miss: 0.02 };
  sim.run(20_000);

  // Rapid 30-step forward/back scrub burst with host dropping mid-scrub.
  for (let i = 0; i < 30; i++) {
    main.currentTime = i === 29 ? 500 : i % 2 ? 180 + i * 5 : 680 - i * 5;
    if (i === 14) hub.drop(id(0), 2500, 6000);
    sim.run(60);
  }
  sim.run(25_000);

  // 3 sequential reloads under wait: true + -120s NTP wall step mid-hold.
  for (const [k, peer] of [asymDown, asymUp, healthy].entries()) {
    peer.stop!();
    const pos = peer.room.partyPosition(MEDIA.videoId) ?? 500;
    peer.room.setPartyAway(false, true);
    watch(peer, pos, { download: 2, seekMs: 300, engineLag: 100 }, 8000);
    if (k === 1) {
      sim.run(2000);
      for (const m of peers) m.wallOffset -= 120_000;
      sim.run(10_000);
    } else {
      sim.run(12_000);
    }
  }
  sim.run(25_000);

  hub.faults = CALM;
  host.room.setRules({ stall: false });
  sim.run(20_000);

  const metrics = measure();
  printMetrics("nightmare matrix", [metrics]);
  expect(metrics.echoes).toBe(0);
  expect(metrics.deadlocks).toBe(0);
  expect(slow6.media!.stats.stalls).toBeGreaterThan(0);
  expect(slow8.media!.stats.stalls).toBeGreaterThan(0);
  expect(hub.closedByServer).toBe(0);
  expect(metrics.seeksPerMin).toBeLessThan(8);
  expect(metrics.healthySeeksPerMin).toBeLessThan(3);
  expect(metrics.flipsPerMin).toBeLessThan(10);
  expect(metrics.freezePct).toBeLessThan(28);
  expect(metrics.longestFreeze).toBeLessThan(15);
  expect(metrics.driftP95).toBeLessThan(2);
  const final = timeline(host)!;
  for (const m of peers) {
    const p = m.room.getParty()!;
    expect(p.status).toBe("live");
    expect(p.knocking).toBe(false);
    expect(p.members).toHaveLength(6);
    expect(timeline(m)).toEqual(final);
    expect(p.playback!.paused).toBe(false);
    expect(p.playback!.held).toBe(false);
  }
  for (const m of [asymDown, asymUp, healthy]) {
    expect(Math.abs(m.media!.currentTime - host.media!.currentTime)).toBeLessThan(1.5);
  }
});
