// Query indexes and trigger/RPC optimizations (20261201000000_query_indexes.sql) in PGlite.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, fails, migratedDb, SERVICE, TEST_IDS, type Db } from "./supabaseStub";

const U1 = "00000000-0000-4000-8000-000000000001";
const U2 = "00000000-0000-4000-8000-000000000002";
const P1 = "00000001-0000-4000-8000-000000000001";
const P2 = "00000001-0000-4000-8000-000000000002";
const P4 = "00000001-0000-4000-8000-000000000004";
const { T } = TEST_IDS;

let db: Db;
const plan = async (sql: string) => (await db.query<{ "QUERY PLAN": string }>(`EXPLAIN (ANALYZE) ${sql}`)).rows.map((r) => r["QUERY PLAN"]).join("\n");

beforeAll(async () => {
  ({ db } = await migratedDb());
  await db.exec(`
    set session_replication_role = replica;
    insert into auth.users (id, email) select ('00000000-0000-4000-8000-' || lpad(i::text, 12, '0'))::uuid, 'u' || i || '@example.com' from generate_series(1, 200) i;
    insert into public.profiles (id, user_id, name, avatar, position)
      select ('00000001-0000-4000-8000-' || lpad(((u - 1) * 3 + p)::text, 12, '0'))::uuid,
        ('00000000-0000-4000-8000-' || lpad(u::text, 12, '0'))::uuid, 'P' || ((u - 1) * 3 + p), 'blue', p - 1
      from generate_series(1, 200) u, generate_series(1, 3) p;
    insert into public.library (profile_id, meta_id, kind, added_at, updated_at, synced_at)
      select '${P1}', 'tt' || lpad(i::text, 7, '0'), case when i <= 200 then 128 else 0 end, 1, ${T} + i,
        case when i > 1998 then now() - interval '5 seconds' when i <= 200 then now() - interval '120 days' else now() - interval '30 days' end
      from generate_series(1, 2000) i;
    insert into public.progress (profile_id, meta_id, kind, entries, updated_at, synced_at)
      select '${P1}', 'tt' || lpad(i::text, 7, '0'), 0, '\\x01003c7800'::bytea, ${T} + i,
        case when i > 1998 then now() - interval '5 seconds' else now() - interval '30 days' end
      from generate_series(1, 2000) i;
    insert into public.anime_links (profile_id, anilist, canonical, updated_at, synced_at)
      select '${P1}', i, 'tt' || lpad(i::text, 7, '0'), ${T} + i,
        case when i = 1000 then now() - interval '5 seconds' else now() - interval '30 days' end
      from generate_series(1, 1000) i;
    insert into public.playlists (id, profile_id, name, items, deleted, updated_at, synced_at)
      select ('00000002-0000-4000-8000-' || lpad(i::text, 12, '0'))::uuid, '${P1}', 'L' || i, '\\x01'::bytea, i > 50, ${T} + i,
        case when i = 1 then now() - interval '5 seconds' else now() - interval '30 days' end
      from generate_series(1, 500) i;
    insert into public.friend_settings (profile_id, code)
      select ('00000001-0000-4000-8000-' || lpad(p::text, 12, '0'))::uuid, 'A' || translate(lpad(p::text, 7, '0'), '01', 'XY') from generate_series(1, 150) p;
    insert into public.friendships (a, b, state, blocked_by)
      select ('00000001-0000-4000-8000-' || lpad(p::text, 12, '0'))::uuid, ('00000001-0000-4000-8000-' || lpad((p + d)::text, 12, '0'))::uuid,
        case when (p + d) % 10 = 0 then 'blocked' else 'accepted' end,
        case when (p + d) % 10 = 0 then ('00000001-0000-4000-8000-' || lpad(p::text, 12, '0'))::uuid else null end
      from generate_series(1, 130) p, generate_series(1, 15) d where p + d <= 150;
    insert into public.tv_sign_in (code_hash, poll_hash, device, ip_hash, expires_at, answer, user_id)
      select md5('c' || i) || md5('c2_' || i), md5('p' || i) || md5('p2_' || i), 'Apple TV',
        md5('i' || (i % 500)) || md5('i2_' || (i % 500)), now() + interval '4 minutes',
        case when i <= 2500 then 'approved' else null end,
        case when i <= 2500 then ('00000000-0000-4000-8000-' || lpad(((i % 50) + 1)::text, 12, '0'))::uuid else null end
      from generate_series(1, 3000) i;
    set session_replication_role = origin;
  `);
  await db.exec("VACUUM ANALYZE");
}, 30_000);

