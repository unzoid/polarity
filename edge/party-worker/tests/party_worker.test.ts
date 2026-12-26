import { describe, expect, test } from "bun:test";
import {
  b64urlEncode,
  clearJwksCache,
  mintGuestToken,
  verifyGuestToken,
  verifySupabaseJwt,
  type JwkEntry,
} from "../src/auth";
import partyWorker, { type Env } from "../src/index";
import {
  ANCHOR_WIRE_LEN,
  MAX_ANCHOR_POS_S,
  MAX_PLAYBACK_RATE,
  MIN_PLAYBACK_RATE,
  NTP_WIRE_LEN,
  U64_MAX,
  decodeNtpPacket,
  decodeTimelineAnchor,
  encodeNtpPacket,
  encodeTimelineAnchor,
  mediaIdHash,
  type TimelineAnchor,
} from "../src/protocol";
import { EMPTY_GRACE_MS, PEER_TIMEOUT_MS, PROBE_GRACE_MS, PartyRoomCore, PartyRoomDO, type PeerAttachment, type RoomContext, type RoomSocket } from "../src/room";

class MockSocket implements RoomSocket {
  sent: Array<string | Uint8Array> = [];
  closed: { code?: number; reason?: string } | null = null;
  accepted = false;
  serializeCount = 0;
  throwOnUnacceptedClose = false;
  private att: PeerAttachment | null = null;

  send(data: string | ArrayBuffer | Uint8Array): void {
    this.sent.push(typeof data === "string" ? data : data instanceof Uint8Array ? new Uint8Array(data) : new Uint8Array(data));
  }
  close(code?: number, reason?: string): void {
    if (this.throwOnUnacceptedClose && !this.accepted) {
      throw new Error("Cannot call close() on an unaccepted WebSocket");
    }
    this.closed = { code, reason };
  }
  serializeAttachment(att: PeerAttachment): void {
    this.serializeCount++;
    this.att = structuredClone(att);
  }
  deserializeAttachment(): PeerAttachment | null {
    return this.att ? structuredClone(this.att) : null;
  }
}

function mockRoomContext(): {
  ctx: RoomContext;
  sockets: Set<MockSocket>;
  kv: Map<string, unknown>;
  putCalls: Array<{ key: string; value: unknown }>;
} {
  const kv = new Map<string, unknown>();
  const sockets = new Set<MockSocket>();
  const socketTags = new Map<MockSocket, Set<string>>();
  const putCalls: Array<{ key: string; value: unknown }> = [];
  const ctx: RoomContext = {
    storage: {
      async get<T>(k: string) { return kv.get(k) as T | undefined; },
      async put<T>(k: string, v: T) {
        putCalls.push({ key: k, value: v });
        kv.set(k, v);
      },
      async setAlarm(at: number) { kv.set("alarm", at); },
      async delete(k: string) { return kv.delete(k); },
    },
    acceptWebSocket(ws: RoomSocket, tags: string[] = []) {
      const m = ws as MockSocket;
      m.accepted = true;
      sockets.add(m);
      socketTags.set(m, new Set(tags));
    },
    getWebSockets(tag?: string) {
      if (!tag) return [...sockets];
      return [...sockets].filter((ws) => socketTags.get(ws)?.has(tag));
    },
  };
  return { ctx, sockets, kv, putCalls };
}

