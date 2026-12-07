import { describe, expect, test } from "bun:test";
import { CODE_ALPHABET, CODE_LENGTH, cleanDevice, handleTvSignIn, normalizeCode, sha256, type TvSignInDeps } from "../supabase/functions/tv-sign-in/handler";
import { normalizeTvCode } from "../src/lib/account/tvSignIn";

type Row = { codeHash: string; pollHash: string; device: string; ipHash: string; answer?: "approved" | "denied"; userId?: string };

function setup(over: Partial<TvSignInDeps> = {}) {
  const rows: Row[] = [];
  const tokens: Record<string, string> = { "token-a": "user-a", "token-b": "user-b" };
  let seed = 7;
  const deps: TvSignInDeps = {
    async start(codeHash, pollHash, device, ipHash) {
      if (rows.some((r) => r.codeHash === codeHash)) throw new Error('duplicate key value violates unique constraint "tv_sign_in_code_hash_key"');
      if (rows.filter((r) => r.ipHash === ipHash).length >= 5) throw new Error("rate_limited");
      rows.push({ codeHash, pollHash, device, ipHash });
      return "2026-11-07T12:05:00Z";
    },
    look: async (_u, codeHash) => rows.find((r) => r.codeHash === codeHash && !r.answer)?.device ?? null,
    async answer(userId, codeHash, approve) {
      const r = rows.find((x) => x.codeHash === codeHash && !x.answer);
      if (!r) return false;
      r.answer = approve ? "approved" : "denied";
      if (approve) r.userId = userId;
      return true;
    },
    async claim(pollHash) {
      const i = rows.findIndex((r) => r.pollHash === pollHash);
      if (i < 0) return { state: "expired", userId: null };
      const r = rows[i];
      if (!r.answer) return { state: "pending", userId: null };
      rows.splice(i, 1);
      return { state: r.answer, userId: r.userId ?? null };
    },
    userOf: async (t) => tokens[t] ?? null,
    signInToken: async (userId) => `hashed-for-${userId}`,
    secret: "SECRET",
    trustedIpHeader: "x-forwarded-for",
    now: () => Date.parse("2026-11-07T12:00:00Z"),
    random: (n) => Uint8Array.from({ length: n }, () => (seed = (seed * 1103515245 + 12345) % 2 ** 31) & 0xff),
    ...over,
  };
  const call = async (
    body: unknown,
    opts: { token?: string; ip?: string; headers?: Record<string, string>; method?: string; raw?: string | ReadableStream<Uint8Array> } = {},
  ) => {
    const res = await handleTvSignIn(new Request("https://project.example.com/functions/v1/tv-sign-in", {
      method: opts.method ?? "POST",
      headers: {
        ...(opts.token && { authorization: `Bearer ${opts.token}` }),
        "x-forwarded-for": opts.ip ?? "10.0.0.1, 203.0.113.5",
        ...opts.headers,
      },
      body: opts.method === "OPTIONS" ? undefined : (opts.raw ?? JSON.stringify(body)),
    }), deps);
    return { status: res.status, body: res.status === 204 ? null : ((await res.json()) as Record<string, unknown>), headers: res.headers };
  };
  return { rows, call, deps };
}