describe("query plans use the added indexes", () => {
  test("incremental sync pulls use pull indexes with no Sort and Index Only Scan for RLS", async () => {
    await as(db, U1);
    for (const [table, key, idx] of [
      ["library", "meta_id", "library_pull_idx"],
      ["progress", "meta_id", "progress_pull_idx"],
      ["anime_links", "anilist", "anime_links_pull_idx"],
      ["playlists", "id", "playlists_pull_idx"],
    ]) {
      const p = await plan(`select ${key}, updated_at, synced_at from public.${table} where profile_id = '${P1}' and synced_at > now() - interval '1 minute' order by synced_at, ${key} limit 1000`);
      expect(p).toMatch(new RegExp(`Index( Only)? Scan using ${idx}`));
      expect(p).not.toContain("Sort Key:");
      expect(p).toContain("Index Only Scan using profiles_user_id_idx");
    }
  });

  test("FK cascade checks on friendships.blocked_by and tv_sign_in.user_id avoid Seq Scans", async () => {
    for (const [role, sql, idx] of [
      [null, `select 1 from public.friendships where blocked_by = '${P1}'`, "friendships_blocked_by_idx"],
      [SERVICE, `select 1 from public.tv_sign_in where user_id = '${U1}'`, "tv_sign_in_user_idx"],
    ] as const) {
      await as(db, role);
      const p = await plan(sql);
      expect(p).toContain(idx);
      expect(p).not.toContain("Seq Scan");
    }
  });

  test("partial indexes accelerate live playlist counts and tv_sign_in eviction", async () => {
    await as(db, null);
    expect(await plan(`select count(*) from public.playlists where profile_id = '${P1}' and not deleted`)).toContain("Index Only Scan using playlists_live_profile_idx");
    await as(db, SERVICE);
    expect(await plan(`select id from public.tv_sign_in where answer is null order by id limit 10`)).toContain("Index Only Scan using tv_sign_in_unanswered_idx");
  });

  test("friend_pair and friend_topic_allowed probe the unique friendships_pair index", async () => {
    await as(db, null);
    expect(await plan(`select * from public.friendships where least(a, b) = least('${P1}'::uuid, '${P4}'::uuid) and greatest(a, b) = greatest('${P1}'::uuid, '${P4}'::uuid)`)).toContain(
      "Index Scan using friendships_pair",
    );
    const topicPlan = await plan(
      `select exists (select 1 from public.profiles o join public.friendships f on least(f.a, f.b) = least('${P1}'::uuid, o.id) and greatest(f.a, f.b) = greatest('${P1}'::uuid, o.id) where o.user_id = '${U2}' and f.state = 'accepted')`,
    );
    expect(topicPlan).toContain("Index Only Scan using profiles_user_id_idx");
    expect(topicPlan).toContain("Index Scan using friendships_pair");
  });
});

describe("statement-level playlist cap replaces the per-row N+1 trigger", () => {
  test("batch insert of 100 live playlists succeeds, 101st fails, and updates still pass", async () => {
    await as(db, U1);
    const batch = (n: number, from: number, deleted = false) =>
      `insert into public.playlists (id, profile_id, name, items, deleted, updated_at) select ('00000009-0000-4000-8000-' || lpad(i::text, 12, '0'))::uuid, '${P2}', 'B' || i, '\\x01'::bytea, ${deleted}, ${T} + i from generate_series(${from}, ${from + n - 1}) i`;
    for (const [sql, bad] of [
      [batch(101, 1), true],
      [batch(100, 1), false],
      [batch(1, 101), true],
      [`insert into public.playlists (id, profile_id, name, items, deleted, updated_at) values ('00000009-0000-4000-8000-000000000001', '${P2}', 'Renamed', '\\x01'::bytea, false, ${T + 500}) on conflict (profile_id, id) do update set name = excluded.name, updated_at = excluded.updated_at`, false],
      [batch(1, 101, true), false],
    ] as const)
      expect(await fails(db, sql)).toBe(bad);
  });

  test("old per-row playlists_limit trigger is removed", async () => {
    await as(db, null);
    const triggers = (await db.query<{ tgname: string }>(`select tgname from pg_trigger where tgrelid = 'public.playlists'::regclass and not tgisinternal`)).rows;
    expect(triggers.map((t) => t.tgname)).not.toContain("playlists_limit");
  });
});