describe("Polarity Edge Watch-Party Worker (DO Hibernation + 48B Timeline-Anchor)", () => {
  test("48-byte binary TimelineAnchor roundtrip & mediaIdHash match Rust crate", () => {
    const anchor: TimelineAnchor = {
      playing: true,
      bufferingHold: false,
      rate: 1.0,
      anchorPosS: 123.456,
      anchorWallMs: 1_765_000_000_000,
      epoch: 7n,
      mediaHash: mediaIdHash("tt0944947:1:1"),
      seq: 42n,
    };
    const wire = encodeTimelineAnchor(anchor);
    expect(wire.byteLength).toBe(ANCHOR_WIRE_LEN);
    expect(decodeTimelineAnchor(wire)).toEqual(anchor);
    expect(decodeTimelineAnchor(wire.slice(0, 47))).toBeNull();
  });

  test("stateless guest tokens allow account-free watch-party join and reject tampering", async () => {
    const secret = "test-ephemeral-secret-for-unit-test";
    const { token, identity } = await mintGuestToken("Alex", secret);
    expect(identity.isGuest).toBe(true);
    expect(identity.name).toBe("Alex");

    const ok = await verifyGuestToken(token, secret);
    expect(ok).toEqual(identity);

    // Flip a non-padding character of the base64url HMAC-SHA256 signature (last char has 2 ignored trailing padding bits).
    const tampered = token.slice(0, -2) + (token.at(-2) === "A" ? "B" : "A") + token.slice(-1);
    expect(await verifyGuestToken(tampered, secret)).toBeNull();
    expect(await verifyGuestToken(token, "wrong-secret")).toBeNull();
  });

  test("PartyRoomCore handles NTP ping, LWW TimelineAnchor fan-out, guest permissions, and host handover", async () => {
    let clock = 1_765_000_000_000;
    const { ctx, sockets } = mockRoomContext();
    const room = new PartyRoomCore(ctx, () => clock);

    const host = new MockSocket();
    const guest = new MockSocket();
    expect(await room.attachPeer(host, { id: "u-host", name: "Host", isGuest: false })).toBe(true);
    expect(await room.attachPeer(guest, { id: "g-1", name: "Guest", isGuest: true })).toBe(true);

    // 1. NTP 4-timestamp ping replies ONLY to sender with server t2/t3.
    const beforeHost = host.sent.length;
    const beforeGuest = guest.sent.length;
    clock += 50;
    await room.onMessage(guest, encodeNtpPacket(1234.5, 0, 0));
    expect(host.sent.length).toBe(beforeHost);
    expect(guest.sent.length).toBe(beforeGuest + 1);
    const ntpReply = decodeNtpPacket(guest.sent.at(-1) as Uint8Array)!;
    expect((guest.sent.at(-1) as Uint8Array).byteLength).toBe(NTP_WIRE_LEN);
    expect(ntpReply.t1).toBe(1234.5);
    expect(ntpReply.t2).toBe(clock);

    // 2. Host-only control rejects guest anchor updates; host update broadcasts to both.
    const guestAttempt = encodeTimelineAnchor({
      playing: true, bufferingHold: false, rate: 1, anchorPosS: 99, anchorWallMs: 0, epoch: 1n, mediaHash: 1n, seq: 1n,
    });
    await room.onMessage(guest, guestAttempt);
    expect(host.sent.length).toBe(beforeHost);

    clock += 200;
    const hostAnchor = encodeTimelineAnchor({
      playing: true, bufferingHold: false, rate: 1, anchorPosS: 42.5, anchorWallMs: 0, epoch: 1n, mediaHash: 7n, seq: 1n,
    });
    await room.onMessage(host, hostAnchor);
    const received = decodeTimelineAnchor(guest.sent.at(-1) as Uint8Array)!;
    expect(received.anchorPosS).toBe(42.5);
    expect(received.anchorWallMs).toBe(clock); // stamped by authoritative edge server clock

    // 3. Stale epoch is ignored (LWW protection).
    const staleCount = guest.sent.length;
    await room.onMessage(host, hostAnchor);
    expect(guest.sent.length).toBe(staleCount);

    // 4. Host disconnect promotes guest cleanly.
    sockets.delete(host);
    await room.onClose(host);
    expect(guest.deserializeAttachment()?.isHost).toBe(true);
  });

  test("non-Latin-1 CJK/emoji display names and CR/LF control chars survive WS join without 500 (S16 #3)", async () => {
    const secret = "test-unicode-guest-secret";
    let capturedRequest: Request | null = null;
    const { ctx } = mockRoomContext();
    const roomDo = new PartyRoomDO(ctx);

    const env: Env = {
      GUEST_TOKEN_SECRET: secret,
      PARTY_ROOMS: {
        idFromName: (name: string) => name,
        get: () => ({
          fetch: async (req: Request) => {
            capturedRequest = req;
            return new Response("forwarded", { status: 200 });
          },
        }),
      },
    };

    // 1. Guest token with CJK + emoji + CR/LF control characters
    const tokenRes = await partyWorker.fetch(
      new Request("https://party.example.test/guest-token", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name: "太郎 🍿\r\nInjected" }),
      }),
      env,
    );
    expect(tokenRes.status).toBe(200);
    const { token, identity } = (await tokenRes.json()) as { token: string; identity: { id: string; name: string } };
    expect(identity.name).toBe("太郎 🍿 Injected");

    // 2. Worker forwards percent-encoded header without ByteString TypeError
    const joinRes = await partyWorker.fetch(
      new Request("https://party.example.test/room/ABC123/ws", {
        headers: {
          Upgrade: "WebSocket",
          Authorization: `Bearer ${token}`,
        },
      }),
      env,
    );
    expect(joinRes.status).toBe(200);
    expect(capturedRequest).not.toBeNull();
    const encodedHeader = capturedRequest!.headers.get("X-Polar-Peer-Name")!;
    expect(encodedHeader).toBe(encodeURIComponent("太郎 🍿 Injected"));

    // 3. PartyRoomDO.fetch decodes percent-encoded CJK/emoji name cleanly and accepts case-insensitive Upgrade
    const serverSockets: MockSocket[] = [];
    const origPair = (globalThis as Record<string, unknown>).WebSocketPair;
    const origResponse = globalThis.Response;
    (globalThis as Record<string, unknown>).WebSocketPair = class {
      0 = {} as WebSocket;
      1: MockSocket;
      constructor() {
        const s = new MockSocket();
        s.throwOnUnacceptedClose = true;
        serverSockets.push(s);
        this[1] = s;
      }
    };
    // Bun's standard Response rejects status 101; shim 101 in test just like Cloudflare Workers runtime.
    const PatchedResponse = class extends origResponse {
      readonly statusCodeOverride?: number;
      constructor(body?: BodyInit | null, init?: ResponseInit & { webSocket?: unknown }) {
        if (init?.status === 101) {
          super(null, { ...init, status: 200 });
          Object.defineProperty(this, "status", { value: 101 });
        } else {
          super(body, init);
        }
      }
    };
    (globalThis as Record<string, unknown>).Response = PatchedResponse;
    try {
      const doRes = await roomDo.fetch(capturedRequest!);
      expect(doRes.status).toBe(101);
      expect(serverSockets[0].deserializeAttachment()?.name).toBe("太郎 🍿 Injected");

      // Malformed percent-encoding falls back gracefully instead of throwing
      const badEncodedReq = new Request("https://party.example.test/room/ABC123/ws", {
        headers: {
          Upgrade: "WebSocket",
          "X-Polar-Peer-Id": "u-malformed",
          "X-Polar-Peer-Name": "%E0%A4%A",
        },
      });
      const fallbackRes = await roomDo.fetch(badEncodedReq);
      expect(fallbackRes.status).toBe(101);
      expect(serverSockets[1].deserializeAttachment()?.name).toBe("%E0%A4%A");
    } finally {
      (globalThis as Record<string, unknown>).WebSocketPair = origPair;
      (globalThis as Record<string, unknown>).Response = origResponse;
    }

    // 4. verifySupabaseJwt also strips CR/LF/control chars and supports CJK/emoji
    clearJwksCache();
    const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
    const jwk = { ...(await crypto.subtle.exportKey("jwk", pair.publicKey)), kid: "u-1", alg: "ES256" } as JwkEntry;
    const te = new TextEncoder();
    const h = b64urlEncode(te.encode(JSON.stringify({ alg: "ES256", kid: "u-1" })));
    const p = b64urlEncode(te.encode(JSON.stringify({ sub: "supa-1", user_name: "花子 🎬\r\nBad", exp: 2_000_000_000 })));
    const sig = new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, pair.privateKey, te.encode(`${h}.${p}`)));
    const supaJwt = `${h}.${p}.${b64urlEncode(sig)}`;
    const verified = await verifySupabaseJwt(supaJwt, "https://auth.example.test/jwks", {
      fetchFn: (async () => Response.json({ keys: [jwk] })) as typeof fetch,
      nowSec: 1_900_000_000,
    });
    expect(verified).toEqual({ id: "supa-1", name: "花子 🎬 Bad", isGuest: false });
  });

  test("ensureLoaded serializes concurrent hibernation wakeups and recovers after transient storage error (S16 #4)", async () => {
    const { ctx, kv, sockets } = mockRoomContext();
    const savedAnchor: TimelineAnchor = {
      playing: true,
      bufferingHold: false,
      rate: 1.0,
      anchorPosS: 30,
      anchorWallMs: 1_765_000_000_000,
      epoch: 1n,
      mediaHash: 99n,
      seq: 1n,
    };
    kv.set("anchor", encodeTimelineAnchor(savedAnchor));
    kv.set("control", "everyone");

    // Pre-attach host & guest as if restored from DO hibernation.
    const host = new MockSocket();
    host.serializeAttachment({ id: "u-host", name: "Host", isGuest: false, isHost: true, buffering: false });
    const guest = new MockSocket();
    guest.serializeAttachment({ id: "g-1", name: "Guest", isGuest: true, isHost: false, buffering: false });
    ctx.acceptWebSocket(host, ["u-host"]);
    ctx.acceptWebSocket(guest, ["g-1"]);

    // Delay first storage.get() to expose concurrent wakeup race; also fail the very first attempt.
    let failFirst = true;
    let releaseLoad!: () => void;
    const loadGate = new Promise<void>((r) => {
      releaseLoad = r;
    });
    const origGet = ctx.storage.get.bind(ctx.storage);
    ctx.storage.get = async <T>(key: string): Promise<T | undefined> => {
      if (failFirst) {
        failFirst = false;
        throw new Error("transient storage failure");
      }
      await loadGate;
      return origGet<T>(key);
    };

    const room = new PartyRoomCore(ctx, () => 1_765_000_010_000);

    // First call hits transient error -> loadPromise must reset to null so later calls retry.
    await expect(room.onMessage(guest, encodeNtpPacket(1, 0, 0))).rejects.toThrow("transient storage failure");

    // Now launch two concurrent calls after wakeup: guest sends anchor update (only allowed if control==="everyone"),
    // and newcomer joins (should receive the persisted anchor).
    const newcomer = new MockSocket();
    const guestNextAnchor = encodeTimelineAnchor({
      ...savedAnchor,
      anchorPosS: 55,
      seq: 2n,
    });
    const p1 = room.onMessage(guest, guestNextAnchor);
    const p2 = room.attachPeer(newcomer, { id: "g-2", name: "Newcomer", isGuest: true });
    releaseLoad();
    await Promise.all([p1, p2]);

    // Because both calls awaited loadPromise, guest's anchor update was permitted under control="everyone"!
    const hostAnchors = host.sent.filter((m): m is Uint8Array => m instanceof Uint8Array && m.byteLength === ANCHOR_WIRE_LEN);
    expect(hostAnchors.length).toBe(1);
    expect(decodeTimelineAnchor(hostAnchors[0])?.anchorPosS).toBe(55);
    expect(sockets.size).toBe(3);
  });

  test("onClose retains control through grace, omits departed ghost from roster, and webSocketClose reciprocates close (S16 #10)", async () => {
    const { ctx, kv, sockets } = mockRoomContext();
    const roomDo = new PartyRoomDO(ctx);
    const room = (roomDo as unknown as { core: PartyRoomCore }).core;

    const host = new MockSocket();
    const guest = new MockSocket();
    await room.attachPeer(host, { id: "u-host", name: "Host", isGuest: false });
    await room.attachPeer(guest, { id: "g-1", name: "Guest", isGuest: true });

    // Host switches control to "everyone"
    await room.onMessage(host, JSON.stringify({ type: "rules", control: "everyone" }));
    expect(kv.get("control")).toBe("everyone");

    // Simulate Cloudflare DO webSocketClose where `guest` is STILL in ctx.getWebSockets() when callback fires!
    const guestSentBefore = guest.sent.length;
    await roomDo.webSocketClose(guest, 1000, "client_left");
    expect(guest.closed).toEqual({ code: 1000, reason: "client_left" });
    // Departing socket must NOT receive the departure roster, and host's roster must NOT list ghost peer!
    expect(guest.sent.length).toBe(guestSentBefore);
    const lastRoster = JSON.parse(host.sent.at(-1) as string) as { control: string; members: Array<{ id: string }> };
    expect(lastRoster.members.map((m) => m.id)).toEqual(["u-host"]);

    // Closing the final socket starts the grace period.
    sockets.delete(guest);
    await roomDo.webSocketClose(host, 1000, "host_left");
    sockets.delete(host);
    expect(kv.get("control")).toBe("everyone");
    const expired = new PartyRoomCore(ctx, () => Date.now() + EMPTY_GRACE_MS + 1);
    await expired.alarm();
    expect(kv.has("control")).toBe(false);
    expect(kv.has("anchor")).toBe(false);

    // Next peer joining sees default control="host"
    const nextPeer = new MockSocket();
    await expired.attachPeer(nextPeer, { id: "u-next", name: "Next", isGuest: false });
    const nextRoster = JSON.parse(nextPeer.sent.at(-1) as string) as { control: string; members: Array<{ id: string }> };
    expect(nextRoster.control).toBe("host");
  });

  test("PartyRoomDO handles case-insensitive Upgrade and returns 429 on full room without allocating/closing WebSocketPair (S16 #11)", async () => {
    const { ctx } = mockRoomContext();
    const roomDo = new PartyRoomDO(ctx);
    const core = (roomDo as unknown as { core: PartyRoomCore }).core;

    for (let i = 0; i < 24; i++) {
      expect(await core.attachPeer(new MockSocket(), { id: `p-${i}`, name: `Peer ${i}`, isGuest: true })).toBe(true);
    }

    let pairAllocated = false;
    const origPair = (globalThis as Record<string, unknown>).WebSocketPair;
    (globalThis as Record<string, unknown>).WebSocketPair = class {
      constructor() {
        pairAllocated = true;
      }
    };
    try {
      const fullRes = await roomDo.fetch(
        new Request("https://party.example.test/room/FULL99/ws", {
          headers: {
            Upgrade: "WebSocket",
            "X-Polar-Peer-Id": "p-25",
            "X-Polar-Peer-Name": "Overflow",
          },
        }),
      );
      expect(fullRes.status).toBe(429);
      expect(pairAllocated).toBe(false);
    } finally {
      (globalThis as Record<string, unknown>).WebSocketPair = origPair;
    }

    // Direct attachPeer when full also returns false without calling ws.close() on unaccepted socket
    const unaccepted = new MockSocket();
    unaccepted.throwOnUnacceptedClose = true;
    expect(await core.attachPeer(unaccepted, { id: "p-26", name: "Overflow2", isGuest: true })).toBe(false);
    expect(unaccepted.closed).toBeNull();
  });

  test("host brief reconnect preserves host privileges and deduplicates roster (S16 #12)", async () => {
    const { ctx, sockets } = mockRoomContext();
    const room = new PartyRoomCore(ctx, () => 1_765_000_000_000);

    const host1 = new MockSocket();
    const guest = new MockSocket();
    await room.attachPeer(host1, { id: "u-host", name: "Host", isGuest: false });
    await room.attachPeer(guest, { id: "g-1", name: "Guest", isGuest: true });

    // Host reconnects on host2 BEFORE host1's close event fires!
    const host2 = new MockSocket();
    expect(await room.attachPeer(host2, { id: "u-host", name: "Host", isGuest: false })).toBe(true);

    expect(host2.deserializeAttachment()?.isHost).toBe(true);
    expect(host1.closed).toEqual({ code: 4000, reason: "replaced" });

    // Roster broadcast must contain u-host exactly once (as host) and g-1 as non-host
    const roster = JSON.parse(guest.sent.at(-1) as string) as { members: Array<{ id: string; isHost: boolean }> };
    expect(roster.members).toEqual([
      { id: "g-1", name: "Guest", isGuest: true, isHost: false, buffering: false },
      { id: "u-host", name: "Host", isGuest: false, isHost: true, buffering: false },
    ]);

    // When stale host1 finally fires onClose, host2 retains host and guest is NOT promoted
    sockets.delete(host1);
    await room.onClose(host1);
    expect(host2.deserializeAttachment()?.isHost).toBe(true);
    expect(guest.deserializeAttachment()?.isHost).toBe(false);
  });

  test("no-op rules/buffering skip writes, >2 KiB frames drop, per-socket rate limit throttles, and /guest-token validates JSON (S16 #13)", async () => {
    let clock = 1_765_000_000_000;
    const { ctx, putCalls } = mockRoomContext();
    const room = new PartyRoomCore(ctx, () => clock);

    const host = new MockSocket();
    await room.attachPeer(host, { id: "u-host", name: "Host", isGuest: false });

    // 1. No-op rules ("host" -> "host") skips storage.put and roster broadcast
    const sentAfterJoin = host.sent.length;
    const putsBefore = putCalls.length;
    await room.onMessage(host, JSON.stringify({ type: "rules", control: "host" }));
    expect(putCalls.length).toBe(putsBefore);
    expect(host.sent.length).toBe(sentAfterJoin);

    // 2. No-op buffering (false -> false) skips serializeAttachment and roster broadcast
    const serBefore = host.serializeCount;
    await room.onMessage(host, JSON.stringify({ type: "buffering", buffering: false }));
    expect(host.serializeCount).toBe(serBefore);
    expect(host.sent.length).toBe(sentAfterJoin);

    // 3. Oversized text frame (> 2048 bytes) is ignored before JSON.parse
    const hugeMsg = JSON.stringify({ type: "chat", text: "x".repeat(2500) });
    await room.onMessage(host, hugeMsg);
    expect(host.sent.length).toBe(sentAfterJoin);

    // 4. Per-socket rate limit caps burst at 20 messages and refills over time
    clock += 10_000; // ensure full burst bucket
    const beforeBurst = host.sent.length;
    for (let i = 0; i < 25; i++) {
      await room.onMessage(host, JSON.stringify({ type: "chat", text: `msg-${i}` }));
    }
    expect(host.sent.length - beforeBurst).toBe(20);

    // Advance clock 1 second -> tokens refill -> new message goes through
    clock += 1000;
    await room.onMessage(host, JSON.stringify({ type: "chat", text: "after-refill" }));
    expect(host.sent.length - beforeBurst).toBe(21);

    // 5. /guest-token returns 400 (never 500) on null, non-object, invalid JSON, or non-string name
    const env: Env = {
      GUEST_TOKEN_SECRET: "secret",
      PARTY_ROOMS: { idFromName: (n) => n, get: () => ({ fetch: async () => new Response() }) },
    };
    for (const badBody of ["null", "123", "[]", JSON.stringify({ name: 42 }), JSON.stringify({ name: null }), "{broken"]) {
      const res = await partyWorker.fetch(
        new Request("https://party.example.test/guest-token", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: badBody,
        }),
        env,
      );
      expect(res.status).toBe(400);
    }
  });

  test("party verifySupabaseJwt refreshes cached JWKS once on kid miss with 30s cooldown (S16 #14)", async () => {
    clearJwksCache();
    const te = new TextEncoder();
    const mkKey = async (kid: string) => {
      const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
      const jwk = { ...(await crypto.subtle.exportKey("jwk", pair.publicKey)), kid, alg: "ES256" } as JwkEntry;
      const sign = async (exp: number) => {
        const h = b64urlEncode(te.encode(JSON.stringify({ alg: "ES256", kid })));
        const p = b64urlEncode(te.encode(JSON.stringify({ sub: "user-rot", user_name: "RotUser", exp })));
        const sig = new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, pair.privateKey, te.encode(`${h}.${p}`)));
        return `${h}.${p}.${b64urlEncode(sig)}`;
      };
      return { jwk, sign };
    };

    const k1 = await mkKey("party-k1");
    const k2 = await mkKey("party-k2");
    const k3 = await mkKey("party-k3");
    let keys: JwkEntry[] = [k1.jwk];
    let fetches = 0;
    const fetchFn = (async () => {
      fetches++;
      return Response.json({ keys });
    }) as typeof fetch;

    let nowSec = 1_765_000_000;
    const url = "https://auth.example.test/party-jwks.json";

    expect(await verifySupabaseJwt(await k1.sign(nowSec + 600), url, { fetchFn, nowSec })).not.toBeNull();
    expect(fetches).toBe(1);

    // Key rotates to k2 -> single cache bypass succeeds
    keys = [k1.jwk, k2.jwk];
    expect(await verifySupabaseJwt(await k2.sign(nowSec + 600), url, { fetchFn, nowSec })).not.toBeNull();
    expect(fetches).toBe(2);

    // Key rotates to k3 within 30s -> rate-limited, no extra fetch
    nowSec += 10;
    keys = [k2.jwk, k3.jwk];
    expect(await verifySupabaseJwt(await k3.sign(nowSec + 600), url, { fetchFn, nowSec })).toBeNull();
    expect(fetches).toBe(2);

    // After 30s -> refresh allowed, k3 verifies
    nowSec += 25;
    expect(await verifySupabaseJwt(await k3.sign(nowSec + 600), url, { fetchFn, nowSec })).not.toBeNull();
    expect(fetches).toBe(3);
  });

  test("authoritative (epoch, seq) minting blocks u64::MAX bricking and enforces rate/position bounds (WEB-2)", async () => {
    let clock = 1_765_000_000_000;
    const { ctx } = mockRoomContext();
    const room = new PartyRoomCore(ctx, () => clock);

    const host = new MockSocket();
    const guest = new MockSocket();
    await room.attachPeer(host, { id: "u-host", name: "Host", isGuest: false });
    await room.attachPeer(guest, { id: "g-1", name: "Guest", isGuest: true });
    await room.onMessage(host, JSON.stringify({ type: "rules", control: "everyone" }));

    // 1. Out-of-bounds rate (<0.25 or >4.0) and anchorPosS (> 7 days) are rejected at decode and in room.
    for (const bad of [
      { rate: MIN_PLAYBACK_RATE - 0.05, anchorPosS: 10 },
      { rate: MAX_PLAYBACK_RATE + 0.5, anchorPosS: 10 },
      { rate: 1.0, anchorPosS: MAX_ANCHOR_POS_S + 1 },
      { rate: 1.0, anchorPosS: Number.MAX_VALUE },
    ]) {
      const wire = encodeTimelineAnchor({
        playing: true,
        bufferingHold: false,
        rate: bad.rate,
        anchorPosS: bad.anchorPosS,
        anchorWallMs: clock,
        epoch: 1n,
        mediaHash: 1n,
        seq: 1n,
      });
      expect(decodeTimelineAnchor(wire)).toBeNull();
      const before = host.sent.length;
      await room.onMessage(guest, wire);
      expect(host.sent.length).toBe(before);
    }

    // 2. Malicious guest sending (u64::MAX, u64::MAX) on first anchor cannot brick the room:
    //    server clamps initial revision to (1, 1).
    await room.onMessage(
      guest,
      encodeTimelineAnchor({
        playing: true,
        bufferingHold: false,
        rate: 1.0,
        anchorPosS: 12,
        anchorWallMs: 0,
        epoch: U64_MAX,
        mediaHash: 7n,
        seq: U64_MAX,
      }),
    );
    const first = decodeTimelineAnchor(host.sent.at(-1) as Uint8Array)!;
    expect(first.epoch).toBe(1n);
    expect(first.seq).toBe(1n);

    // 3. Subsequent legitimate update (1, 2) from host succeeds cleanly.
    clock += 100;
    await room.onMessage(
      host,
      encodeTimelineAnchor({
        playing: true,
        bufferingHold: false,
        rate: 1.5,
        anchorPosS: 25,
        anchorWallMs: 0,
        epoch: 1n,
        mediaHash: 7n,
        seq: 2n,
      }),
    );
    const second = decodeTimelineAnchor(guest.sent.at(-1) as Uint8Array)!;
    expect(second.epoch).toBe(1n);
    expect(second.seq).toBe(2n);
    expect(second.rate).toBe(1.5);

    // 4. Another (u64::MAX, u64::MAX) jump only advances epoch by +1 -> (2, 0), and (2, 1) still works.
    clock += 100;
    await room.onMessage(
      guest,
      encodeTimelineAnchor({
        playing: false,
        bufferingHold: false,
        rate: 1.0,
        anchorPosS: 30,
        anchorWallMs: 0,
        epoch: U64_MAX,
        mediaHash: 7n,
        seq: U64_MAX,
      }),
    );
    const third = decodeTimelineAnchor(host.sent.at(-1) as Uint8Array)!;
    expect(third.epoch).toBe(2n);
    expect(third.seq).toBe(0n);

    clock += 100;
    await room.onMessage(
      host,
      encodeTimelineAnchor({
        playing: true,
        bufferingHold: false,
        rate: 1.0,
        anchorPosS: 31,
        anchorWallMs: 0,
        epoch: 2n,
        mediaHash: 7n,
        seq: 1n,
      }),
    );
    const fourth = decodeTimelineAnchor(guest.sent.at(-1) as Uint8Array)!;
    expect(fourth.epoch).toBe(2n);
    expect(fourth.seq).toBe(1n);
  });

  test("replaced and errored sockets persist replaced=true/isHost=false across DO hibernation (WEB-3)", async () => {
    const { ctx, sockets } = mockRoomContext();
    const room1 = new PartyRoomCore(ctx, () => 1_765_000_000_000);

    const hostOld = new MockSocket();
    const guest = new MockSocket();
    await room1.attachPeer(hostOld, { id: "u-host", name: "Host", isGuest: false });
    await room1.attachPeer(guest, { id: "g-1", name: "Guest", isGuest: true });

    // Host reconnects on hostNew; simulate hostOld staying half-open in ctx.getWebSockets() across hibernation!
    const hostNew = new MockSocket();
    await room1.attachPeer(hostNew, { id: "u-host", name: "Host", isGuest: false });
    expect(hostOld.deserializeAttachment()?.replaced).toBe(true);
    expect(hostOld.deserializeAttachment()?.isHost).toBe(false);
    expect(hostNew.deserializeAttachment()?.isHost).toBe(true);

    // Simulate DO hibernation wakeup with a brand-new PartyRoomCore instance (in-memory WeakSet lost).
    const room2 = new PartyRoomCore(ctx, () => 1_765_000_005_000);

    // Stale half-open hostOld cannot send messages or duplicate roster entries after hibernation.
    const sentBeforeStale = guest.sent.length;
    await room2.onMessage(hostOld, JSON.stringify({ type: "chat", text: "ghost" }));
    expect(guest.sent.length).toBe(sentBeforeStale);

    // When active hostNew closes, guest MUST be promoted to host (not blocked by ghost hostOld).
    sockets.delete(hostNew);
    await room2.onClose(hostNew);
    expect(guest.deserializeAttachment()?.isHost).toBe(true);
    const rosterAfter = JSON.parse(guest.sent.at(-1) as string) as { members: Array<{ id: string; isHost: boolean }> };
    expect(rosterAfter.members).toEqual([
      { id: "g-1", name: "Guest", isGuest: true, isHost: true, buffering: false },
    ]);

    // When webSocketError fires on current host (guest), attachment is marked replaced+!isHost, socket closed, and next peer promoted.
    const roomDo = new PartyRoomDO(ctx);
    const core = (roomDo as unknown as { core: PartyRoomCore }).core;
    const peer2 = new MockSocket();
    await core.attachPeer(peer2, { id: "g-2", name: "Peer2", isGuest: true });
    expect(peer2.deserializeAttachment()?.isHost).toBe(false);

    await roomDo.webSocketError(guest);
    expect(guest.closed).toEqual({ code: 1011, reason: "websocket_error" });
    expect(guest.deserializeAttachment()?.replaced).toBe(true);
    expect(guest.deserializeAttachment()?.isHost).toBe(false);
    expect(peer2.deserializeAttachment()?.isHost).toBe(true);

    // Subsequent webSocketClose on already-errored guest is an idempotent no-op.
    const beforeDupClose = peer2.sent.length;
    await roomDo.webSocketClose(guest, 1006, "abnormal");
    expect(peer2.sent.length).toBe(beforeDupClose);
  });

  test("chat/reaction truncate by Unicode code points without lone surrogates and JWT reads user_metadata display names (WEB-9)", async () => {
    const { ctx } = mockRoomContext();
    const room = new PartyRoomCore(ctx, () => 1_765_000_000_000);
    const host = new MockSocket();
    await room.attachPeer(host, { id: "u-host", name: "Host", isGuest: false });

    // 1. 399 ASCII + emoji (400 code points, 401 UTF-16 code units) must NOT split surrogate pair!
    const chatInput = "a".repeat(399) + "🎉" + "extra";
    await room.onMessage(host, JSON.stringify({ type: "chat", text: chatInput }));
    const chatWire = host.sent.at(-1) as string;
    const chatPayload = JSON.parse(chatWire) as { text: string };
    expect(Array.from(chatPayload.text)).toHaveLength(400);
    expect(chatPayload.text.endsWith("🎉")).toBe(true);
    expect(/[\uD800-\uDFFF]/.test(chatPayload.text.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]/g, ""))).toBe(false);

    // 2. Reaction strips control chars and truncates by code points without lone surrogates.
    const reactInput = "\r\n\u0007" + "🔥".repeat(20);
    await room.onMessage(host, JSON.stringify({ type: "reaction", emoji: reactInput }));
    const reactPayload = JSON.parse(host.sent.at(-1) as string) as { emoji: string };
    expect(Array.from(reactPayload.emoji)).toHaveLength(16);
    expect(reactPayload.emoji).toBe("🔥".repeat(16));

    // Control-only reaction is dropped.
    const beforeCtrlReact = host.sent.length;
    await room.onMessage(host, JSON.stringify({ type: "reaction", emoji: "\u0000\r\n\t\u001b" }));
    expect(host.sent.length).toBe(beforeCtrlReact);

    // 3. Supabase JWT display name extraction reads user_metadata (full_name / name / user_name) before falling back to "Member".
    clearJwksCache();
    const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
    const jwk = { ...(await crypto.subtle.exportKey("jwk", pair.publicKey)), kid: "meta-1", alg: "ES256" } as JwkEntry;
    const te = new TextEncoder();
    const signClaims = async (claims: Record<string, unknown>) => {
      const h = b64urlEncode(te.encode(JSON.stringify({ alg: "ES256", kid: "meta-1" })));
      const p = b64urlEncode(te.encode(JSON.stringify({ exp: 2_000_000_000, ...claims })));
      const sig = new Uint8Array(await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, pair.privateKey, te.encode(`${h}.${p}`)));
      return `${h}.${p}.${b64urlEncode(sig)}`;
    };
    const fetchFn = (async () => Response.json({ keys: [jwk] })) as typeof fetch;
    const url = "https://auth.example.test/meta-jwks";

    const claims = { sub: "u1", nbf: 10, iss: "party", aud: ["members"] };
    const signed = await signClaims(claims);
    const opts = { nowSec: 10, fetchFn, issuer: "party", audience: "members" };
    expect(await verifySupabaseJwt(signed, url, opts)).not.toBeNull();
    expect(await verifySupabaseJwt(signed, url, { ...opts, nowSec: 9 })).toBeNull();
    expect(await verifySupabaseJwt(signed, url, { ...opts, issuer: "other" })).toBeNull();
    expect(await verifySupabaseJwt(signed, url, { ...opts, audience: "other" })).toBeNull();
    expect(await verifySupabaseJwt(await signClaims({ ...claims, nbf: "10" }), url, opts)).toBeNull();

    expect(
      await verifySupabaseJwt(await signClaims({ sub: "u1", user_metadata: { full_name: "Ada Lovelace" } }), url, { fetchFn, nowSec: 1_900_000_000 }),
    ).toEqual({ id: "u1", name: "Ada Lovelace", isGuest: false });

    expect(
      await verifySupabaseJwt(await signClaims({ sub: "u2", user_metadata: { name: "Grace" } }), url, { fetchFn, nowSec: 1_900_000_000 }),
    ).toEqual({ id: "u2", name: "Grace", isGuest: false });

    expect(
      await verifySupabaseJwt(await signClaims({ sub: "u3", user_metadata: { user_name: "linus" } }), url, { fetchFn, nowSec: 1_900_000_000 }),
    ).toEqual({ id: "u3", name: "linus", isGuest: false });

    expect(
      await verifySupabaseJwt(await signClaims({ sub: "u4", email: "private@example.com" }), url, { fetchFn, nowSec: 1_900_000_000 }),
    ).toEqual({ id: "u4", name: "Member", isGuest: false });
  });
});

