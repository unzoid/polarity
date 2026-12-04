// TV sign-in migration (20261109000000_tv_sign_in.sql, #133) in PGlite. Shared DB, tests run in order.
import { beforeAll, describe, expect, test } from "bun:test";
import { as, countOf, execAs, migratedDb, one, refusal, SERVICE, TEST_IDS, type Db } from "./supabaseStub";

const { A, B } = TEST_IDS;
let db: Db;
const h = (n: number | string) => String(n).padStart(64, "0");
const ref = (sql: string) => refusal(db, sql);
const start = (code: number, poll: number, ip = 1, device = "Living room TV") =>
  db.exec(`select tv_sign_in_start('${h(code)}', '${h(poll)}', '${device.replace(/'/g, "''")}', '${h(`ff${ip}`)}')`);
const look = (user: string, code: number) => one<string | null>(db, `tv_sign_in_look('${user}', '${h(code)}')`);
const answer = (user: string, code: number, approve: boolean) => one<boolean>(db, `tv_sign_in_answer('${user}', '${h(code)}', ${approve})`);
const claim = async (poll: number) => (await db.query<{ state: string; user_id: string | null }>(`select * from tv_sign_in_claim('${h(poll)}')`)).rows[0];
const asOwnerThenService = (sql: string) => execAs(db, null, sql, SERVICE);
const expireAll = () => asOwnerThenService(`update tv_sign_in set expires_at = now() - interval '1 second'`);

beforeAll(async () => {
  ({ db } = await migratedDb({ users: [A, B] }));
}, 30_000);

describe("who gets in", () => {
  test("signed-in users and anonymous clients can't read the table or run the functions", async () => {
    await as(db, A);
    for (const sql of [`select * from tv_sign_in`, `select tv_sign_in_look('${A}', '${h(1)}')`, `select * from tv_sign_in_claim('${h(1)}')`])
      expect(await ref(sql)).toMatch(/permission denied/);
    await as(db, null);
    await db.exec(`set role anon`);
    expect(await ref(`select tv_sign_in_start('${h(1)}', '${h(2)}', 'TV', '${h(3)}')`)).toMatch(/permission denied/);
    await as(db, SERVICE);
  });
});

describe("a request", () => {
  test("is pending until answered, then handed to the TV once with the approving account", async () => {
    await start(1, 101);
    expect(await claim(101)).toEqual({ state: "pending", user_id: null });
    expect(await look(A, 1)).toBe("Living room TV");
    expect(await answer(A, 1, true)).toBe(true);
    expect(await look(B, 1)).toBeNull();
    expect(await answer(B, 1, true)).toBe(false);
    expect(await claim(101)).toEqual({ state: "approved", user_id: A });
    expect(await claim(101)).toEqual({ state: "expired", user_id: null });
    expect(await countOf(db, "tv_sign_in")).toBe(0);
  });

  test("denied: the TV hears so once, and no account is attached", async () => {
    await start(2, 102);
    expect(await answer(A, 2, false)).toBe(true);
    expect(await claim(102)).toEqual({ state: "denied", user_id: null });
    expect(await countOf(db, "tv_sign_in")).toBe(0);
  });

  test("expires: it can't be looked up, answered or collected, and the next request deletes it", async () => {
    await start(3, 103);
    await expireAll();
    expect(await look(A, 3)).toBeNull();
    expect(await answer(A, 3, true)).toBe(false);
    expect(await claim(103)).toEqual({ state: "expired", user_id: null });
    await start(4, 104);
    await expireAll();
    await start(5, 105);
    expect(await countOf(db, "tv_sign_in")).toBe(1);
  });

  test("an unknown code or secret finds nothing", async () => {
    expect(await look(A, 999)).toBeNull();
    expect(await answer(A, 999, true)).toBe(false);
    expect(await claim(999)).toEqual({ state: "expired", user_id: null });
  });

  test("values are checked: hashes, device names, and an approval needs an account", async () => {
    for (const [sql, pat] of [
      [`select tv_sign_in_start('abc', '${h(9)}', 'TV', '${h(9)}')`, /check/],
      [`select tv_sign_in_start('${h(10)}', '${h(11)}', '', '${h(9)}')`, /check/],
      [`select tv_sign_in_start('${h(10)}', '${h(11)}', '${"x".repeat(41)}', '${h(9)}')`, /check/],
      [`select tv_sign_in_start('${h(10)}', '${h(11)}', E'TV\\nline', '${h(9)}')`, /check/],
      [`insert into tv_sign_in (code_hash, poll_hash, device, ip_hash, answer) values ('${h(12)}', '${h(13)}', 'TV', '${h(9)}', 'approved')`, /check/],
      [`select tv_sign_in_start('${h(5)}', '${h(14)}', 'TV', '${h(9)}')`, /unique/],
    ] as const)
      expect(await ref(sql)).toMatch(pat);
  });
});

