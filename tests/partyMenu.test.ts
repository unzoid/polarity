import { expect, test } from "bun:test";
import { settle } from "./helpers/stubs";
import { ENDED, GONE_MS, KICKED, LIVE_MS } from "../src/lib/party/room";
import { MEDIA, partyOfTwo, statusOf, type Member } from "./partySim";

function third(s: ReturnType<typeof partyOfTwo>) {
  const c: Member & { result?: string } = s.member();
  c.room.joinParty(s.a.room.getParty()!.code, { name: "Cy", avatar: "" }).then(
    () => (c.result = "joined"),
    (e: Error) => (c.result = e.message),
  );
  return c;
}
const ids = (m: Member) => m.room.getParty()?.members.map((x) => x.id) ?? null;
const notesOf = (m: Member) => m.room.getParty()!.notes.map((n) => n.text);
const settled = (ms = 3000) => { const s = partyOfTwo(); s.sim.run(ms); return s; };

test("Remove: the member is out within two seconds, told why, and gone from everyone's list", async () => {
  const s = partyOfTwo();
  const c = third(s);
  s.sim.run(2000);
  await settle();
  expect(c.result).toBe("joined");
  s.sim.run(3000);
  s.a.room.kick("member-2");
  s.sim.run(2000);
  expect(s.b.room.getParty()).toBeNull();
  expect(s.b.room.getExit()?.text).toBe(KICKED);
  expect(ids(s.a)).toEqual(["member-1", "member-3"]);
  expect(ids(c)).toEqual(["member-1", "member-3"]);
  expect(notesOf(c)).toContain("was removed by the host");
});

test("a removed member that stays connected is neither shown nor heard", () => {
  const s = settled();
  s.hub.dropMessages.add("member-1");
  s.a.room.kick("member-2");
  s.sim.run(200);
  s.hub.dropMessages.clear();
  s.mb.pause();
  s.sim.run(1500);
  expect(ids(s.a)).toEqual(["member-1"]);
  expect(s.a.room.getParty()!.playback!.paused).toBe(false);
  s.sim.run(10_000);
  expect(s.b.room.getParty()).toBeNull();
  expect(s.b.room.getExit()?.text).toBe(KICKED);
});

test("Make host hands the role over, blocks old host rules, and still lets newcomers in", async () => {
  const s = settled();
  s.a.room.makeHost("member-2");
  s.sim.run(2000);
  expect(s.a.room.getParty()!.hostId).toBe("member-2");
  expect(s.b.room.getParty()!.hostId).toBe("member-2");
  expect(notesOf(s.a)).toContain("is now the host");
  s.a.room.setRules({ locked: true });
  s.sim.run(2000);
  expect(s.b.room.getParty()!.rules.locked).toBe(false);
  const c = third(s);
  s.sim.run(3000);
  await settle();
  expect(c.result).toBe("joined");
  expect(c.room.getParty()!.hostId).toBe("member-2");
  s.b.room.setRules({ locked: true });
  s.sim.run(2000);
  expect(s.a.room.getParty()!.rules.locked).toBe(true);
});

test("Lock: a new joiner is turned away and told why; unlocked, the code works again", async () => {
  const s = settled();
  s.a.room.setRules({ locked: true });
  s.sim.run(1000);
  const c = third(s);
  s.sim.run(3000);
  await settle();
  expect(c.result).toBe("This watch party is locked. Ask the host to unlock it.");
  expect(c.room.getParty()).toBeNull();
  expect(ids(s.a)).toEqual(["member-1", "member-2"]);
  expect(notesOf(s.b)).not.toContain("joined");
  s.a.room.setRules({ locked: false });
  s.sim.run(1000);
  const d = third(s);
  s.sim.run(3000);
  await settle();
  expect(d.result).toBe("joined");
});

test("Approve joins: the joiner waits, unseen, until the host lets it in or turns it away", async () => {
  const s = settled();
  s.a.room.setRules({ approve: true });
  s.sim.run(1000);
  const c = third(s);
  s.sim.run(15_000);
  await settle();
  expect(c.result).toBeUndefined();
  expect(c.room.getParty()!.knocking).toBe(true);
  expect(s.a.room.getParty()!.knockers.map((k) => k.name)).toEqual(["Cy"]);
  expect(ids(s.b)).toEqual(["member-1", "member-2"]);
  expect(s.a.room.getParty()!.playback!.held).toBe(false);
  c.room.partyAct({ paused: true });
  s.sim.run(1000);
  expect(s.a.room.getParty()!.playback!.paused).toBe(false);
  s.a.room.admit("member-3");
  s.sim.run(2000);
  await settle();
  expect(c.result).toBe("joined");
  expect(ids(s.b)).toEqual(["member-1", "member-2", "member-3"]);
  expect(s.a.room.getParty()!.knockers).toEqual([]);
  const d = third(s);
  s.sim.run(2000);
  s.a.room.deny("member-4");
  s.sim.run(2000);
  await settle();
  expect(d.result).toBe("The host didn't let you in.");
});