describe("Edge room under load", () => {
  const base: TimelineAnchor = {
    playing: false, bufferingHold: false, rate: 1, anchorPosS: 25, anchorWallMs: 100_000, epoch: 1n, mediaHash: 1n, seq: 1n,
  };
  const frame = (patch: Partial<TimelineAnchor> = {}) => encodeTimelineAnchor({ ...base, ...patch });
  const anchors = (socket: MockSocket) => socket.sent.flatMap((m) =>
    m instanceof Uint8Array && m.length === ANCHOR_WIRE_LEN ? [decodeTimelineAnchor(m)!] : []);
  async function setup(ids = ["host", "guest"]) {
    const { ctx, kv, putCalls } = mockRoomContext();
    const clock = { now: 100_000 };
    const wake = () => new PartyRoomCore(ctx, () => clock.now);
    const room = wake();
    const sockets = ids.map(() => new MockSocket());
    for (const [i, id] of ids.entries()) await room.attachPeer(sockets[i], { id, name: id, isGuest: i > 0 });
    return { room, clock, sockets, ctx, kv, putCalls, wake };
  }

  test("six peers receive the final scrub after hibernation despite chat, reactions and independent NTP traffic", async () => {
    const { room, clock, sockets, kv, wake, putCalls } = await setup(["h", "a", "b", "c", "d", "e"]);
    const host = sockets[0];
    for (let i = 0; i < 50; i++) await room.onMessage(host, JSON.stringify(i % 2 ? { type: "chat", text: "hi" } : { type: "reaction", emoji: "!" }));
    for (let i = 1; i <= 25; i++) {
      const next = clock.now + 60;
      if ((kv.get("alarm") as number) <= next) {
        clock.now = kv.get("alarm") as number;
        await room.alarm();
      }
      clock.now = next;
      await room.onMessage(host, frame({ seq: BigInt(i), anchorPosS: i === 25 ? 19 : 100 + i }));
    }
    await room.onMessage(host, encodeNtpPacket(42, 0, 0));
    expect(decodeNtpPacket(host.sent.at(-1) as Uint8Array)?.t1).toBe(42);
    expect(host.deserializeAttachment()?.pending?.anchor.anchorPosS).toBe(19);
    expect(putCalls.length).toBeLessThan(25);
    clock.now = kv.get("alarm") as number;
    await wake().alarm();
    await wake().onMessage(host, frame({ seq: 24n, anchorPosS: 124 }));
    for (const socket of sockets) expect(anchors(socket).at(-1)?.anchorPosS).toBe(19);
    expect(decodeTimelineAnchor(kv.get("anchor") as Uint8Array)?.anchorPosS).toBe(19);
  });

  test("a normal close before refill preserves the last authorized scrub", async () => {
    const { room, sockets: [host, guest] } = await setup();
    for (let i = 1; i <= 25; i++) await room.onMessage(host, frame({ seq: BigInt(i), anchorPosS: i }));
    expect(host.deserializeAttachment()?.pending).toBeDefined();
    await room.onClose(host);
    expect(anchors(guest).at(-1)?.anchorPosS).toBe(25);
    expect(guest.deserializeAttachment()?.isHost).toBe(true);
  });

  test("65 seconds without heartbeats probes all six viewers and only reaps unanswered probes after grace", async () => {
    const { room, clock, sockets, wake, kv } = await setup(["h", "a", "b", "c", "d", "e"]);
    await room.onMessage(sockets[0], frame({ playing: true }));
    clock.now += 65_000;
    await wake().alarm();
    expect(kv.get("alarm")).toBe(clock.now + PROBE_GRACE_MS);
    for (const ws of sockets) {
      expect(ws.closed).toBeNull();
      expect(JSON.parse(ws.sent.at(-1) as string).type).toBe("ping");
      expect(ws.deserializeAttachment()?.probeSentAtMs).toBe(clock.now);
    }
    clock.now += PROBE_GRACE_MS - 1;
    await wake().alarm();
    expect(sockets.every((ws) => !ws.closed)).toBe(true);
    for (const ws of sockets.slice(0, -1)) await wake().onMessage(ws, '{"type":"pong"}');
    clock.now++;
    await wake().alarm();
    expect(sockets.at(-1)?.closed).toEqual({ code: 4001, reason: "idle_timeout" });
    for (const ws of sockets.slice(0, -1)) {
      expect(ws.closed).toBeNull();
      expect(ws.deserializeAttachment()?.probeSentAtMs).toBeUndefined();
    }
    const count = sockets[0].serializeCount;
    for (let i = 0; i < 16; i++, clock.now += 1000) await room.onMessage(sockets[0], encodeNtpPacket(i, 0, 0));
    expect(sockets[0].serializeCount).toBe(count + 1);
  });

  test("a reconnect mid-scrub preserves the trailing frame and both sockets can resume from the stamped revision", async () => {
    for (const reconnect of [false, true]) {
      const { room, clock, sockets: [old, guest], wake } = await setup();
      for (let i = 1; i <= 25; i++) await room.onMessage(old, frame({ seq: BigInt(i), anchorPosS: i }));
      expect(old.deserializeAttachment()?.pending?.anchor.seq).toBe(25n);
      const host = reconnect ? new MockSocket() : old;
      if (reconnect) await wake().attachPeer(host, { id: "host", name: "host", isGuest: false });
      else { clock.now += 125; await room.alarm(); }
      const last = anchors(host).at(-1)!;
      expect(last).toMatchObject({ seq: 7n, anchorPosS: 25 });
      expect(anchors(guest).at(-1)).toEqual(last);
      const before = anchors(host).length;
      await wake().onMessage(host, frame({ seq: last.seq }));
      expect(anchors(host)).toHaveLength(before + 1);
      expect(anchors(host).at(-1)).toEqual(last);
      await wake().onMessage(host, frame({ seq: last.seq + 1n, anchorPosS: 222 }));
      expect(anchors(guest).at(-1)).toMatchObject({ seq: 8n, anchorPosS: 222 });
    }
  });

  test("an everyone edit cancels a different editor's pending burst across hibernation", async () => {
    const { room, clock, sockets: [a, b], wake } = await setup();
    await room.onMessage(a, '{"type":"rules","control":"everyone"}');
    for (let i = 1; i <= 25; i++) await room.onMessage(a, frame({ seq: BigInt(i), anchorPosS: i }));
    expect(a.deserializeAttachment()?.pending).toBeDefined();
    await room.onMessage(b, frame({ seq: 7n, anchorPosS: 88 }));
    expect(a.deserializeAttachment()?.pending).toBeUndefined();
    clock.now += 500;
    await wake().alarm();
    expect(anchors(a).at(-1)).toMatchObject({ seq: 7n, anchorPosS: 88 });
    await room.onMessage(a, frame({ seq: 8n, anchorPosS: 99 }));
    expect(anchors(b).at(-1)).toMatchObject({ seq: 8n, anchorPosS: 99 });
  });

  test("uplink delay is projected at playback rate, frozen samples stay still and server time never regresses", async () => {
    const { room, clock, sockets: [host, guest] } = await setup();
    clock.now += 1500;
    await room.onMessage(host, frame({ playing: true, rate: 1.5 }));
    for (const socket of [host, guest]) expect(anchors(socket)[0]).toMatchObject({ anchorWallMs: clock.now, anchorPosS: 27.25 });
    clock.now -= 500;
    await room.onMessage(host, frame({ seq: 2n, playing: true, bufferingHold: true }));
    expect(anchors(guest)[1]).toMatchObject({ anchorWallMs: 101_500, anchorPosS: 25 });
    await room.onMessage(host, frame({ seq: 3n, playing: true, anchorWallMs: clock.now - 60_000 }));
    expect(anchors(guest)[2].anchorPosS).toBe(25);
    await room.onMessage(host, frame({ seq: 4n, playing: true, anchorWallMs: 102_000 }));
    await room.onMessage(host, frame({ seq: 5n, playing: true, rate: 4, anchorWallMs: 96_500 }));
    expect(anchors(guest).slice(3).map((a) => a.anchorPosS)).toEqual([25, 35]);
  });

  test("simultaneous editors get one winner and immediate unicast correction for duplicate and stale edits", async () => {
    const { room, sockets: [host, guest] } = await setup();
    await room.onMessage(host, JSON.stringify({ type: "rules", control: "everyone" }));
    await Promise.all([room.onMessage(host, frame()), room.onMessage(guest, frame({ anchorPosS: 90 }))]);
    await room.onMessage(guest, frame({ epoch: 0n }));
    expect(anchors(host)).toEqual([base]);
    expect(anchors(guest)).toEqual([base, base, base]);
  });

  test("a zombie host loses buffering and host privileges to the oldest live peer, ties resolved by id", async () => {
    const { room, clock, sockets: [host, b, a], wake } = await setup(["host", "b", "a"]);
    await room.onMessage(host, JSON.stringify({ type: "buffering", buffering: true }));
    clock.now += PEER_TIMEOUT_MS - 1000;
    const newer = new MockSocket();
    await room.attachPeer(newer, { id: "0", name: "latest", isGuest: true });
    for (const socket of [b, a]) await room.onMessage(socket, encodeNtpPacket(1, 0, 0));
    clock.now += 1000;
    await wake().alarm();
    expect(host.closed).toBeNull();
    clock.now += PROBE_GRACE_MS;
    await wake().alarm();
    expect(host.closed?.reason).toBe("idle_timeout");
    expect(host.deserializeAttachment()).toMatchObject({ isHost: false, buffering: false, replaced: true });
    expect(a.deserializeAttachment()?.isHost).toBe(true);
    expect(b.deserializeAttachment()?.isHost).toBe(false);
    expect(newer.deserializeAttachment()?.isHost).toBe(false);
  });

  test("failed unicast and broadcast sends remove sockets, including on initial anchor replay", async () => {
    const { room, sockets: [host, guest] } = await setup();
    const broken = () => { throw new Error("gone"); };
    host.send = broken;
    await room.onMessage(host, frame());
    expect(host.closed?.reason).toBe("send_failed");
    expect(guest.deserializeAttachment()?.isHost).toBe(true);
    const next = new MockSocket();
    next.send = broken;
    expect(await room.attachPeer(next, { id: "x", name: "X", isGuest: true })).toBe(false);
    expect(next.closed?.reason).toBe("send_failed");
    expect(JSON.parse(guest.sent.at(-1) as string).members).toHaveLength(1);
    guest.send = broken;
    await room.onMessage(guest, encodeNtpPacket(1, 0, 0));
    expect(guest.deserializeAttachment()?.replaced).toBe(true);
  });

  test("rejoining within grace cancels expiry across wakeups and the next empty room expires once", async () => {
    const { room, clock, sockets: [host], kv, wake } = await setup(["host"]);
    await room.onMessage(host, JSON.stringify({ type: "rules", control: "everyone" }));
    await room.onMessage(host, frame());
    await room.onClose(host);
    clock.now += 1000;
    const peer = new MockSocket();
    await wake().attachPeer(peer, { id: "h", name: "h", isGuest: false });
    expect(anchors(peer)).toEqual([base]);
    expect(JSON.parse(peer.sent.at(-1) as string).control).toBe("everyone");
    clock.now += EMPTY_GRACE_MS;
    await wake().alarm();
    expect(kv.has("anchor")).toBe(true);
    await wake().onClose(peer);
    clock.now += EMPTY_GRACE_MS;
    await wake().alarm();
    for (const k of ["anchor", "control", "emptyUntil"]) expect(kv.has(k)).toBe(false);
  });

  test("concurrent publishes and a rejoin racing an in-flight wipe persist in order", async () => {
    const { room, clock, sockets: [host], kv, ctx } = await setup(["host"]);
    const put = ctx.storage.put;
    let writes = 0;
    ctx.storage.put = async (k, v) => {
      expect(++writes).toBe(1);
      await Bun.sleep(1);
      await put(k, v);
      writes--;
    };
    await Promise.all([room.onMessage(host, frame()), room.onMessage(host, frame({ seq: 2n }))]);
    expect(decodeTimelineAnchor(kv.get("anchor") as Uint8Array)?.seq).toBe(2n);
    await room.onClose(host);
    clock.now += EMPTY_GRACE_MS;
    const del = ctx.storage.delete;
    let unblock!: () => void;
    const gate = new Promise<void>((resolve) => { unblock = resolve; });
    let started!: () => void;
    const deleting = new Promise<void>((resolve) => { started = resolve; });
    ctx.storage.delete = async (k) => { started(); await gate; return del(k); };
    const wipe = room.alarm();
    await deleting;
    const peer = new MockSocket();
    const attach = room.attachPeer(peer, { id: "n", name: "N", isGuest: false });
    const publish = room.onMessage(peer, frame({ anchorPosS: 100 }));
    unblock();
    await Promise.all([wipe, attach, publish]);
    expect(decodeTimelineAnchor(kv.get("anchor") as Uint8Array)?.anchorPosS).toBe(100);
  });

  test("guest issuance has independent per-client windows", async () => {
    const env: Env = {
      GUEST_TOKEN_SECRET: crypto.randomUUID(),
      PARTY_ROOMS: { idFromName: (n) => n, get: () => ({ fetch: async () => new Response() }) },
    };
    const request = (client: string) => partyWorker.fetch(new Request("https://party.example.test/guest-token", {
      method: "POST", headers: { "CF-Connecting-IP": client },
    }), env);
    for (let i = 0; i < 20; i++) expect((await request("client-a")).status).toBe(200);
    expect((await request("client-a")).status).toBe(429);
    expect((await request("client-b")).status).toBe(200);
    for (let i = 0; i < 22; i++) expect((await request("")).status).toBe(200);
    for (let i = 0; i < 21; i++) {
      const res = await partyWorker.fetch(new Request("https://party.example.test/guest-token", {
        method: "POST", headers: { "X-Forwarded-For": `192.0.2.1, 192.0.2.${i + 2}` },
      }), env);
      expect(res.status).toBe(i < 20 ? 200 : 429);
    }
  });

  test("a broken initial roster returns a service error without claiming the room is full", async () => {
    const { ctx } = mockRoomContext();
    const globals = globalThis as Record<string, unknown>, original = globals.WebSocketPair;
    globals.WebSocketPair = class {
      1 = Object.assign(new MockSocket(), { send() { throw new Error("gone"); } });
    };
    try {
      const response = await new PartyRoomDO(ctx).fetch(new Request("https://party.example.test/room/ABC123/ws", {
        headers: { Upgrade: "websocket", "X-Polar-Peer-Id": "a" },
      }));
      expect(response.status).toBe(503);
    } finally {
      globals.WebSocketPair = original;
    }
  });
});
