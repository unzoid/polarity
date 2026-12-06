// Multiplexed Friends presence migration (20261204000000_friends_multiplexed_presence.sql) in PGlite.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, countOf, execAs, FRIEND_PROFILES, friendsOps, migratedDb, refusal, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, C, PA, PB, PC } = TEST_IDS;
let db: Db;
let ops: ReturnType<typeof friendsOps>;
const ref = (sql: string) => refusal(db, sql);

beforeAll(async () => {
  ({ db } = await migratedDb({ users: [A, B, C], profiles: FRIEND_PROFILES, grantAll: true }));
  ops = friendsOps(db);
  // PA <-> PB are accepted friends; PC is a stranger.
  const codeA = await ops.code(A, PA);
  await ops.code(B, PB);
  await ops.code(C, PC);
  await ops.request(B, PB, codeA);
  await execAs(db, A, `select friend_respond('${PA}', '${PB}', true)`, null);
}, 30_000);

describe("multiplexed friends presence (52 channels -> 1 channel)", () => {
  test("publishes presence once, enforces privacy server-side, and fans out ONLY to accepted friends' invites:<id>", async () => {
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    const state = JSON.stringify({
      id: PA,
      seq: 1,
      party: "ABC123",
      watching: { type: "movie", metaId: "tt0133093", title: "The Matrix" },
    });
    expect(await ref(`select friend_set_presence('${PA}', '${state}'::jsonb)`)).toBe("");

    // Only PB (accepted friend) receives the broadcast on invites:<PB>; PC (stranger) gets nothing.
    await as(db, null);
    const sent = (await db.query<{ topic: string; event: string; payload: { from: string; presence: Record<string, unknown> } }>(
      `select topic, event, payload from realtime.sent where event = 'presence'`,
    )).rows;
    expect(sent).toHaveLength(1);
    expect(sent[0].topic).toBe(`invites:${PB}`);
    expect(sent[0].payload.from).toBe(PA);
    expect(sent[0].payload.presence.party).toBe("ABC123");
    expect((sent[0].payload.presence.watching as Record<string, unknown>).title).toBe("The Matrix");

    // PB pulls fresh presence in 1 RPC; PC sees nothing.
    await as(db, B);
    const listB = (await db.query<{ id: string; presence: Record<string, unknown> }>(`select * from friend_list_presence('${PB}')`)).rows;
    expect(listB).toHaveLength(1);
    expect(listB[0].id).toBe(PA);
    expect(listB[0].presence.party).toBe("ABC123");

    await as(db, C);
    expect((await db.query(`select * from friend_list_presence('${PC}')`)).rows).toEqual([]);
  });

  test("server-side privacy strips watching/party when show_watching or joinable is off", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, false, false)`);
    const state = JSON.stringify({
      id: PA,
      seq: 2,
      party: "XYZ789",
      watching: { type: "movie", metaId: "tt0133093", title: "The Matrix" },
    });
    expect(await ref(`select friend_set_presence('${PA}', '${state}'::jsonb)`)).toBe("");

    await as(db, B);
    const listB = (await db.query<{ id: string; presence: Record<string, unknown> }>(`select * from friend_list_presence('${PB}')`)).rows;
    expect(listB).toHaveLength(1);
    expect(listB[0].presence.watching).toBeUndefined();
    expect(listB[0].presence.party).toBeUndefined();
  });

  test("turning show_online off clears presence row and broadcasts null to accepted friends", async () => {
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', false, true, true)`);

    await as(db, B);
    expect((await db.query(`select * from friend_list_presence('${PB}')`)).rows).toEqual([]);

    await as(db, null);
    expect(await countOf(db, `friend_presence where profile_id = '${PA}'`)).toBe(0);
    const sent = (await db.query<{ topic: string; payload: { from: string; presence: unknown } }>(
      `select topic, payload from realtime.sent where event = 'presence'`,
    )).rows;
    expect(sent).toEqual([{ topic: `invites:${PB}`, payload: { from: PA, presence: null } }]);
  });

  test("stale presence older than 5 minutes is excluded from friend_list_presence", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    await execAs(db, A, `select friend_set_presence('${PA}', '{"id":"${PA}","seq":3}'::jsonb)`);
    await execAs(db, null, `update friend_presence set updated_at = now() - interval '6 minutes' where profile_id = '${PA}'`);

    await as(db, B);
    expect((await db.query(`select * from friend_list_presence('${PB}')`)).rows).toEqual([]);
  });

  test("ownership, RLS isolation, and anon revocation are enforced", async () => {
    await as(db, B);
    expect(await ref(`select friend_set_presence('${PA}', '{}'::jsonb)`)).toBe("not_your_profile");
    expect(await ref(`select * from friend_list_presence('${PA}')`)).toBe("not_your_profile");
    // RLS has no select policy: direct table reads return 0 rows even with table grants.
    expect(await countOf(db, "friend_presence")).toBe(0);
    await as(db, null);
    expect(await ref(`set role anon; select friend_set_presence('${PA}', '{}'::jsonb)`)).toContain("permission denied");
    await db.exec(`reset role`);
  });

  test("turning show_watching or joinable off strips stored presence, fans out sanitized payload, and filters reads", async () => {
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);
    const full = JSON.stringify({
      id: PA,
      seq: 10,
      party: "PTY999",
      watching: { type: "movie", metaId: "tt0133093", title: "The Matrix" },
    });
    expect(await ref(`select friend_set_presence('${PA}', '${full}'::jsonb)`)).toBe("");

    // Turning show_watching off strips 'watching' immediately and broadcasts sanitized presence.
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', true, false, true)`);
    await as(db, null);
    const afterWatchOff = (await db.query<{ topic: string; payload: { from: string; presence: Record<string, unknown> } }>(
      `select topic, payload from realtime.sent where event = 'presence'`,
    )).rows;
    expect(afterWatchOff).toHaveLength(1);
    expect(afterWatchOff[0].topic).toBe(`invites:${PB}`);
    expect(afterWatchOff[0].payload.presence.watching).toBeUndefined();
    expect(afterWatchOff[0].payload.presence.party).toBe("PTY999");

    await as(db, B);
    let listB = (await db.query<{ id: string; presence: Record<string, unknown> }>(`select * from friend_list_presence('${PB}')`)).rows;
    expect(listB[0].presence.watching).toBeUndefined();
    expect(listB[0].presence.party).toBe("PTY999");

    // Turning joinable off strips 'party' immediately and broadcasts sanitized presence.
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_privacy('${PA}', true, false, false)`);
    await as(db, null);
    const afterJoinOff = (await db.query<{ topic: string; payload: { from: string; presence: Record<string, unknown> } }>(
      `select topic, payload from realtime.sent where event = 'presence'`,
    )).rows;
    expect(afterJoinOff).toHaveLength(1);
    expect(afterJoinOff[0].payload.presence.watching).toBeUndefined();
    expect(afterJoinOff[0].payload.presence.party).toBeUndefined();

    // Defense-in-depth: even if a row still holds watching/party in friend_presence, friend_list_presence strips them on read.
    await execAs(db, null, `update friend_presence set presence = '${full}'::jsonb, updated_at = now() where profile_id = '${PA}'`);
    await as(db, B);
    listB = (await db.query<{ id: string; presence: Record<string, unknown> }>(`select * from friend_list_presence('${PB}')`)).rows;
    expect(listB).toHaveLength(1);
    expect(listB[0].presence.watching).toBeUndefined();
    expect(listB[0].presence.party).toBeUndefined();
  });

  test("friend_set_presence whitelists keys, enforces 2048-byte row cap, and rate-limits bursts", async () => {
    await execAs(db, null, `delete from friend_tries where user_id = '${A}' and kind = 'presence'`);
    await execAs(db, A, `select friend_privacy('${PA}', true, true, true)`);

    // Unknown keys are stripped before storage and broadcast.
    await execAs(db, null, `delete from realtime.sent`);
    const noisy = JSON.stringify({ id: "spoofed", seq: 11, party: "AAA111", evil: "drop-me", extra: [1, 2, 3] });
    await execAs(db, A, `select friend_set_presence('${PA}', '${noisy}'::jsonb)`);
    await as(db, B);
    const listB = (await db.query<{ id: string; presence: Record<string, unknown> }>(`select * from friend_list_presence('${PB}')`)).rows;
    expect(listB[0].presence).toEqual({ id: PA, seq: 11, party: "AAA111" });

    // Oversized presence is rejected both by RPC and by table check constraint.
    await as(db, A);
    const oversized = JSON.stringify({ id: PA, seq: 12, watching: { type: "movie", metaId: "tt1", title: "x".repeat(2500) } });
    expect(await ref(`select friend_set_presence('${PA}', '${oversized}'::jsonb)`)).toBe("presence_too_large");
    await as(db, null);
    expect(await ref(`update friend_presence set presence = '${oversized}'::jsonb where profile_id = '${PA}'`)).toContain("friend_presence_size");

    // Rate limit: 30 presence updates per minute per account (1 already used above -> 29 more succeed, 31st fails).
    await as(db, A);
    for (let i = 0; i < 29; i++) {
      expect(await ref(`select friend_set_presence('${PA}', '{"seq":${20 + i}}'::jsonb)`)).toBe("");
    }
    expect(await ref(`select friend_set_presence('${PA}', '{"seq":999}'::jsonb)`)).toBe("friend_presence_limit");

    // Clearing presence still succeeds once and repeated nulls do not amplify fanout.
    await execAs(db, null, `delete from realtime.sent`);
    await execAs(db, A, `select friend_set_presence('${PA}', null)`);
    await execAs(db, A, `select friend_set_presence('${PA}', null)`);
    await as(db, null);
    expect(await countOf(db, `realtime.sent where event = 'presence'`)).toBe(1);

    // After the 1-minute window passes, updates work again.
    await execAs(db, null, `update friend_tries set at = at - interval '2 minutes' where user_id = '${A}' and kind = 'presence'`, A);
    expect(await ref(`select friend_set_presence('${PA}', '{"seq":1000}'::jsonb)`)).toBe("");
  });
});