test("only the host controls playback: a member's pause goes nowhere and its player follows the room", () => {
  const s = settled();
  s.a.room.setRules({ control: "host" });
  s.sim.run(1000);
  s.mb.pause();
  s.sim.run(3000);
  expect(s.a.room.getParty()!.playback!.paused).toBe(false);
  expect(s.mb.paused).toBe(false);
  expect(notesOf(s.b)).toContain("Only the host controls playback in this party.");
  s.ma.pause();
  s.sim.run(2000);
  expect(s.mb.paused).toBe(true);
});

test("End party: over for everyone, and each is told", () => {
  const s = settled();
  s.a.room.endParty();
  s.sim.run(1000);
  expect(s.a.room.getParty()).toBeNull();
  expect(s.b.room.getParty()).toBeNull();
  expect(s.b.room.getExit()?.text).toBe(ENDED);
  s.b.room.dismissExit();
  expect(s.b.room.getExit()).toBeNull();
});

test("the host leaving passes the role to the next member, and everyone is told", () => {
  const s = partyOfTwo();
  const c = third(s);
  s.sim.run(5000);
  s.a.room.leaveParty();
  s.sim.run(1000);
  expect(s.b.room.getParty()!.hostId).toBe("member-2");
  expect(c.room.getParty()!.hostId).toBe("member-2");
  expect(notesOf(c)).toContain("is now the host");
  s.b.room.setRules({ locked: true });
  s.sim.run(1000);
  expect(c.room.getParty()!.rules.locked).toBe(true);
});

test("Wait for everyone off: someone loading doesn't hold the room", () => {
  const s = settled();
  s.a.room.setRules({ wait: false });
  s.sim.run(1000);
  s.b.room.setPartyWaiting(true);
  s.sim.run(3000);
  expect(statusOf(s.a.room.getParty()!, "member-2")).toBe("Loading");
  expect(s.a.room.getParty()!.playback!.held).toBe(false);
  s.a.room.setRules({ wait: true });
  s.sim.run(3000);
  expect(s.a.room.getParty()!.playback!.held).toBe(true);
});

test("behind(), disconnect progression, quiet mode, and Sync now", async () => {
  const s = settled(5000);
  const pos = s.a.room.expectedPosition(s.a.room.getParty()!.playback!);
  s.b.room.reportPosition(MEDIA.videoId, pos - 6, false);
  s.sim.run(500);
  expect(s.a.room.behind("member-2")).toBeGreaterThan(5);
  expect(s.a.room.behind("member-2")).toBeLessThan(7);
  s.b.room.reportPosition(MEDIA.videoId, s.b.room.expectedPosition(s.b.room.getParty()!.playback!), false);
  s.sim.run(500);
  expect(s.a.room.behind("member-2")).toBeUndefined();

  const room = () => s.b.room.expectedPosition(s.b.room.getParty()!.playback!);
  s.mb.currentTime = room() - 1.5;
  s.sim.run(600);
  expect(Math.abs(s.mb.currentTime - room())).toBeGreaterThan(1);
  s.b.follower!.jump();
  s.sim.run(1500);
  expect(Math.abs(s.mb.currentTime - room())).toBeLessThan(0.35);

  s.hub.dropTracks.add("member-2");
  s.hub.dropMessages.add("member-2");
  s.hub.lose("member-2");
  s.sim.run(1000);
  expect(statusOf(s.a.room.getParty()!, "member-2")).toBe("Reconnecting");
  s.sim.run(LIVE_MS);
  expect(statusOf(s.a.room.getParty()!, "member-2")).toBe("Disconnected");
  s.sim.run(GONE_MS + 2000);
  expect(statusOf(s.a.room.getParty()!, "member-2")).toBe("gone");

  const q = settled();
  q.a.room.setQuiet(true);
  const c = third(q);
  q.sim.run(3000);
  await settle();
  expect(c.result).toBe("joined");
  c.room.setPartyAway(true);
  q.sim.run(3000);
  q.mb.pause();
  q.sim.run(1000);
  expect(notesOf(q.a)).not.toContain("joined");
  expect(notesOf(q.a)).toContain("paused");
});
