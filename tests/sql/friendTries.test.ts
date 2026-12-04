// 20261109120000_friend_tries_and_cap_locks.sql in PGlite. Shared DB.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, countOf, execAs, FRIEND_PROFILES, friendsOps, migratedDb, refusal, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, C, PA, PB, PC } = TEST_IDS;
let db: Db;
let ops: ReturnType<typeof friendsOps>;
const ref = (sql: string) => refusal(db, sql);
const unknown = (i: number) => `XXXX${String(i).padStart(4, "0").replace(/[01]/g, (d) => (d === "0" ? "A" : "B"))}`;

beforeAll(async () => {
  ({ db } = await migratedDb({ users: [A, B, C], profiles: FRIEND_PROFILES }));
  ops = friendsOps(db);
}, 30_000);

describe("friend codes nobody has", () => {
  test("answered 'unknown', and 20 an hour an account; then even a real code waits", async () => {
    const a = await ops.code(A, PA);
    for (let i = 0; i < 20; i++) expect(await ops.request(B, PB, unknown(i))).toBe("unknown");
    expect(await ref(`select friend_request('${PB}', '${unknown(20)}')`)).toBe("friend_tries_limit");
    expect(await ref(`select friend_request('${PB}', '${a}')`)).toBe("friend_tries_limit");
    expect(await ops.request(C, PC, unknown(0))).toBe("unknown");
    await execAs(db, null, `update friend_tries set at = at - interval '61 minutes' where user_id = '${B}'`);
    expect(await ops.request(B, PB, a)).toBe("sent");
    await as(db, null);
    expect(await countOf(db, `friend_tries where user_id = '${B}'`)).toBe(0);
  });

  test("codes that work aren't counted", async () => {
    const b = await ops.code(B, PB);
    for (let i = 0; i < 25; i++) expect(await ops.request(C, PC, b)).toBe(i === 0 ? "sent" : "already");
    await as(db, null);
    expect(await countOf(db, `friend_tries where user_id = '${C}'`)).toBe(1);
  });

  test("nobody reads or writes the tries directly", async () => {
    await as(db, B);
    for (const sql of [`select * from friend_tries`, `delete from friend_tries`, `select friend_tries_within('code', interval '1 hour')`])
      expect(await ref(sql)).toContain("permission denied");
    await as(db, null);
  });
});

describe("answers and invites", () => {
  test("answering a request nobody sent tells nobody", async () => {
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, C, `select friend_respond('${PC}', '${PA}', true); select friend_respond('${PC}', '${PA}', false)`, null);
    expect(await countOf(db, "realtime.sent")).toBe(0);
    await execAs(db, A, `select friend_respond('${PA}', '${PB}', true)`, null);
    expect((await db.query<{ topic: string }>(`select topic from realtime.sent where event = 'changed'`)).rows).toEqual([{ topic: `invites:${PB}` }]);
  });

  test("30 invites in 10 minutes an account", async () => {
    await as(db, A);
    for (let i = 0; i < 30; i++) expect(await ref(`select friend_invite('${PA}', '${PB}', 'ABC123')`)).toBe("");
    expect(await ref(`select friend_invite('${PA}', '${PB}', 'ABC123')`)).toBe("friend_invite_limit");
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'invite'`)).toBe(30);
    await execAs(db, null, `update friend_tries set at = at - interval '11 minutes' where user_id = '${A}'`, A);
    expect(await ref(`select friend_invite('${PA}', '${PB}', 'ABC123')`)).toBe("");
  });
});

describe("codes", () => {
  test("every character of a new code can be any of the 32", async () => {
    await as(db, null);
    const codes = (await db.query<{ c: string }>(`select friend_new_code() as c from generate_series(1, 3000)`)).rows.map((r) => r.c);
    for (let i = 0; i < 8; i++) expect(new Set(codes.map((c) => c[i])).size).toBe(32);
  });
});

describe("caps under a lock", () => {
  const advisoryLocks = () => countOf(db, `pg_locks where locktype = 'advisory' and pid = pg_backend_pid()`);

  test("adding a profile, library or progress rows, or asking a friend, holds a lock until the end", async () => {
    await as(db, A);
    for (const sql of [
      `insert into profiles(user_id, name) values ('${A}', 'Second')`,
      `insert into library(profile_id, meta_id, kind, added_at, updated_at) values ('${PA}', 'tt0000001', 0, 0, 1)`,
    ]) {
      await db.exec(`begin; ${sql}`);
      expect(await advisoryLocks()).toBeGreaterThan(0);
      await db.exec(`rollback`);
      expect(await advisoryLocks()).toBe(0);
    }
    const c = await ops.code(C, PC);
    await execAs(db, A, `begin; select friend_request('${PA}', '${c}')`);
    expect(await advisoryLocks()).toBeGreaterThanOrEqual(2);
    await execAs(db, A, `rollback`, null);
  });

  test("the caps still count as before", async () => {
    await as(db, A);
    for (let i = 0; i < 4; i++) await db.exec(`insert into profiles(user_id, name) values ('${A}', 'P${i}')`);
    expect(await ref(`insert into profiles(user_id, name) values ('${A}', 'Sixth')`)).toBe("profile_limit");
    await as(db, null);
  });
});

describe("the progress codec", () => {
  test("not callable without signing in; signed-in pushes still decode", async () => {
    await as(db, null);
    for (const f of ["polar_time_cap()", "polar_varint_bytes(1)", "polar_varint('\\x01'::bytea, 0)", "polar_entries('tt1', '\\x01'::bytea, 0)"]) {
      expect(await ref(`set role anon; select ${f}`)).toContain("permission denied");
      await db.exec(`reset role`);
    }
    await execAs(db, A, `insert into progress(profile_id, meta_id, kind, entries, updated_at) values ('${PA}', 'tt0000002', 0, '\\x01003c7800'::bytea, 1000)`);
    expect(await countOf(db, `progress where profile_id = '${PA}'`)).toBe(1);
    await as(db, null);
  });
});
