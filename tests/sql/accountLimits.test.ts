// Account limits migration (20261107000000_account_limits.sql, #110) in PGlite. Shared DB, tests run in order.
import { beforeAll, describe, expect, test } from "bun:test";
import { encodeEntries } from "../../src/lib/account/progressCodec";
import { as, countOf, execAs, hex, migratedDb, refusal, sqlFile, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, PA, PA2, PA3, PB, T } = TEST_IDS;
let db: Db;
const ref = (sql: string) => refusal(db, sql);
const rows = (table: string, profile: string) => countOf(db, `${table} where profile_id = '${profile}'`);
const backdate = (where: string) =>
  execAs(
    db,
    null,
    `set session_replication_role = replica; update ${where.replace(" where ", " set synced_at = now() - interval '91 days' where ")}; set session_replication_role = default;`,
    A,
  );
const library = (profile: string, n: number, from = 1, kind = 0) =>
  `insert into library(profile_id, meta_id, kind, added_at, updated_at) select '${profile}', 'tt' || i, ${kind}, 1, ${T} from generate_series(${from}, ${from + n - 1}) i`;
const progress = (profile: string, n: number, from = 1) =>
  `insert into progress(profile_id, meta_id, kind, entries, updated_at) select '${profile}', 'tt' || i, 0, '\\x0100010100'::bytea, ${T} from generate_series(${from}, ${from + n - 1}) i`;

beforeAll(async () => {
  ({ db } = await migratedDb({
    users: [A],
    profiles: [[PA, A, "A"], [PA2, A, "A2"], [PA3, A, "A3"]],
    grantAll: true,
    asUser: A,
  }));
}, 30_000);

describe("row caps (#110)", () => {
  test("a profile keeps up to 5,000 library rows; past that the insert is refused, updates still go", async () => {
    expect(await ref(library(PA, 5_000))).toBe("");
    expect(await ref(library(PA, 1, 5_001))).toBe("library_limit");
    expect(await rows("library", PA)).toBe(5_000);
    expect(await ref(`${library(PA, 3, 4_999)} on conflict (profile_id, meta_id) do update set updated_at = excluded.updated_at + 1`)).toBe("library_limit");
    expect(await ref(`update library set kind = 128, updated_at = ${T + 1} where profile_id = '${PA}' and meta_id = 'tt1'`)).toBe("");
    expect(await ref(`insert into library values ('${PA}','tt1',0,1,${T + 2}) on conflict (profile_id, meta_id) do update set kind = 0, updated_at = excluded.updated_at`)).toBe("");
  }, 60_000);

  test("removals changed more than 90 days ago make room at the cap; newer ones don't", async () => {
    await db.exec(`update library set kind = 128, updated_at = ${T + 3} where profile_id = '${PA}' and meta_id in ('tt2','tt3')`);
    expect(await ref(library(PA, 1, 20_001))).toBe("library_limit");
    await backdate(`library where profile_id = '${PA}' and meta_id in ('tt2','tt3')`);
    expect(await ref(library(PA, 1, 20_001))).toBe("");
    expect(await rows("library", PA)).toBe(4_999);
    expect(await ref(library(PA, 1, 20_002))).toBe("");
    expect(await ref(library(PA, 1, 20_003))).toBe("library_limit");
  }, 60_000);

  test("an account keeps up to 5,000 library rows across its profiles", async () => {
    expect(await ref(library(PA2, 5_000))).toBe("");
    expect(await ref(library(PA3, 1))).toBe("library_limit");
    expect(await rows("library", PA3)).toBe(0);
  }, 60_000);

  test("progress: 5,000 titles a profile, 5,000 an account", async () => {
    for (const [sql, err] of [
      [progress(PA, 5_000), ""],
      [progress(PA, 1, 5_001), "progress_limit"],
      [progress(PA2, 5_000), ""],
      [progress(PA3, 1), "progress_limit"],
    ])
      expect(await ref(sql)).toBe(err);
  }, 60_000);

  test("anime links: 5,000 a profile", async () => {
    const links = (n: number, from = 1) =>
      `insert into anime_links(profile_id, anilist, canonical, updated_at) select '${PA3}', i, 'kitsu:' || i, ${T} from generate_series(${from}, ${from + n - 1}) i`;
    expect(await ref(links(5_000))).toBe("");
    expect(await ref(links(1, 5_001))).toBe("anime_links_limit");
  }, 60_000);

  test("playlists: 1,000 rows a profile with removed ones, still 100 live", async () => {
    const lists = (n: number, from: number, deleted: boolean) =>
      `insert into playlists(id, profile_id, name, items, deleted, updated_at) select ('00000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid, '${PA3}', 'L', '\\x01', ${deleted}, ${T} from generate_series(${from}, ${from + n - 1}) i`;
    for (const [sql, err] of [
      [lists(100, 1, false), ""],
      [lists(1, 101, false), "playlist_limit"],
      [lists(900, 101, true), ""],
      [lists(1, 1001, true), "playlist_limit"],
    ])
      expect(await ref(sql)).toBe(err);
    await backdate(`playlists where deleted and profile_id = '${PA3}'`);
    expect(await ref(lists(1, 1001, true))).toBe("");
    expect(await rows("playlists", PA3)).toBe(101);
  }, 60_000);

  test("a removed playlist keeps no titles", async () => {
    const id = "00000000-0000-0000-0000-00000000f001";
    await db.exec(`insert into playlists(id, profile_id, name, items, updated_at) values ('${id}', '${PA}', 'L', '\\x010203', ${T});
      update playlists set deleted = true, items = '\\x01020304', updated_at = ${T + 1} where id = '${id}'`);
    expect([...(await db.query<{ items: Uint8Array }>(`select items from playlists where id = '${id}'`)).rows[0].items]).toEqual([1]);
  });
});

