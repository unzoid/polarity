// 20261112000000_friends_on_by_default.sql in PGlite (#428). Shared DB.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, migratedDb, one, TEST_IDS, type Db } from "./supabaseStub";

const { A, B, PA: OLD_OFF, PA2: OLD_ON, PA3: NEW, PA4: NEW_OFF, PB: OTHER } = TEST_IDS;
let db: Db;
const defaultOn = (p: string) => one<string | null>(db, `friend_default_on('${p}')`);
const settings = async (p: string) => (await db.query(`select show_online, show_watching, joinable from friend_settings('${p}')`)).rows;

beforeAll(async () => {
  const m = await migratedDb({
    stopBefore: "20261112000000_friends_on_by_default.sql",
    users: [A, B],
    profiles: [[OLD_OFF, A, "Ada", "blue"], [OLD_ON, A, "Ari", "green"]],
    grantAll: true,
    asUser: A,
  });
  db = m.db;
  await db.exec(`select friend_on('${OLD_ON}')`);
  await m.finish();
  await db.exec(`insert into profiles(id, user_id, name, avatar) values ('${NEW}','${A}','Ann','red'), ('${NEW_OFF}','${A}','Abe','red'), ('${OTHER}','${B}','Bo','green');`);
}, 30_000);

describe("Friends on by default", () => {
  test("a new profile gets it on once: online and joinable, what it watches hidden", async () => {
    await as(db, A);
    expect(await defaultOn(NEW)).toMatch(/^[2-9A-HJ-NP-Z]{8}$/);
    expect(await settings(NEW)).toEqual([{ show_online: true, show_watching: false, joinable: true }]);
    expect(await defaultOn(NEW)).toBeNull();
  });

  test("a profile that turned it off keeps it off", async () => {
    await as(db, A);
    for (const p of [NEW, NEW_OFF]) {
      await db.exec(`select friend_off('${p}')`);
      expect(await defaultOn(p)).toBeNull();
      expect(await settings(p)).toEqual([]);
    }
  });

  test("profiles from before the migration keep what they have", async () => {
    await as(db, A);
    expect(await defaultOn(OLD_OFF)).toBeNull();
    expect(await settings(OLD_OFF)).toEqual([]);
    expect(await defaultOn(OLD_ON)).toBeNull();
    expect(await settings(OLD_ON)).toEqual([{ show_online: true, show_watching: true, joinable: true }]);
  });

  test("only for the caller's own profiles, and never for someone signed out", async () => {
    await as(db, A);
    await expect(db.query(`select friend_default_on('${OTHER}')`)).rejects.toThrow(/not_your_profile/);
    await as(db, null);
    await expect(db.query(`select friend_default_on('${OTHER}')`)).rejects.toThrow();
    await as(db, B);
    expect(await settings(OTHER)).toEqual([]);
  });

  test("the list of who chose is closed to callers", async () => {
    await as(db, A);
    await expect(db.query(`select * from public.friend_chosen`)).resolves.toMatchObject({ rows: [] });
  });
});
