/**
 * Cloudflare Durable Object implementing a Zero-Heartbeat Watch-Party Room
 * using the WebSocket Hibernation API (`acceptWebSocket` / `webSocketMessage` / `webSocketClose`).
 *
 * During steady-state playback, zero messages flow and the DO hibernates at $0 compute.
 */

import { sanitizeDisplayName } from "./auth";
import {
  ANCHOR_WIRE_LEN,
  MAX_ANCHOR_POS_S,
  MAX_PLAYBACK_RATE,
  MIN_PLAYBACK_RATE,
  NTP_WIRE_LEN,
  decodeNtpPacket,
  decodeTimelineAnchor,
  encodeNtpPacket,
  encodeTimelineAnchor,
  nextAuthoritativeRevision,
  type TimelineAnchor,
} from "./protocol";

export interface PeerAttachment {
  id: string;
  name: string;
  isGuest: boolean;
  isHost: boolean;
  buffering: boolean;
  replaced?: boolean;
}

export interface RoomSocket {
  send(data: string | ArrayBuffer | Uint8Array): void;
  close(code?: number, reason?: string): void;
  serializeAttachment(att: PeerAttachment): void;
  deserializeAttachment(): PeerAttachment | null;
}

export interface RoomStateStorage {
  get<T>(key: string): Promise<T | undefined>;
  put<T>(key: string, value: T): Promise<void>;
  delete(key: string): Promise<boolean>;
}

export interface RoomContext {
  storage: RoomStateStorage;
  acceptWebSocket(ws: RoomSocket, tags?: string[]): void;
  getWebSockets(tag?: string): RoomSocket[];
}

const MAX_ROOM_PEERS = 24;
const MAX_CHAT_LEN = 400;
const MAX_REACTION_LEN = 16;
const MAX_TEXT_FRAME_BYTES = 2048;
const RATE_LIMIT_BURST = 20;
const RATE_LIMIT_PER_SEC = 10;
const textEnc = new TextEncoder();

function sanitizeCodePoints(raw: string, maxCodePoints: number, controlReplacement: string): string {
  const cleaned = raw.replace(/[\u0000-\u001f\u007f-\u009f]+/g, controlReplacement).trim();
  const chars = Array.from(cleaned).filter((c) => {
    if (c.length !== 1) return true;
    const code = c.charCodeAt(0);
    return code < 0xd800 || code > 0xdfff;
  });
  return chars.slice(0, maxCodePoints).join("").trim();
}

export class PartyRoomCore {
  private anchor: TimelineAnchor | null = null;
  private control: "host" | "everyone" = "host";
  private loadPromise: Promise<void> | null = null;
  private readonly replacedSockets = new WeakSet<RoomSocket>();
  private readonly rateLimits = new WeakMap<RoomSocket, { tokens: number; lastMs: number }>();

  constructor(private readonly ctx: RoomContext, private readonly nowMs: () => number = Date.now) {}

  private ensureLoaded(): Promise<void> {
    this.loadPromise ??= this.loadFromStorage().catch((err) => {
      this.loadPromise = null;
      throw err;
    });
    return this.loadPromise;
  }

  private async loadFromStorage(): Promise<void> {
    const [saved, ctrl] = await Promise.all([
      this.ctx.storage.get<Uint8Array>("anchor"),
      this.ctx.storage.get<"host" | "everyone">("control"),
    ]);
    if (saved) this.anchor = decodeTimelineAnchor(saved);
    if (ctrl === "host" || ctrl === "everyone") this.control = ctrl;
  }

  private peers(): Array<{ ws: RoomSocket; att: PeerAttachment }> {
    const out: Array<{ ws: RoomSocket; att: PeerAttachment }> = [];
    for (const ws of this.ctx.getWebSockets()) {
      if (this.replacedSockets.has(ws)) continue;
      const att = ws.deserializeAttachment();
      if (att && !att.replaced) out.push({ ws, att });
    }
    return out;
  }

  private markSocketInactive(ws: RoomSocket, att: PeerAttachment | null): void {
    this.replacedSockets.add(ws);
    this.rateLimits.delete(ws);
    if (att && (!att.replaced || att.isHost || att.buffering)) {
      try {
        ws.serializeAttachment({ ...att, isHost: false, buffering: false, replaced: true });
      } catch {
        // Socket may already be closed.
      }
    }
  }

  private consumeRateToken(ws: RoomSocket): boolean {
    const now = this.nowMs();
    let bucket = this.rateLimits.get(ws);
    if (!bucket) {
      bucket = { tokens: RATE_LIMIT_BURST, lastMs: now };
      this.rateLimits.set(ws, bucket);
    } else {
      const elapsedMs = Math.max(0, now - bucket.lastMs);
      bucket.tokens = Math.min(RATE_LIMIT_BURST, bucket.tokens + (elapsedMs / 1000) * RATE_LIMIT_PER_SEC);
      bucket.lastMs = now;
    }
    if (bucket.tokens < 1) return false;
    bucket.tokens -= 1;
    return true;
  }

