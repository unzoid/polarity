// Tests for 20261207000000_bughunt_fixes.sql (WEB-1 & WEB-6) in PGlite.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, countOf, execAs, FRIEND_PROFILES, friendsOps, migratedDb, one, refusal, SERVICE, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, C, PA, PB } = TEST_IDS;
let db: Db;
let ops: ReturnType<typeof friendsOps>;
const ref = (sql: string) => refusal(db, sql);
const h = (n: number | string) => String(n).padStart(64, "0");

beforeAll(async () => {
  ({ db } = await migratedDb({ users: [A, B, C], profiles: FRIEND_PROFILES, grantAll: true }));
  ops = friendsOps(db);
  const codeA = await ops.code(A, PA);
  await ops.code(B, PB);
  await ops.request(B, PB, codeA);
  await execAs(db, A, `select friend_respond('${PA}', '${PB}', true)`, null);
}, 30_000);

describe("WEB-1: tv_sign_in_check_tries permissions & advisory locks", () => {
  test("tv_sign_in_check_tries is service_role only and tv_sign_in_look/answer acquire per-user advisory locks on hits", async () => {
    await as(db, A);
    expect(await ref(`select tv_sign_in_check_tries('${A}')`)).toMatch(/permission denied/);
    await as(db, null);
    await db.exec(`set role anon`);
    expect(await ref(`select tv_sign_in_check_tries('${A}')`)).toMatch(/permission denied/);

    await as(db, SERVICE);
    await db.exec(`select tv_sign_in_start('${h(801)}', '${h(802)}', 'Living room TV', '${h("ff801")}')`);

    await db.exec(`begin; select tv_sign_in_look('${A}', '${h(801)}');`);
    expect(await countOf(db, `pg_locks where locktype = 'advisory' and pid = pg_backend_pid()`)).toBeGreaterThan(0);
    await db.exec(`rollback;`);

    await db.exec(`begin; select tv_sign_in_answer('${A}', '${h(801)}', true);`);
    expect(await countOf(db, `pg_locks where locktype = 'advisory' and pid = pg_backend_pid()`)).toBeGreaterThan(0);
    await db.exec(`rollback;`);
  });
});

describe("WEB-6: friend_privacy no-op skip, gated offline fanout, and FOR SHARE presence lock", () => {
  test("no-op friend_privacy updates and offline clears do not amplify realtime presence fanout", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    await execAs(db, A, `select friend_set_presence('${PA}', '{"seq":1}'::jsonb)`);

    // First transition show_online true -> false deletes presence row and fans out once.
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', false, false, false)`);
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(1);

    // Repeated identical friend_privacy calls are no-ops and emit zero fanout.
    await execAs(db, null, `delete from realtime.sent`);
    for (let i = 0; i < 5; i++) {
      await execAs(db, A, `select friend_privacy('${PA}', false, false, false)`);
    }
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(0);

    // Changing show_watching/joinable while show_online remains false emits zero fanout even if a stale presence row exists.
    await execAs(db, null, `insert into friend_presence(profile_id, presence) values ('${PA}', '{"id":"${PA}"}'::jsonb)`);
    await execAs(db, A, `select friend_privacy('${PA}', false, true, false)`);
    await as(db, null);
    expect(await countOf(db, `friend_presence where profile_id = '${PA}'`)).toBe(0);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(0);

    // Turning show_online off when there is no friend_presence row (found = false) emits zero fanout.
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', false, true, true)`);
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(0);

    // Turning Friends off when show_online is already false emits zero fanout, and friend_privacy raises friends_off.
    await execAs(db, A, `select friend_off('${PA}')`);
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(0);
    await as(db, A);
    expect(await ref(`select friend_privacy('${PA}', false, false, false)`)).toBe("friends_off");

    // Re-enable Friends so subsequent tests have clean settings; friend_off with active online presence fans out once.
    await one<string>(db, `friend_on('${PA}')`);
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    await execAs(db, A, `select friend_set_presence('${PA}', '{"seq":2}'::jsonb)`);
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_off('${PA}')`);
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(1);
    await execAs(db, A, `select friend_on('${PA}')`);
  });

  test("friend_set_presence locks friend_settings with FOR SHARE during execution", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    await as(db, A);
    await db.exec(`begin; select friend_set_presence('${PA}', '{"seq":3}'::jsonb);`);
    await as(db, null);
    const locks = (
      await db.query<{ mode: string }>(
        `select mode from pg_locks where relation = 'public.friend_settings'::regclass and pid = pg_backend_pid()`,
      )
    ).rows.map((r) => r.mode);
    await db.exec(`rollback;`);
    expect(locks).toContain("RowShareLock");
  });
});
