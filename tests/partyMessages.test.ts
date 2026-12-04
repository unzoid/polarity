import { expect, test } from "bun:test";
import { LAG_MAX, OUT_MAX, parseMember, parseMessage, parsePresence, roundTrip, takesOver, V_JUMP_MAX, type Timeline } from "../src/lib/party/messages";

const media = { type: "series", metaId: "tt0000105", videoId: "tt0000105:1:5", label: "S1:E5 · The Lantern and the Key", hint: { release: "Show.S01E05.1080p" } };
const tl = (over: Record<string, unknown> = {}) => ({ v: 3, by: "a", media, paused: false, held: false, position: 61.5, lag: 0.04, ...over });
const state = (over: Record<string, unknown> = {}) => ({ t: "state", from: "a", tl: tl(over) });

test("parseMessage validates state, hello, ping, presence, bye, relay, no-refusal, and clamping", () => {
  expect(parseMessage(state())).toEqual({ t: "state", from: "a", tl: tl() as Timeline });
  expect(parseMessage({ t: "hello", from: "b" })).toEqual({ t: "hello", from: "b" });
  expect(parseMessage({ t: "ping", from: "b", sent: 12.5 })).toEqual({ t: "ping", from: "b", sent: 12.5 });
  expect(parseMessage({ t: "bye", from: "b" })).toEqual({ t: "bye", from: "b" });
  expect(parseMessage({ t: "bye" })).toBeNull();

  for (const v of [1e308, 2 ** 53, 2.5, 0, "4"]) expect(parseMessage(state({ v }))).toBeNull();
  expect(parseMessage({ ...state(), from: "b" })).toMatchObject({ t: "state", from: "b", tl: { by: "a" } });
  expect(parseMessage({ ...state(), from: undefined })).toBeNull();

  expect(parseMessage({ ...state(), no: { v: 4, by: "b" } })).toEqual({ t: "state", from: "a", tl: tl() as Timeline, no: { v: 4, by: "b" } });
  for (const no of [{ v: 0, by: "b" }, { v: 4 }, "v4"]) expect(parseMessage({ ...state(), no })).toEqual({ t: "state", from: "a", tl: tl() as Timeline });

  expect(parseMessage({ t: "ping", from: "a", sent: 1, seq: 4 })).toEqual({ t: "ping", from: "a", sent: 1, seq: 4 });
  expect(parseMessage({ t: "ping", from: "a", sent: 1, seq: -1 })).toEqual({ t: "ping", from: "a", sent: 1 });
  expect(parseMessage({ t: "ping", from: "a", sent: 1, seq: 1.5 })).toEqual({ t: "ping", from: "a", sent: 1 });
  expect(parseMessage({ t: "presence", from: "a", to: "b" })).toEqual({ t: "presence", from: "a", to: "b" });
  expect(parseMessage({ t: "presence", from: "a" })).toBeNull();

  for (const bad of [
    null, 1, "x", [], { t: "nope", from: "a" }, { t: "ping", from: "a" }, { t: "ping", from: "a", sent: NaN },
    state({ paused: "yes" }), state({ position: Infinity }), state({ media: { ...media, type: "channel" } }),
    state({ media: { ...media, videoId: "a b" } }), state({ media: { ...media, metaId: "x".repeat(201) } }), state({ by: "a<script>" }),
  ]) expect(parseMessage(bad)).toBeNull();

  const m = parseMessage(state({ position: -5, lag: 1e9, media: { ...media, label: `${"L".repeat(500)}\n`, hint: { release: 7 } } }));
  if (m?.t !== "state") throw new Error("expected a state");
  expect([m.tl.position, m.tl.lag, m.tl.media.label.length, m.tl.media.hint]).toEqual([0, LAG_MAX, 120, undefined]);
  const n = parseMessage(state({ lag: "slow", position: 1e12 }));
  if (n?.t !== "state") throw new Error("expected a state");
  expect([n.tl.lag, n.tl.position]).toEqual([0, 7 * 24 * 3600]);
});

test("parseMember and parsePresence sanitize fields and pick newest seq", () => {
  const sam = { id: "s1", name: " Sam\u0007 ", avatar: "nope", joinedAt: 5, waiting: true, away: "yes", extra: "x" };
  expect(parseMember(sam, "s1")).toEqual({ id: "s1", name: "Sam", avatar: parseMember({ ...sam, avatar: "" })!.avatar, joinedAt: 5, waiting: true });
  expect(parseMember(sam, "other")).toBeUndefined();
  expect(parseMember({ ...sam, joinedAt: "0" })).toBeUndefined();
  expect(parseMember({ ...sam, name: "x".repeat(99) })!.name).toHaveLength(40);
  expect(parseMember({ ...sam, name: 3 })!.name).toBe("Guest");
  expect(parsePresence({ s1: [{ ...sam, name: "old" }, sam], fake: [{ ...sam, id: "s1" }], empty: [] }).map((m) => [m.id, m.name])).toEqual([["s1", "Sam"]]);

  const entry = (seq: number, over: Record<string, unknown> = {}) => ({ id: "a", name: "Ash", avatar: "", joinedAt: 1, waiting: seq < 3, seq, ...over });
  for (const metas of [[entry(3), entry(1)], [entry(1), entry(3)]]) {
    expect(parsePresence({ a: metas })).toEqual([expect.objectContaining({ id: "a", seq: 3, waiting: false })]);
  }
  expect(parsePresence({ a: [entry(0, { seq: undefined, name: "Old" }), entry(0, { seq: undefined, name: "New" })] })[0].name).toBe("New");
  expect(parsePresence({ a: [entry(2), { id: "a" }] })).toEqual([expect.objectContaining({ seq: 2 })]);
  expect(parseMember({ ...entry(2), buffering: true, seq: -1 })).toEqual(expect.not.objectContaining({ seq: expect.anything() }));
  expect(parseMember({ ...entry(2), buffering: true })?.buffering).toBe(true);
});

