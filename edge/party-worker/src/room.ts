/**
 * Cloudflare Durable Object implementing a Zero-Heartbeat Watch-Party Room
 * using the WebSocket Hibernation API (`acceptWebSocket` / `webSocketMessage` / `webSocketClose`).
 *
 * During steady-state playback, zero messages flow and the DO hibernates at $0 compute.
 */

import {
  ANCHOR_WIRE_LEN,
  NTP_WIRE_LEN,
  decodeNtpPacket,
  decodeTimelineAnchor,
  encodeNtpPacket,
  encodeTimelineAnchor,
  isSupersededBy,
  type TimelineAnchor,
} from "./protocol";

export interface PeerAttachment {
  id: string;
  name: string;
  isGuest: boolean;
  isHost: boolean;
  buffering: boolean;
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

export class PartyRoomCore {
  private anchor: TimelineAnchor | null = null;
  private control: "host" | "everyone" = "host";
  private loaded = false;

  constructor(private readonly ctx: RoomContext, private readonly nowMs: () => number = Date.now) {}

  private async ensureLoaded(): Promise<void> {
    if (this.loaded) return;
    this.loaded = true;
    const saved = await this.ctx.storage.get<Uint8Array>("anchor");
    if (saved) this.anchor = decodeTimelineAnchor(saved);
    const ctrl = await this.ctx.storage.get<"host" | "everyone">("control");
    if (ctrl === "host" || ctrl === "everyone") this.control = ctrl;
  }

  private peers(): Array<{ ws: RoomSocket; att: PeerAttachment }> {
    const out: Array<{ ws: RoomSocket; att: PeerAttachment }> = [];
    for (const ws of this.ctx.getWebSockets()) {
      const att = ws.deserializeAttachment();
      if (att) out.push({ ws, att });
    }
    return out;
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

  private broadcastRoster(): void {
    const members = this.peers().map(({ att }) => ({
      id: att.id,
      name: att.name,
      isGuest: att.isGuest,
      isHost: att.isHost,
      buffering: att.buffering,
    }));
    this.broadcast(JSON.stringify({ type: "roster", control: this.control, members }));
  }

  async attachPeer(ws: RoomSocket, peer: Omit<PeerAttachment, "isHost" | "buffering">): Promise<boolean> {
    await this.ensureLoaded();
    const existing = this.peers();
    if (existing.length >= MAX_ROOM_PEERS) {
      ws.close(1008, "room_full");
      return false;
    }
    const isHost = existing.length === 0 || !existing.some((p) => p.att.isHost);
    const att: PeerAttachment = { ...peer, isHost, buffering: false };
    this.ctx.acceptWebSocket(ws, [peer.id]);
    ws.serializeAttachment(att);
    if (this.anchor) {
      ws.send(encodeTimelineAnchor(this.anchor));
    }
    this.broadcastRoster();
    return true;
  }

  async onMessage(ws: RoomSocket, msg: string | ArrayBuffer | Uint8Array): Promise<void> {
    await this.ensureLoaded();
    const att = ws.deserializeAttachment();
    if (!att) return;

    if (typeof msg !== "string") {
      const bytes = msg instanceof Uint8Array ? msg : new Uint8Array(msg);
      // 1. 25-byte RFC 5905 NTP 4-timestamp ping -> direct reply to sender only.
      if (bytes.byteLength === NTP_WIRE_LEN) {
        const t2 = this.nowMs();
        const req = decodeNtpPacket(bytes);
        if (req) ws.send(encodeNtpPacket(req.t1, t2, this.nowMs()));
        return;
      }
      // 2. 48-byte binary TimelineAnchor LWW update -> validate permission & epoch, persist, fan out.
      if (bytes.byteLength === ANCHOR_WIRE_LEN) {
        if (this.control === "host" && !att.isHost) return;
        const cand = decodeTimelineAnchor(bytes);
        if (!cand || !isSupersededBy(this.anchor, cand)) return;
        // Re-stamp anchorWallMs with authoritative edge server clock to eliminate sender skew.
        const stamped: TimelineAnchor = { ...cand, anchorWallMs: this.nowMs() };
        this.anchor = stamped;
        const wire = encodeTimelineAnchor(stamped);
        await this.ctx.storage.put("anchor", wire);
        this.broadcast(wire);
        return;
      }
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
      this.control = parsed.control;
      await this.ctx.storage.put("control", this.control);
      this.broadcastRoster();
    } else if (parsed.type === "buffering" && typeof parsed.buffering === "boolean") {
      att.buffering = parsed.buffering;
      ws.serializeAttachment(att);
      this.broadcastRoster();
    } else if (parsed.type === "chat" && typeof parsed.text === "string") {
      const text = parsed.text.replace(/[\u0000-\u001f\u007f]+/g, " ").trim().slice(0, MAX_CHAT_LEN);
      if (text) this.broadcast(JSON.stringify({ type: "chat", from: att.id, name: att.name, text, at: this.nowMs() }));
    } else if (parsed.type === "reaction" && typeof parsed.emoji === "string") {
      const emoji = parsed.emoji.trim().slice(0, 16);
      if (emoji) this.broadcast(JSON.stringify({ type: "reaction", from: att.id, emoji, at: this.nowMs() }));
    }
  }

  async onClose(ws: RoomSocket): Promise<void> {
    await this.ensureLoaded();
    const departing = ws.deserializeAttachment();
    const remaining = this.peers().filter((p) => p.ws !== ws);
    if (remaining.length === 0) {
      this.anchor = null;
      await this.ctx.storage.delete("anchor");
      return;
    }
    if (departing?.isHost && !remaining.some((p) => p.att.isHost)) {
      remaining[0].att.isHost = true;
      remaining[0].ws.serializeAttachment(remaining[0].att);
    }
    this.broadcastRoster();
  }
}

export class PartyRoomDO {
  private readonly core: PartyRoomCore;

  constructor(private readonly ctx: RoomContext) {
    this.core = new PartyRoomCore(ctx);
  }

  async fetch(request: Request): Promise<Response> {
    if (request.headers.get("Upgrade") !== "websocket") {
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }
    const id = request.headers.get("X-Polar-Peer-Id") ?? "";
    const name = request.headers.get("X-Polar-Peer-Name") ?? "Guest";
    const isGuest = request.headers.get("X-Polar-Peer-Guest") === "1";
    if (!id) return new Response("Missing identity", { status: 401 });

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

  async webSocketClose(ws: RoomSocket): Promise<void> {
    await this.core.onClose(ws);
  }

  async webSocketError(ws: RoomSocket): Promise<void> {
    await this.core.onClose(ws);
  }
}