  private broadcast(data: string | Uint8Array, exclude?: RoomSocket): void {
    for (const { ws } of this.peers()) {
      if (ws === exclude) continue;
      try {
        ws.send(data);
      } catch {
        // Stale socket cleaned up on close.
      }
    }
  }

  private broadcastRoster(exclude?: RoomSocket): void {
    const members = this.peers()
      .filter(({ ws }) => ws !== exclude)
      .map(({ att }) => ({
        id: att.id,
        name: att.name,
        isGuest: att.isGuest,
        isHost: att.isHost,
        buffering: att.buffering,
      }));
    this.broadcast(JSON.stringify({ type: "roster", control: this.control, members }), exclude);
  }

  async canAcceptPeer(peerId: string): Promise<boolean> {
    await this.ensureLoaded();
    const otherPeers = this.peers().filter((p) => p.att.id !== peerId);
    return otherPeers.length < MAX_ROOM_PEERS;
  }

  async attachPeer(ws: RoomSocket, peer: Omit<PeerAttachment, "isHost" | "buffering" | "replaced">): Promise<boolean> {
    await this.ensureLoaded();
    const staleSockets: Array<{ ws: RoomSocket; att: PeerAttachment }> = [];
    let inheritedHost = false;
    for (const prevWs of this.ctx.getWebSockets(peer.id)) {
      if (prevWs === ws || this.replacedSockets.has(prevWs)) continue;
      const prevAtt = prevWs.deserializeAttachment();
      if (!prevAtt || prevAtt.replaced || prevAtt.id !== peer.id) continue;
      if (prevAtt.isHost) inheritedHost = true;
      staleSockets.push({ ws: prevWs, att: prevAtt });
    }
    const staleSet = new Set(staleSockets.map((s) => s.ws));
    const otherPeers = this.peers().filter((p) => !staleSet.has(p.ws) && p.att.id !== peer.id);
    if (otherPeers.length >= MAX_ROOM_PEERS) {
      return false;
    }
    const isHost = inheritedHost || otherPeers.length === 0 || !otherPeers.some((p) => p.att.isHost);
    const att: PeerAttachment = { ...peer, isHost, buffering: false, replaced: false };
    this.ctx.acceptWebSocket(ws, [peer.id]);
    ws.serializeAttachment(att);
    for (const { ws: stale, att: staleAtt } of staleSockets) {
      this.markSocketInactive(stale, staleAtt);
      try {
        stale.close(4000, "replaced");
      } catch {
        // Stale socket may already be closed.
      }
    }
    if (this.anchor) {
      ws.send(encodeTimelineAnchor(this.anchor));
    }
    this.broadcastRoster();
    return true;
  }