describe("value checks (#110)", () => {
  beforeAll(() => db.exec(`delete from library where profile_id = '${PA2}'; delete from progress where profile_id = '${PA2}';`));
  const entry = (video: string) => hex(encodeEntries("tt5", [{ videoId: video, position: 1, duration: 1, updatedAt: T }]));

  test("in the one-entry mode a title's progress is up to 512 bytes; keeping every episode allows more", async () => {
    await db.exec(`delete from progress where profile_id = '${PA3}'`);
    expect(await ref(`insert into progress values ('${PA3}','tt5',0,'${entry("x".repeat(480))}',${T})`)).toBe("");
    expect(await ref(`insert into progress values ('${PA3}','tt6',0,'${entry("x".repeat(600))}',${T})`)).toBe("bad_entries");
    await execAs(db, null, sqlFile("optional/per_episode_progress.sql"), A);
    expect(await ref(`insert into progress values ('${PA3}','tt6',0,'${entry("x".repeat(600))}',${T})`)).toBe("");
    await execAs(db, null, sqlFile("optional/per_episode_progress_off.sql"), A);
  });

  test("ids: no control characters, at most 200 bytes", async () => {
    await db.exec(`delete from library where profile_id = '${PA3}'`);
    for (const [sql, pat] of [
      [`insert into library values ('${PA3}',E'tt1\\n',0,1,${T})`, /library_meta_id_format/],
      [`insert into library values ('${PA3}','${"é".repeat(101)}',0,1,${T})`, /library_meta_id_format/],
      [`insert into progress values ('${PA3}',E'tt\\t1',0,'\\x0100010100',${T})`, /progress_meta_id_format/],
    ] as const)
      expect(await ref(sql)).toMatch(pat);
    expect(await ref(`insert into library values ('${PA3}','${"x".repeat(200)}',0,1,${T})`)).toBe("");
  });

  test("times: added_at is clamped to 1970 .. now + 5 min, negative updated_at is refused", async () => {
    await db.exec(`insert into library values ('${PA3}','tt2',0,-5,${T}), ('${PA3}','tt3',0,2000000000,${T})`);
    const added = (await db.query<{ meta_id: string; added_at: number }>(`select meta_id, added_at from library where meta_id in ('tt2','tt3') and profile_id = '${PA3}' order by meta_id`)).rows;
    expect(added[0].added_at).toBe(0);
    expect(added[1].added_at).toBeLessThanOrEqual(Math.floor(Date.now() / 1000) + 301);
    expect(await ref(`insert into library values ('${PA3}','tt4',0,1,-1)`)).toMatch(/library_times/);
    expect(await ref(`insert into anime_links(profile_id, anilist, canonical, updated_at) values ('${PA}',1,'tt1',-1)`)).toMatch(/anime_links_times/);
  });

  test("profiles, playlists and settings", async () => {
    for (const [sql, pat] of [
      [`update profiles set avatar = 'Big Avatar' where id = '${PA}'`, /profiles_avatar_format/],
      [`update profiles set name = E'A\\u0007' where id = '${PA}'`, /profiles_name_format/],
      [`update profiles set position = 5000 where id = '${PA}'`, /profiles_position_range/],
      [`insert into playlists(id, profile_id, name, items, updated_at) values (gen_random_uuid(), '${PA}', E'a\\nb', '\\x01', ${T})`, /playlists_name_format/],
      [`insert into profile_settings(profile_id, data, updated_at) values ('${PA}', '[]', ${T})`, /profile_settings_object/],
    ] as const)
      expect(await ref(sql)).toMatch(pat);
    expect(await ref(`update profiles set avatar = 'aurora' where id = '${PA}'`)).toBe("");
    expect(await ref(`insert into profile_settings(profile_id, data, updated_at) values ('${PA}', '{"prefs":{}}', ${T})`)).toBe("");
  });

  test("supabase/checks/account_limits.sql finds nothing to fix and validates the checks", async () => {
    await as(db, null);
    const out = await db.exec(sqlFile("checks/account_limits.sql"));
    for (const r of out.slice(0, -1)) expect(r.rows.every((x: any) => Number(x.rows) === 0)).toBe(true);
    expect((await db.query(`select conname from pg_constraint where not convalidated and connamespace = 'public'::regnamespace`)).rows).toEqual([]);
  });
});

