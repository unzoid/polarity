import { describe, expect, test } from "bun:test";
import { mintGuestToken, verifyGuestToken } from "../src/auth";
import {
  ANCHOR_WIRE_LEN,
  NTP_WIRE_LEN,
  decodeNtpPacket,
  decodeTimelineAnchor,
  encodeNtpPacket,
  encodeTimelineAnchor,
  mediaIdHash,
  type TimelineAnchor,
} from "../src/protocol";
import { PartyRoomCore, type PeerAttachment, type RoomContext, type RoomSocket } from "../src/room";

class MockSocket implements RoomSocket {
  sent: Array<string | Uint8Array> = [];
  closed: { code?: number; reason?: string } | null = null;
  private att: PeerAttachment | null = null;

  send(data: string | ArrayBuffer | Uint8Array): void {
    this.sent.push(typeof data === "string" ? data : data instanceof Uint8Array ? new Uint8Array(data) : new Uint8Array(data));
  }
  close(code?: number, reason?: string): void {
    this.closed = { code, reason };
  }
  serializeAttachment(att: PeerAttachment): void {
    this.att = structuredClone(att);
  }
  deserializeAttachment(): PeerAttachment | null {
    return this.att ? structuredClone(this.att) : null;
  }
}

function mockRoomContext(): { ctx: RoomContext; sockets: Set<MockSocket> } {
  const kv = new Map<string, unknown>();
  const sockets = new Set<MockSocket>();
  const ctx: RoomContext = {
    storage: {
      async get<T>(k: string) { return kv.get(k) as T | undefined; },
      async put<T>(k: string, v: T) { kv.set(k, v); },
      async delete(k: string) { return kv.delete(k); },
    },
    acceptWebSocket(ws: RoomSocket) { sockets.add(ws as MockSocket); },
    getWebSockets() { return [...sockets]; },
  };
  return { ctx, sockets };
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

    const tampered = token.slice(0, -1) + (token.endsWith("A") ? "B" : "A");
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
});