  async onMessage(ws: RoomSocket, msg: string | ArrayBuffer | Uint8Array): Promise<void> {
    await this.ensureLoaded();
    if (this.replacedSockets.has(ws)) return;
    const att = ws.deserializeAttachment();
    if (!att || att.replaced) return;
    if (!this.consumeRateToken(ws)) return;

    if (typeof msg !== "string") {
      const bytes = msg instanceof Uint8Array ? msg : new Uint8Array(msg);
      // 1. 25-byte RFC 5905 NTP 4-timestamp ping -> direct reply to sender only.
      if (bytes.byteLength === NTP_WIRE_LEN) {
        const t2 = this.nowMs();
        const req = decodeNtpPacket(bytes);
        if (req) ws.send(encodeNtpPacket(req.t1, t2, this.nowMs()));
        return;
      }
      // 2. 48-byte binary TimelineAnchor LWW update -> validate permission & bounds, assign authoritative (epoch, seq), persist, fan out.
      if (bytes.byteLength === ANCHOR_WIRE_LEN) {
        if (this.control === "host" && !att.isHost) return;
        const cand = decodeTimelineAnchor(bytes);
        if (!cand) return;
        const rev = nextAuthoritativeRevision(this.anchor, cand);
        if (!rev) return;
        // Re-stamp (epoch, seq) and anchorWallMs authoritatively on the edge server.
        const stamped: TimelineAnchor = {
          ...cand,
          rate: Math.min(MAX_PLAYBACK_RATE, Math.max(MIN_PLAYBACK_RATE, cand.rate)),
          anchorPosS: Math.min(MAX_ANCHOR_POS_S, Math.max(0, cand.anchorPosS)),
          epoch: rev.epoch,
          seq: rev.seq,
          anchorWallMs: this.nowMs(),
        };
        this.anchor = stamped;
        const wire = encodeTimelineAnchor(stamped);
        await this.ctx.storage.put("anchor", wire);
        this.broadcast(wire);
        return;
      }
      return;
    }

    // Reject oversized text frames before JSON.parse to prevent CPU/memory spikes.
    if (msg.length > MAX_TEXT_FRAME_BYTES || textEnc.encode(msg).byteLength > MAX_TEXT_FRAME_BYTES) {
      return;
    }

    // Compact JSON control messages (chat, reaction, buffering hold, control rule toggle).
    let parsed: Record<string, unknown>;
    try {
      const v: unknown = JSON.parse(msg);
      if (!v || typeof v !== "object") return;
      parsed = v as Record<string, unknown>;
    } catch {
      return;
    }

    if (parsed.type === "rules" && att.isHost && (parsed.control === "host" || parsed.control === "everyone")) {
      if (this.control === parsed.control) return;
      this.control = parsed.control;
      await this.ctx.storage.put("control", this.control);
      this.broadcastRoster();
    } else if (parsed.type === "buffering" && typeof parsed.buffering === "boolean") {
      if (att.buffering === parsed.buffering) return;
      att.buffering = parsed.buffering;
      ws.serializeAttachment(att);
      this.broadcastRoster();
    } else if (parsed.type === "chat" && typeof parsed.text === "string") {
      const text = sanitizeCodePoints(parsed.text, MAX_CHAT_LEN, " ");
      if (text) this.broadcast(JSON.stringify({ type: "chat", from: att.id, name: att.name, text, at: this.nowMs() }));
    } else if (parsed.type === "reaction" && typeof parsed.emoji === "string") {
      const emoji = sanitizeCodePoints(parsed.emoji, MAX_REACTION_LEN, "");
      if (emoji) this.broadcast(JSON.stringify({ type: "reaction", from: att.id, emoji, at: this.nowMs() }));
    }
  }

  async onClose(ws: RoomSocket): Promise<void> {
    await this.ensureLoaded();
    this.rateLimits.delete(ws);
    const departing = ws.deserializeAttachment();
    if (this.replacedSockets.has(ws) || departing?.replaced) {
      return;
    }
    this.markSocketInactive(ws, departing);
    const remaining = this.peers().filter((p) => p.ws !== ws);
    if (remaining.length === 0) {
      this.anchor = null;
      this.control = "host";
      await Promise.all([
        this.ctx.storage.delete("anchor"),
        this.ctx.storage.delete("control"),
      ]);
      return;
    }
    if (departing?.isHost && !remaining.some((p) => p.att.isHost)) {
      remaining[0].att.isHost = true;
      remaining[0].ws.serializeAttachment(remaining[0].att);
    }
    this.broadcastRoster(ws);
  }
}

export class PartyRoomDO {
  private readonly core: PartyRoomCore;

  constructor(private readonly ctx: RoomContext) {
    this.core = new PartyRoomCore(ctx);
  }

  async fetch(request: Request): Promise<Response> {
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }
    const id = request.headers.get("X-Polar-Peer-Id") ?? "";
    const rawName = request.headers.get("X-Polar-Peer-Name") ?? "Guest";
    let decodedName = rawName;
    try {
      decodedName = decodeURIComponent(rawName);
    } catch {
      decodedName = rawName;
    }
    const name = sanitizeDisplayName(decodedName) || "Guest";
    const isGuest = request.headers.get("X-Polar-Peer-Guest") === "1";
    if (!id) return new Response("Missing identity", { status: 401 });

    if (!(await this.core.canAcceptPeer(id))) {
      return new Response("Room full", { status: 429 });
    }

    // Standard Cloudflare Workers WebSocketPair API.
    const PairCtor = (globalThis as unknown as { WebSocketPair: new () => { 0: WebSocket; 1: RoomSocket } }).WebSocketPair;
    const pair = new PairCtor();
    const ok = await this.core.attachPeer(pair[1], { id, name, isGuest });
    if (!ok) return new Response("Room full", { status: 429 });
    return new Response(null, { status: 101, webSocket: pair[0] } as ResponseInit);
  }

  async webSocketMessage(ws: RoomSocket, message: string | ArrayBuffer): Promise<void> {
    await this.core.onMessage(ws, message);
  }

  async webSocketClose(ws: RoomSocket, code?: number, reason?: string): Promise<void> {
    await this.core.onClose(ws);
    try {
      ws.close(code, reason);
    } catch {
      // Socket may already be closed or code may not be re-sendable.
    }
  }

  async webSocketError(ws: RoomSocket): Promise<void> {
    await this.core.onClose(ws);
    try {
      ws.close(1011, "websocket_error");
    } catch {
      // Socket may already be closed.
    }
  }
}