describe("admin scripts (#110)", () => {
  test("account_usage.sql lists accounts by size with their rows per table", async () => {
    await as(db, null);
    await db.exec(`insert into auth.users(id, email) values ('${B}', 'b@example.com');
      insert into profiles(id, user_id, name) values ('${PB}','${B}','B');
      insert into library values ('${PB}','tt1',0,1,${T});`);
    const [largest, signups] = await db.exec(sqlFile("admin/account_usage.sql"));
    const accounts = largest.rows as any[];
    expect(accounts.map((r) => r.user_id)).toEqual([A, B]);
    expect(accounts[0]).toMatchObject({ profiles: 3, anime_links: 5_000 });
    expect(accounts[1]).toMatchObject({ email: "b@example.com", profiles: 1, library: 1, progress: 0 });
    expect(Number((signups.rows[0] as any).accounts)).toBe(2);
  });

  test("delete_account.sql deletes an account's rows, keeping the sign-in or not", async () => {
    const script = sqlFile("admin/delete_account.sql").replace("00000000-0000-0000-0000-000000000000", B);
    await db.exec(script.replace("keep_sign_in boolean := false", "keep_sign_in boolean := true"));
    expect(await rows("library", PB)).toBe(0);
    expect(await countOf(db, `profiles where user_id = '${B}'`)).toBe(0);
    expect(await countOf(db, `auth.users where id = '${B}'`)).toBe(1);
    await db.exec(script);
    expect(await countOf(db, `auth.users where id = '${B}'`)).toBe(0);
    expect(await rows("library", PA)).toBeGreaterThan(0);
    expect(await ref(script)).toMatch(/No account has the id/);
  });
});

