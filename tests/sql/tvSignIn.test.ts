// TV sign-in migration (20261109000000_tv_sign_in.sql, #133) in PGlite. Shared DB, tests run in order.
import { beforeAll, describe, expect, test } from "bun:test";
import { callerAddress, handleTvSignIn, hasRequiredAal, jwtAal, type TvSignInDeps } from "../../supabase/functions/tv-sign-in/handler";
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

  test("ten failed code lookups per user in ten minutes, counted per user; hits are blocked once capped", async () => {
    await asOwnerThenService(`delete from tv_sign_in_tries`);
    for (let i = 0; i < 9; i++) expect(await look(A, 999)).toBeNull();
    // Hits do not consume a try before the limit is reached.
    expect(await look(A, 32)).toBe("Living room TV");
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${A}'`)).toBe(9);
    // 10th miss reaches the cap; subsequent hits and misses are both rate-limited.
    expect(await look(A, 999)).toBeNull();
    expect(await ref(`select tv_sign_in_look('${A}', '${h(32)}')`)).toBe("rate_limited");
    expect(await look(B, 32)).toBe("Living room TV");
    await asOwnerThenService(`update tv_sign_in_tries set at = now() - interval '11 minutes'`);
    expect(await look(A, 32)).toBe("Living room TV");
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${A}'`)).toBe(0);
    expect(await look(A, 999)).toBeNull();
    expect(await countOf(db, `tv_sign_in_tries where user_id = '${A}'`)).toBe(1);
  });

  test("answers and lookups share the ten-miss limit, and valid hits are blocked once capped", async () => {
    await asOwnerThenService(`delete from tv_sign_in_tries`);
    for (let i = 0; i < 10; i++) expect(await answer(A, 900 + i, true)).toBe(false);
    expect(await ref(`select tv_sign_in_answer('${A}', '${h(910)}', true)`)).toBe("rate_limited");
    expect(await ref(`select tv_sign_in_look('${A}', '${h(910)}')`)).toBe("rate_limited");
    // Even a valid live code is blocked for the capped user (no state mutation).
    await start(41, 141, 10);
    expect(await ref(`select tv_sign_in_answer('${A}', '${h(41)}', false)`)).toBe("rate_limited");
    expect(await ref(`select tv_sign_in_look('${A}', '${h(41)}')`)).toBe("rate_limited");
    expect(await claim(141)).toEqual({ state: "pending", user_id: null });
    // Another uncapped user can still answer the live request.
    expect(await answer(B, 41, false)).toBe(true);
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

describe("hardening: advisory lock, claim lease, client IP, and MFA AAL2", () => {
  const claimBegin = async (pollHash: string) =>
    (await db.query<{ state: string; user_id: string | null }>(`select * from tv_sign_in_claim_begin('${pollHash}')`)).rows[0];
  const claimFinish = (pollHash: string) => db.exec(`select tv_sign_in_claim_finish('${pollHash}')`);
  const claimRelease = (pollHash: string) => db.exec(`select tv_sign_in_claim_release('${pollHash}')`);

  test("tv_sign_in_try holds a transaction-scoped advisory lock per user", async () => {
    await as(db, SERVICE);
    await asOwnerThenService(`delete from tv_sign_in_tries`);
    await db.exec(`begin; select tv_sign_in_try('${A}');`);
    expect(await countOf(db, `pg_locks where locktype = 'advisory' and pid = pg_backend_pid()`)).toBeGreaterThan(0);
    await db.exec(`rollback;`);
    expect(await countOf(db, `pg_locks where locktype = 'advisory' and pid = pg_backend_pid()`)).toBe(0);
  });

  test("two-phase claim RPCs are service_role only and lease blocks concurrent claims", async () => {
    await as(db, A);
    for (const sql of [
      `select * from tv_sign_in_claim_begin('${h(700)}')`,
      `select tv_sign_in_claim_finish('${h(700)}')`,
      `select tv_sign_in_claim_release('${h(700)}')`,
    ]) {
      expect(await ref(sql)).toMatch(/permission denied/);
    }
    await as(db, SERVICE);

    await expireAll();
    await start(700, 701, 70);
    expect(await answer(A, 700, true)).toBe(true);
    // First begin leases the approval; a concurrent begin sees 'pending' instead of double-minting or expiring.
    expect(await claimBegin(h(701))).toEqual({ state: "approved", user_id: A });
    expect(await claimBegin(h(701))).toEqual({ state: "pending", user_id: null });
    // Releasing the lease allows an immediate retry; finishing deletes the row.
    await claimRelease(h(701));
    expect(await claimBegin(h(701))).toEqual({ state: "approved", user_id: A });
    await claimFinish(h(701));
    expect(await claimBegin(h(701))).toEqual({ state: "expired", user_id: null });
  });

  test("handler claim survives transient signInToken failure and succeeds on retry against PGlite", async () => {
    await as(db, SERVICE);
    await expireAll();
    await asOwnerThenService(`delete from tv_sign_in_tries`);

    let failOnce = true;
    let seed = 42;
    const deps: TvSignInDeps = {
      start: (codeHash, pollHash, device, ipHash) =>
        one<string>(db, `tv_sign_in_start('${codeHash}', '${pollHash}', '${device.replace(/'/g, "''")}', '${ipHash}')::text`),
      look: (userId, codeHash) => one<string | null>(db, `tv_sign_in_look('${userId}', '${codeHash}')`),
      answer: (userId, codeHash, approve) => one<boolean>(db, `tv_sign_in_answer('${userId}', '${codeHash}', ${approve})`),
      async claim(pollHash) {
        const row = await claimBegin(pollHash);
        return { state: row?.state ?? "expired", userId: row?.user_id ?? null };
      },
      finishClaim: async (pollHash) => { await claimFinish(pollHash); },
      releaseClaim: async (pollHash) => { await claimRelease(pollHash); },
      userOf: async (t) => (t === "valid-a" ? A : null),
      async signInToken(userId) {
        if (failOnce) {
          failOnce = false;
          throw new Error("auth 503 transient failure");
        }
        return `token-for-${userId}`;
      },
      secret: "TEST_SECRET",
      trustedIpHeader: "x-forwarded-for",
      random: (n) => Uint8Array.from({ length: n }, () => (seed = (seed * 1103515245 + 12345) % 2 ** 31) & 0xff),
      now: Date.now,
    };

    const call = async (body: unknown, headers: Record<string, string> = {}) => {
      const res = await handleTvSignIn(
        new Request("https://project.example.com/functions/v1/tv-sign-in", {
          method: "POST",
          headers: { "x-forwarded-for": "198.51.100.77", ...headers },
          body: JSON.stringify(body),
        }),
        deps,
      );
      return { status: res.status, body: (await res.json()) as Record<string, unknown> };
    };

    const started = await call({ action: "start", device: "Bedroom TV" });
    expect(started.status).toBe(200);
    const { code, poll } = started.body as { code: string; poll: string };
    expect((await call({ action: "answer", code, approve: true }, { authorization: "Bearer valid-a" })).status).toBe(200);

    // Transient error returns 500 and preserves the approval instead of turning it into "expired".
    expect(await call({ action: "claim", poll })).toEqual({ status: 500, body: { error: "unknown" } });
    // Retry succeeds and hands out the token once.
    expect(await call({ action: "claim", poll })).toEqual({ status: 200, body: { state: "approved", tokenHash: `token-for-${A}` } });
    // Subsequent claim sees expired.
    expect(await call({ action: "claim", poll })).toEqual({ status: 200, body: { state: "expired" } });

    // Spoofing leftmost x-forwarded-for cannot bypass the per-IP rate limit (5 live requests).
    await expireAll();
    for (let i = 0; i < 5; i++) {
      const r = await call({ action: "start", device: "TV" }, { "x-forwarded-for": `203.0.113.${i + 1}, 198.51.100.88` });
      expect(r.status).toBe(200);
    }
    const blocked = await call({ action: "start", device: "TV" }, { "x-forwarded-for": "203.0.113.99, 198.51.100.88" });
    expect(blocked).toEqual({ status: 429, body: { error: "rate_limited" } });
  });

  test("callerAddress trusts only the configured proxy header or remoteAddr fallback", () => {
    const req = (headers: Record<string, string>) => new Request("https://example.com", { headers });
    // Without trustedIpHeader, client-supplied proxy headers are ignored in favor of remoteAddr / "unknown".
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1", "fly-client-ip": "2.2.2.2", "x-real-ip": "3.3.3.3", "x-forwarded-for": "4.4.4.4, 5.5.5.5" })),
    ).toBe("unknown");
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1", "x-forwarded-for": "4.4.4.4" }), { remoteAddr: "198.51.100.9" }),
    ).toBe("198.51.100.9");
    // With a configured single-IP header, only that header is trusted (forged sibling headers are ignored).
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1", "x-real-ip": "3.3.3.3" }), { trustedIpHeader: "x-real-ip", remoteAddr: "198.51.100.9" }),
    ).toBe("3.3.3.3");
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1" }), { trustedIpHeader: "CF-Connecting-IP" }),
    ).toBe("1.1.1.1");
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1" }), { trustedIpHeader: "x-real-ip", remoteAddr: "198.51.100.9" }),
    ).toBe("198.51.100.9");
    // With trustedIpHeader="x-forwarded-for", use rightmost non-empty entry.
    expect(
      callerAddress(req({ "cf-connecting-ip": "1.1.1.1", "x-forwarded-for": "spoofed.1, spoofed.2, 198.51.100.42" }), {
        trustedIpHeader: "x-forwarded-for",
      }),
    ).toBe("198.51.100.42");
    expect(
      callerAddress(req({ "x-forwarded-for": "198.51.100.42, " }), { trustedIpHeader: "x-forwarded-for" }),
    ).toBe("198.51.100.42");
    expect(callerAddress(req({}), { trustedIpHeader: "x-forwarded-for" })).toBe("unknown");
  });

  test("hasRequiredAal requires aal2 for accounts with verified MFA factors", () => {
    const makeJwt = (payload: Record<string, unknown>) => {
      const enc = (obj: unknown) => Buffer.from(JSON.stringify(obj)).toString("base64url");
      return `${enc({ alg: "HS256", typ: "JWT" })}.${enc(payload)}.sig`;
    };
    const aal1 = makeJwt({ sub: A, aal: "aal1" });
    const aal2 = makeJwt({ sub: A, aal: "aal2" });
    const noAal = makeJwt({ sub: A });

    expect(jwtAal(aal1)).toBe("aal1");
    expect(jwtAal(aal2)).toBe("aal2");
    expect(jwtAal(noAal)).toBeNull();
    expect(jwtAal("not-a-jwt")).toBeNull();

    expect(hasRequiredAal(aal1, [{ status: "verified" }])).toBe(false);
    expect(hasRequiredAal(noAal, [{ status: "verified" }])).toBe(false);
    expect(hasRequiredAal("malformed", [{ status: "verified" }])).toBe(false);
    expect(hasRequiredAal(aal2, [{ status: "verified" }])).toBe(true);
    expect(hasRequiredAal(aal1, [{ status: "unverified" }])).toBe(true);
    expect(hasRequiredAal(aal1, [])).toBe(true);
    expect(hasRequiredAal(aal1, undefined)).toBe(true);
  });
});
