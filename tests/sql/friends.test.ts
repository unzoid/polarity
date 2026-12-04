// Friends migration (20261108000000_friends.sql, #135) in PGlite. Shared DB, tests run in order.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, countOf, execAs, FRIEND_PROFILES, friendsOps, migratedDb, one, refusal, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, C, PA, PB, PC } = TEST_IDS;
let db: Db;
let ops: ReturnType<typeof friendsOps>;
const ref = (sql: string) => refusal(db, sql);

beforeAll(async () => {
  ({ db } = await migratedDb({ users: [A, B, C], profiles: FRIEND_PROFILES, grantAll: true }));
  ops = friendsOps(db);
}, 30_000);

describe("turning Friends on and off", () => {
  test("off until turned on; then a code, made once, eight characters without look-alikes", async () => {
    await as(db, A);
    expect((await db.query(`select * from friend_settings('${PA}')`)).rows).toEqual([]);
    const c = await ops.code(A, PA);
    expect(c).toMatch(/^[2-9A-HJ-NP-Z]{8}$/);
    expect(await ops.code(A, PA)).toBe(c);
    expect((await db.query(`select * from friend_settings('${PA}')`)).rows).toEqual([{ code: c, show_online: true, show_watching: false, joinable: true }]);
  });

  test("what friends see is kept per profile, and only while Friends is on", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, false, true)`);
    expect((await db.query<{ show_watching: boolean }>(`select show_watching from friend_settings('${PA}')`)).rows[0].show_watching).toBe(false);
    await db.exec(`select friend_privacy('${PA}', true, true, true)`);
    await as(db, B);
    for (const [sql, err] of [
      [`select friend_privacy('${PB}', true, true, true)`, "friends_off"],
      [`select friend_code_reset('${PB}')`, "friends_off"],
      [`select friend_privacy('${PA}', false, false, false)`, "not_your_profile"],
    ])
      expect(await ref(sql)).toBe(err);
  });

  test("only the profile's own account reads or changes its code", async () => {
    await as(db, B);
    for (const sql of [`select friend_on('${PA}')`, `select friend_code_reset('${PA}')`, `select * from friend_settings('${PA}')`])
      expect(await ref(sql)).toBe("not_your_profile");
    expect(await ref(`select * from friend_settings`)).toBe("");
    expect(await countOf(db, "friend_settings")).toBe(0);
    await as(db, null);
    expect(await ref(`set role anon; select friend_on('${PA}')`)).toContain("permission denied");
    await db.exec(`reset role`);
  });

  test("a new code replaces the old one; turning Friends off removes it and the settings", async () => {
    const old = await ops.code(A, PA);
    const fresh = await one<string>(db, `friend_code_reset('${PA}')`);
    expect(fresh).not.toBe(old);
    expect(await ops.request(B, PB, old)).toBe("unknown");
    await execAs(db, A, `select friend_off('${PA}')`);
    expect((await db.query(`select * from friend_settings('${PA}')`)).rows).toEqual([]);
    expect(await ops.request(B, PB, fresh)).toBe("unknown");
  });
});

describe("requests", () => {
  test("a request waits for an answer; both sides see it, with the other's name", async () => {
    const c = await ops.code(A, PA);
    expect(await ops.request(B, PB, c)).toBe("sent");
    expect(await ops.request(B, PB, c.toLowerCase())).toBe("already");
    expect(await ops.list(B, PB)).toEqual([{ id: PA, name: "Ada", state: "pending", incoming: false }]);
    expect(await ops.list(A, PA)).toEqual([{ id: PB, name: "Bo", state: "pending", incoming: true }]);
    expect(await ref(`select friend_request('${PB}', '${c}')`)).toBe("not_your_profile");
    expect(await ref(`select friend_request('${PA}', '${c}')`)).toBe("friend_self");
  });

  test("only the one asked accepts; then both are friends", async () => {
    await execAs(db, B, `select friend_respond('${PB}', '${PA}', true)`);
    expect((await ops.list(B, PB))[0].state).toBe("pending");
    await execAs(db, A, `select friend_respond('${PA}', '${PB}', true)`);
    expect(await ops.list(A, PA)).toEqual([{ id: PB, name: "Bo", state: "accepted", incoming: true }]);
    expect((await ops.list(B, PB))[0].state).toBe("accepted");
  });

  test("asking someone who asked first makes friends at once; declining removes the request", async () => {
    const [c, a] = [await ops.code(C, PC), await ops.code(A, PA)];
    expect(await ops.request(A, PA, c)).toBe("sent");
    expect(await ops.request(C, PC, a)).toBe("accepted");
    await db.exec(`select friend_remove('${PC}', '${PA}')`);
    expect(await ops.list(C, PC)).toEqual([]);
    expect(await ops.request(A, PA, c)).toBe("sent");
    await execAs(db, C, `select friend_respond('${PC}', '${PA}', false)`);
    expect(await ops.list(C, PC)).toEqual([]);
  });

  test("blocking hides you from them; their requests go nowhere until you unblock", async () => {
    const a = await ops.code(A, PA);
    await db.exec(`select friend_block('${PA}', '${PB}')`);
    expect(await ops.list(A, PA)).toEqual([{ id: PB, name: "Bo", state: "blocked", incoming: true }]);
    expect(await ops.list(B, PB)).toEqual([]);
    expect(await ops.request(B, PB, a)).toBe("sent");
    expect(await ops.list(B, PB)).toEqual([]);
    await db.exec(`select friend_remove('${PB}', '${PA}'); select friend_unblock('${PB}', '${PA}')`);
    expect((await ops.list(A, PA))[0].state).toBe("blocked");
    await db.exec(`select friend_unblock('${PA}', '${PB}')`);
    expect(await ops.list(A, PA)).toEqual([]);
  });
});

describe("caps", () => {
  test("20 requests waiting, 50 friends, 100 rows a profile", async () => {
    await execAs(
      db,
      null,
      `insert into auth.users(id) select ('10000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid from generate_series(1, 120) i;
       insert into profiles(id, user_id, name) select ('20000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid, ('10000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid, 'P' || i from generate_series(1, 120) i;
       insert into friend_settings(profile_id, code) select ('20000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid, 'ZZZZ' || translate(lpad(i::text, 4, '0'), '01', 'AB') from generate_series(1, 120) i;`,
    );
    const p = (i: number) => `20000000-0000-0000-0000-${String(i).padStart(12, "0")}`;
    const u = (i: number) => `10000000-0000-0000-0000-${String(i).padStart(12, "0")}`;
    const c = (i: number) => `ZZZZ${String(i).padStart(4, "0").replace(/0/g, "A").replace(/1/g, "B")}`;
    for (let i = 1; i <= 20; i++) expect(await ops.request(B, PB, c(i))).toBe("sent");
    expect(await ref(`select friend_request('${PB}', '${c(21)}')`)).toBe("friend_requests_limit");
    for (const [from, to, where] of [[21, 40, ""], [41, 50, `and b <> '${p(50)}'`]] as const) {
      await execAs(db, null, `update friendships set state = 'accepted' where a = '${PB}'`);
      for (let i = from; i <= to; i++) expect(await ops.request(B, PB, c(i))).toBe("sent");
      if (where) await execAs(db, null, `update friendships set state = 'accepted' where a = '${PB}' ${where}`);
    }
    await execAs(db, u(50), `select friend_respond('${p(50)}', '${PB}', true)`, null);
    expect(await countOf(db, `friendships where (a = '${PB}' or b = '${PB}') and state = 'accepted'`)).toBe(50);
    expect(await ops.request(B, PB, c(51))).toBe("sent");
    await as(db, u(51));
    expect(await ref(`select friend_respond('${p(51)}', '${PB}', true)`)).toBe("friend_limit");
  }, 60_000);
});