describe("bughunt hardening", () => {
  let hdb: Db;
  const href = (sql: string) => refusal(hdb, sql);
  const hrows = (table: string, profile: string) => countOf(hdb, `${table} where profile_id = '${profile}'`);
  const hbackdate = (where: string) =>
    execAs(
      hdb,
      null,
      `set session_replication_role = replica; update ${where.replace(" where ", " set synced_at = now() - interval '91 days' where ")}; set session_replication_role = default;`,
      A,
    );

  beforeAll(async () => {
    ({ db: hdb } = await migratedDb({
      users: [A, B],
      profiles: [[PA, A, "A"], [PA2, A, "A2"], [PA3, A, "A3"], [PB, B, "B"]],
      grantAll: true,
      asUser: A,
    }));
  }, 30_000);

  test("playlists PK is (profile_id, id): Account A and Account B can upsert the same playlist UUID", async () => {
    const sharedId = "00000000-0000-0000-0000-00000000beef";
    const upsert = (profile: string, name: string, at: number) =>
      `insert into playlists(id, profile_id, name, items, updated_at) values ('${sharedId}', '${profile}', '${name}', '\\x01', ${at})
       on conflict (profile_id, id) do update set name = excluded.name, updated_at = excluded.updated_at`;

    await as(hdb, A);
    expect(await href(upsert(PA, "A List", T))).toBe("");
    expect(await href(upsert(PA2, "A2 List", T))).toBe("");

    await as(hdb, B);
    expect(await href(upsert(PB, "B List", T))).toBe("");
    expect(await href(upsert(PB, "B Updated", T + 1))).toBe("");
    expect((await hdb.query<{ name: string }>(`select name from playlists where id = '${sharedId}'`)).rows).toEqual([{ name: "B Updated" }]);

    await as(hdb, A);
    expect((await hdb.query<{ profile_id: string; name: string }>(`select profile_id, name from playlists where id = '${sharedId}' order by profile_id`)).rows).toEqual([
      { profile_id: PA, name: "A List" },
      { profile_id: PA2, name: "A2 List" },
    ]);
    await hdb.exec(`delete from playlists where id = '${sharedId}'`);
  });

  test("cross-profile profile_id reassignment is rejected on library, progress, anime_links, and playlists", async () => {
    await as(hdb, A);
    const pid = "00000000-0000-0000-0000-00000000cafe";
    await hdb.exec(`
      insert into library(profile_id, meta_id, kind, added_at, updated_at) values ('${PA}', 'tt9001', 0, 1, ${T});
      insert into progress(profile_id, meta_id, kind, entries, updated_at) values ('${PA}', 'tt9001', 0, '\\x0100010100'::bytea, ${T});
      insert into anime_links(profile_id, anilist, canonical, updated_at) values ('${PA}', 9001, 'tt9001', ${T});
      insert into playlists(id, profile_id, name, items, updated_at) values ('${pid}', '${PA}', 'P', '\\x01', ${T});
    `);
    for (const sql of [
      `update library set profile_id = '${PA2}', updated_at = ${T + 1} where profile_id = '${PA}' and meta_id = 'tt9001'`,
      `update progress set profile_id = '${PA2}', updated_at = ${T + 1} where profile_id = '${PA}' and meta_id = 'tt9001'`,
      `update anime_links set profile_id = '${PA2}', updated_at = ${T + 1} where profile_id = '${PA}' and anilist = 9001`,
      `update playlists set profile_id = '${PA2}', updated_at = ${T + 1} where profile_id = '${PA}' and id = '${pid}'`,
    ]) {
      expect(await href(sql)).toBe("immutable_profile_id");
    }
    await hdb.exec(`delete from library where profile_id = '${PA}'; delete from progress where profile_id = '${PA}'; delete from anime_links where profile_id = '${PA}'; delete from playlists where profile_id = '${PA}';`);
  });

  test("playlist 100-live-limit is enforced on UPDATE and ON CONFLICT revivals", async () => {
    await as(hdb, A);
    const id = (n: number) => `00000000-0000-0000-0000-${String(n).padStart(12, "0")}`;
    await hdb.exec(`
      insert into playlists(id, profile_id, name, items, deleted, updated_at)
      select ('00000000-0000-0000-0000-' || lpad(i::text, 12, '0'))::uuid, '${PA3}', 'L' || i, '\\x01', i > 100, ${T}
      from generate_series(1, 102) i
    `);
    // Updating an existing live playlist at the cap still succeeds.
    expect(await href(`update playlists set name = 'Renamed', updated_at = ${T + 1} where profile_id = '${PA3}' and id = '${id(1)}'`)).toBe("");
    // Reviving a deleted playlist via UPDATE fails with playlist_limit.
    expect(await href(`update playlists set deleted = false, updated_at = ${T + 1} where profile_id = '${PA3}' and id = '${id(101)}'`)).toBe("playlist_limit");
    // Reviving a deleted playlist via INSERT ... ON CONFLICT (profile_id, id) DO UPDATE also fails.
    expect(
      await href(
        `insert into playlists(id, profile_id, name, items, deleted, updated_at) values ('${id(101)}', '${PA3}', 'Revived', '\\x01', false, ${T + 2})
         on conflict (profile_id, id) do update set deleted = excluded.deleted, name = excluded.name, updated_at = excluded.updated_at`,
      ),
    ).toBe("playlist_limit");
    // Deleting one live playlist makes room for reviving exactly one deleted playlist.
    expect(await href(`update playlists set deleted = true, updated_at = ${T + 2} where profile_id = '${PA3}' and id = '${id(1)}'`)).toBe("");
    expect(await href(`update playlists set deleted = false, updated_at = ${T + 3} where profile_id = '${PA3}' and id = '${id(101)}'`)).toBe("");
    expect(await href(`update playlists set deleted = false, updated_at = ${T + 3} where profile_id = '${PA3}' and id = '${id(102)}'`)).toBe("playlist_limit");
  }, 60_000);

  test("account-level library cap (10,000) purges >90-day tombstones across all profiles before refusing", async () => {
    await as(hdb, A);
    expect(await href(library(PA, 5_000))).toBe("");
    expect(await href(library(PA2, 5_000))).toBe("");
    expect(await href(library(PA3, 1))).toBe("library_limit");

    // Recent tombstones in PA (< 90 days) do NOT get purged for PA3.
    await hdb.exec(`update library set kind = 128, updated_at = ${T + 1} where profile_id = '${PA}' and meta_id in ('tt1', 'tt2')`);
    expect(await href(library(PA3, 1))).toBe("library_limit");

    // Once >90 days old, PA's tombstones are purged when PA3 hits the account cap.
    await hbackdate(`library where profile_id = '${PA}' and meta_id in ('tt1', 'tt2')`);
    expect(await href(library(PA3, 1))).toBe("");
    expect(await hrows("library", PA)).toBe(4_998);
    expect(await hrows("library", PA3)).toBe(1);
    expect(await href(library(PA3, 1, 2))).toBe("");
    expect(await href(library(PA3, 1, 3))).toBe("library_limit");
  }, 60_000);
});