test("takesOver, roundTrip, and host rules/admit/refuse/at messages (#156, #238)", () => {
  const members = [{ id: "h" }, { id: "a" }];
  const cur = { v: 10, by: "h" };
  const next = (v: number, by = "a") => ({ ...(tl({ v, by }) as Timeline) });
  expect([
    takesOver(cur, next(11), members, "h"), takesOver(cur, next(10, "a"), members, "h"), takesOver(cur, next(9), members, "h"),
    takesOver(cur, next(10 + V_JUMP_MAX), members, "h"), takesOver(cur, next(11 + V_JUMP_MAX), members, "h"),
    takesOver({ v: 10, by: "a" }, next(5000, "h"), members, "h"), takesOver(cur, next(11, "stranger"), members, "h"),
    takesOver(null, next(5000, "stranger"), null, null),
  ]).toEqual([true, false, false, true, false, true, false, true]);

  const hm = [{ id: "a" }, { id: "b" }];
  const n4 = tl({ v: 4, by: "b" }) as Timeline;
  expect([takesOver({ v: 3, by: "a" }, n4, hm, "a"), takesOver({ v: 3, by: "a" }, n4, hm, "a", true), takesOver({ v: 3, by: "a" }, n4, hm, "b", true)]).toEqual([true, false, true]);
  expect([roundTrip(100, 180), roundTrip(500, 100), roundTrip(-1e9, 100)]).toEqual([80, undefined, undefined]);

  const rules = { v: 2, host: null, locked: true, control: "host", wait: false, approve: true, out: ["b", "b", "c<"] };
  expect(parseMessage({ t: "rules", from: "a", rules })).toEqual({ t: "rules", from: "a", rules: { ...rules, control: "host", stall: false, out: ["b"] } as never });
  expect(parseMessage({ t: "rules", from: "a", rules: { ...rules, stall: true } })).toMatchObject({ rules: { stall: true } });
  for (const bad of [{ stall: "yes" }, { control: "anyone" }, { v: 0 }, { locked: "yes" }, { host: "x y" }]) {
    expect(parseMessage({ t: "rules", from: "a", rules: { ...rules, ...bad } })).toBeNull();
  }
  const many = parseMessage({ t: "rules", from: "a", rules: { ...rules, out: Array.from({ length: 80 }, (_, i) => `m${i}`) } });
  if (many?.t !== "rules") throw new Error("expected rules");
  expect([many.rules.out.length, many.rules.out.at(-1)]).toEqual([OUT_MAX, "m79"]);

  expect(parseMessage({ t: "admit", from: "a", to: "b" })).toEqual({ t: "admit", from: "a", to: "b" });
  expect(parseMessage({ t: "kick", from: "a" })).toBeNull();
  expect(parseMessage({ t: "refuse", from: "a", to: "b", why: "locked" })).toEqual({ t: "refuse", from: "a", to: "b", why: "locked" });
  expect(parseMessage({ t: "refuse", from: "a", to: "b", why: "because" })).toBeNull();
  expect(parseMessage({ t: "end", from: "a" })).toEqual({ t: "end", from: "a" });
  expect(parseMessage({ t: "at", from: "b", videoId: "tt0000105:1:5", position: -3, paused: false, lag: 99 })).toEqual({ t: "at", from: "b", videoId: "tt0000105:1:5", position: 0, paused: false, lag: LAG_MAX });
  expect(parseMessage({ t: "at", from: "b", videoId: "tt0000105:1:5", position: 3 })).toBeNull();
  const at = { t: "at", from: "b", videoId: "tt0000105:1:5", position: 3, paused: true, lag: 0 };
  expect(parseMessage({ ...at, stalled: true })).toMatchObject({ stalled: true });
  expect(parseMessage({ ...at, stalled: false })).toMatchObject({ stalled: false });
  expect(parseMessage({ ...at, stalled: "yes" })).not.toHaveProperty("stalled");
  expect(parseMessage(at)).not.toHaveProperty("stalled");
  expect(parseMember({ id: "s1", name: "Sam", avatar: "", joinedAt: 1, waiting: false, knock: true }, "s1")?.knock).toBe(true);
});