describe("limits", () => {
  test("five live requests from one address; others still get theirs", async () => {
    await expireAll();
    for (let i = 0; i < 5; i++) await start(20 + i, 120 + i, 7);
    expect(await ref(`select tv_sign_in_start('${h(30)}', '${h(130)}', 'TV', '${h("ff7")}')`)).toBe("rate_limited");
    await start(31, 131, 8);
    await expireAll();
    await start(32, 132, 7);
  });

  test("ten code lookups per user in ten minutes, counted per user", async () => {
    await asOwnerThenService(`delete from tv_sign_in_tries`);
    for (let i = 0; i < 9; i++) await look(A, 999);
    expect(await look(A, 32)).toBe("Living room TV");
    expect(await ref(`select tv_sign_in_look('${A}', '${h(32)}')`)).toBe("rate_limited");
    expect(await look(B, 32)).toBe("Living room TV");
    await asOwnerThenService(`update tv_sign_in_tries set at = now() - interval '11 minutes'`);
    expect(await look(A, 32)).toBe("Living room TV");
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${A}'`)).toBe(1);
  });

  test("answers to codes that aren't there count towards the same limit; a right answer always goes through", async () => {
    await asOwnerThenService(`delete from tv_sign_in_tries`);
    for (let i = 0; i < 10; i++) expect(await answer(A, 900 + i, true)).toBe(false);
    expect(await ref(`select tv_sign_in_answer('${A}', '${h(910)}', true)`)).toBe("rate_limited");
    expect(await ref(`select tv_sign_in_look('${A}', '${h(910)}')`)).toBe("rate_limited");
    await start(41, 141, 10);
    expect(await answer(A, 41, false)).toBe(true);
    expect(await claim(141)).toEqual({ state: "denied", user_id: null });
  });

  test("lookups older than ten minutes are deleted whoever made them", async () => {
    await asOwnerThenService(`update tv_sign_in_tries set at = now() - interval '11 minutes'`);
    await look(B, 999);
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${A}'`)).toBe(0);
  });

  test("full: the oldest unanswered requests make way for new ones, answered ones stay", async () => {
    await expireAll();
    await start(50, 150, 11);
    await answer(A, 50, true);
    await asOwnerThenService(`insert into tv_sign_in (code_hash, poll_hash, device, ip_hash, created_at)
      select lpad(to_hex(1000000 + n), 64, '0'), lpad(to_hex(2000000 + n), 64, '0'), 'TV', lpad(to_hex(3000000 + n), 64, '0'),
        now() - interval '1 minute' + n * interval '1 millisecond' from generate_series(1, 9999) n`);
    expect(await countOf(db, "tv_sign_in")).toBe(10000);
    await start(51, 151, 12);
    expect(await countOf(db, "tv_sign_in")).toBe(10000);
    expect(await countOf(db, `tv_sign_in where code_hash = '${h(51)}'`)).toBe(1);
    expect(await countOf(db, `tv_sign_in where code_hash = lpad(to_hex(1000001), 64, '0')`)).toBe(0);
    expect(await claim(150)).toEqual({ state: "approved", user_id: A });
    await expireAll();
  });

  test("a deleted account takes its lookups and approvals with it", async () => {
    await start(40, 140, 9);
    await answer(B, 40, true);
    await asOwnerThenService(`delete from auth.users where id = '${B}'`);
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${B}'`)).toBe(0);
    expect(await claim(140)).toEqual({ state: "expired", user_id: null });
  });
});