describe("tv-sign-in", () => {
  test("start → look → approve/deny → claim: hashes secrets and delivers token once", async () => {
    const { rows, call } = setup();
    const started = await call({ action: "start", device: "Living room TV" });
    expect(started.status).toBe(200);
    const { code, poll } = started.body as { code: string; poll: string };
    expect(code).toHaveLength(CODE_LENGTH);
    expect(started.body?.expiresIn).toBe(300);
    expect([...code].every((c) => CODE_ALPHABET.includes(c))).toBe(true);
    expect([rows[0].codeHash, rows[0].pollHash]).toEqual([await sha256(code), await sha256(poll)]);
    expect(JSON.stringify(rows)).not.toContain(code);
    expect(JSON.stringify(rows)).not.toContain("203.0.113.5");

    expect((await call({ action: "claim", poll })).body).toEqual({ state: "pending" });
    const typed = `${code.slice(0, 4).toLowerCase()}- ${code.slice(4)}`;
    expect((await call({ action: "look", code: typed }, { token: "token-a" })).body).toEqual({ device: "Living room TV" });
    expect((await call({ action: "answer", code: typed, approve: true }, { token: "token-a" })).body).toEqual({ ok: true });
    expect((await call({ action: "claim", poll })).body).toEqual({ state: "approved", tokenHash: "hashed-for-user-a" });
    expect((await call({ action: "claim", poll })).body).toEqual({ state: "expired" });

    const d = (await call({ action: "start", device: "TV" })).body as { code: string; poll: string };
    expect((await call({ action: "answer", code: d.code, approve: false }, { token: "token-b" })).status).toBe(200);
    expect((await call({ action: "claim", poll: d.poll })).body).toEqual({ state: "denied" });
  });

  test("auth, invalid/answered codes, malformed payloads, and CORS headers", async () => {
    const { call } = setup();
    const { code } = (await call({ action: "start", device: "TV" })).body as { code: string };
    expect(await call({ action: "look", code })).toMatchObject({ status: 401, body: { error: "signed_out" } });
    expect(await call({ action: "answer", code, approve: true }, { token: "made-up" })).toMatchObject({ status: 401, body: { error: "signed_out" } });

    const other = code.replace(/^./, (c) => (c === "A" ? "B" : "A"));
    expect(await call({ action: "look", code: other }, { token: "token-a" })).toMatchObject({ status: 404, body: { error: "invalid_code" } });
    expect((await call({ action: "look", code: "SHORT" }, { token: "token-a" })).status).toBe(404);
    expect((await call({ action: "look", code: "OOOOIIII" }, { token: "token-a" })).status).toBe(404);
    await call({ action: "answer", code, approve: true }, { token: "token-a" });
    expect((await call({ action: "answer", code, approve: true }, { token: "token-b" })).status).toBe(404);

    for (const req of [
      [null, { raw: "{" }], [null, { raw: "[1]" }], [{ action: "start", device: "x".repeat(3000) }],
      [{ action: "nope" }], [{ action: "start" }], [{ action: "start", device: " \n\t " }],
      [{ action: "claim", poll: "short" }], [{ action: "answer", code, approve: "yes" }, { token: "token-a" }],
    ] as [unknown, Parameters<typeof call>[1]?][]) expect((await call(req[0], req[1])).status).toBe(400);
    expect((await call(null, { method: "GET", raw: undefined as unknown as string })).status).toBe(405);

    const pre = await call(null, { method: "OPTIONS" });
    expect(pre.status).toBe(204);
    expect(pre.headers.get("access-control-allow-headers")).toContain("authorization");
    expect((await call({ action: "nope" })).headers.get("access-control-allow-origin")).toBe("*");
  });

  test("rate limits, collision retry, server errors, device cleaning, and code normalization", async () => {
    const { call } = setup();
    for (let i = 0; i < 5; i++) expect((await call({ action: "start", device: "TV" }, { ip: "198.51.100.9" })).status).toBe(200);
    expect(await call({ action: "start", device: "TV" }, { ip: "198.51.100.9" })).toMatchObject({ status: 429, body: { error: "rate_limited" } });
    expect((await call({ action: "start", device: "TV" }, { ip: "198.51.100.10" })).status).toBe(200);

    const tired = setup({ look: () => Promise.reject(new Error("rate_limited")), answer: () => Promise.reject(new Error("rate_limited")) });
    for (const action of ["look", "answer"]) {
      expect(await tired.call({ action, code: "AAAAAAAA", approve: true }, { token: "token-a" })).toMatchObject({ status: 429, body: { error: "rate_limited" } });
    }

    let codes = 0;
    const fixed = setup({ random: (len) => new Uint8Array(len).fill(len === 32 ? 9 : codes++ < 2 ? 0 : 1) });
    expect(((await fixed.call({ action: "start", device: "TV" })).body as { code: string }).code).toBe("AAAAAAAA");
    expect(((await fixed.call({ action: "start", device: "TV" })).body as { code: string }).code).toBe("BBBBBBBB");
    const stuck = setup({ random: (len) => new Uint8Array(len) });
    await stuck.call({ action: "start", device: "TV" });
    expect(await stuck.call({ action: "start", device: "TV" })).toMatchObject({ status: 500, body: { error: "unknown" } });

    const broken = setup({ look: async () => Promise.reject(new Error("connection refused")) });
    const { code } = (await broken.call({ action: "start", device: "TV" })).body as { code: string };
    expect(await broken.call({ action: "look", code }, { token: "token-a" })).toMatchObject({ status: 500, body: { error: "unknown" } });

    const gone = setup({ signInToken: async () => null });
    const s = (await gone.call({ action: "start", device: "TV" })).body as { code: string; poll: string };
    await gone.call({ action: "answer", code: s.code, approve: true }, { token: "token-a" });
    expect((await gone.call({ action: "claim", poll: s.poll })).body).toEqual({ state: "expired" });

    expect(cleanDevice("  Living\nroom\u0007 TV  ")).toBe("Living room TV");
    expect(cleanDevice("x".repeat(60))).toHaveLength(40);
    expect([cleanDevice(42), cleanDevice("\u0000")]).toEqual([null, null]);
    for (const typed of ["abcd-efgh", " ABCD EFGH ", "ab.cd/ef gh", "ÄBCD-EFGH"]) expect(normalizeTvCode(typed)).toBe(normalizeCode(typed));
  });

  test("ignores forged IP headers when unconfigured and stream-caps request bodies at 2048 bytes", async () => {
    // 1. Without trustedIpHeader, forged cf-connecting-ip cannot bypass per-IP cap (uses remoteAddr).
    const direct = setup({ trustedIpHeader: undefined, remoteAddr: "198.51.100.55" });
    for (let i = 0; i < 5; i++) {
      const r = await direct.call({ action: "start", device: "TV" }, { headers: { "cf-connecting-ip": `203.0.113.${i + 1}` } });
      expect(r.status).toBe(200);
    }
    expect(
      await direct.call({ action: "start", device: "TV" }, { headers: { "cf-connecting-ip": "203.0.113.99" } }),
    ).toMatchObject({ status: 429, body: { error: "rate_limited" } });

    // 2. Oversized streamed body without Content-Length aborts immediately past 2048 bytes.
    let pulledChunks = 0;
    const hugeStream = new ReadableStream<Uint8Array>({
      pull(controller) {
        pulledChunks++;
        if (pulledChunks > 100) {
          controller.close();
          return;
        }
        controller.enqueue(new Uint8Array(512).fill(0x61));
      },
    });
    const streamRes = await direct.call(null, { raw: hugeStream });
    expect(streamRes).toMatchObject({ status: 400, body: { error: "bad_request" } });
    expect(pulledChunks).toBeLessThanOrEqual(6);

    // 3. Multi-byte UTF-8 body > 2048 bytes (even with < 2048 UTF-16 code units) is rejected with 400.
    const multiByte = JSON.stringify({ action: "start", device: "あ".repeat(900) });
    expect(multiByte.length).toBeLessThan(2048);
    expect(new TextEncoder().encode(multiByte).byteLength).toBeGreaterThan(2048);
    expect((await direct.call(null, { raw: multiByte })).status).toBe(400);

    // 4. Oversized Content-Length header is rejected before reading.
    let clPulled = 0;
    const clStream = new ReadableStream<Uint8Array>({
      pull(controller) {
        clPulled++;
        controller.enqueue(new Uint8Array(16).fill(0x7b));
        controller.close();
      },
    });
    const clRes = await direct.call(null, { raw: clStream, headers: { "content-length": "999999" } });
    expect(clRes).toMatchObject({ status: 400, body: { error: "bad_request" } });
    expect(clPulled).toBe(0);
  });
});