describe("invites and topics", () => {
  test("a friend invites into a party; the server says who from, on the friend's invite topic", async () => {
    const c = await ops.code(C, PC);
    expect(await ops.request(A, PA, c)).toBe("sent");
    expect(await ref(`select friend_invite('${PA}', '${PC}', 'ABC123')`)).toBe("not_friends");
    await execAs(db, C, `select friend_respond('${PC}', '${PA}', true)`, A);
    expect(await ref(`select friend_invite('${PA}', '${PC}', 'https://media.example.com/film.mkv')`)).toBe("bad_party_code");
    expect(await ref(`select friend_invite('${PA}', '${PC}', 'ABC123')`)).toBe("");
    await as(db, null);
    expect((await db.query(`select * from realtime.sent where event = 'invite'`)).rows).toEqual([
      { payload: { from: PA, party: "ABC123" }, event: "invite", topic: `invites:${PC}`, private: true },
    ]);
  });

  test("requests, answers and removals tell the other side to read its list again; blocks don't", async () => {
    await as(db, null);
    const changed = (await db.query<{ topic: string; payload: unknown }>(`select topic, payload from realtime.sent where event = 'changed'`)).rows;
    expect(changed.length).toBeGreaterThan(5);
    expect(changed.every((c) => /^invites:[0-9a-f-]{36}$/.test(c.topic) && JSON.stringify(c.payload) === "{}")).toBe(true);
    await db.exec(`delete from realtime.sent`);
    await execAs(db, A, `select friend_block('${PA}', '${PC}'); select friend_unblock('${PA}', '${PC}')`, null);
    expect(await countOf(db, "realtime.sent")).toBe(0);
    const c = await ops.code(C, PC);
    expect(await ops.request(A, PA, c)).toBe("sent");
    await execAs(db, C, `select friend_respond('${PC}', '${PA}', true)`, null);
    expect((await db.query<{ topic: string }>(`select topic from realtime.sent`)).rows.map((r) => r.topic)).toEqual([`invites:${PC}`, `invites:${PA}`]);
  });

  test("a profile's friends topic: its account shows presence, it and its friends listen, nobody else", async () => {
    for (const [u, topic, track, want] of [
      [A, `friends:${PA}`, true, true], [A, `friends:${PA}`, false, true], [C, `friends:${PA}`, false, true],
      [C, `friends:${PA}`, true, false], [B, `friends:${PA}`, false, false], [B, `friends:${PB}`, true, true],
    ] as const)
      expect(await ops.allowed(u, topic, track)).toBe(want);
  });

  test("a profile shown to nobody as online: friends can't listen to its topic", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', false, true, true)`);
    expect(await ops.allowed(C, `friends:${PA}`, false)).toBe(false);
    expect(await ops.allowed(A, `friends:${PA}`, true)).toBe(true);
    await db.exec(`select friend_privacy('${PA}', true, true, true)`);
    expect(await ops.allowed(C, `friends:${PA}`, false)).toBe(true);
    await execAs(db, C, `select friend_off('${PC}')`);
    expect(await ops.allowed(A, `friends:${PC}`, false)).toBe(false);
    await ops.code(C, PC);
  });

  test("an invite topic: only its own account listens; nobody sends there but the server", async () => {
    for (const [u, track, want] of [[C, false, true], [C, true, false], [A, false, false]] as const)
      expect(await ops.allowed(u, `invites:${PC}`, track)).toBe(want);
  });

  test("other topics and malformed ones aren't these policies'", async () => {
    for (const [topic, track] of [["party:ABC123", false], [`friends:${PA}x`, false], ["friends:", true], [`friends:${PA.toUpperCase()}`, true]] as const)
      expect(await ops.allowed(A, topic, track)).toBe(false);
  });

  test("blocked, removed or still asking: no longer listening", async () => {
    await execAs(db, A, `select friend_block('${PA}', '${PC}')`);
    expect(await ops.allowed(C, `friends:${PA}`, false)).toBe(false);
    expect(await ops.allowed(A, `friends:${PC}`, false)).toBe(false);
    await execAs(db, A, `select friend_unblock('${PA}', '${PC}')`);
    expect(await ops.allowed(C, `friends:${PA}`, false)).toBe(false);
  });

  test("a deleted profile takes its code and friendships with it", async () => {
    await execAs(db, null, `delete from profiles where id = '${PC}'`);
    expect(await countOf(db, `friendships where a = '${PC}' or b = '${PC}'`)).toBe(0);
    expect(await countOf(db, `friend_settings where profile_id = '${PC}'`)).toBe(0);
  });
});
