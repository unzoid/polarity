/** Hibernating Watch Party room. Socket attachments retain liveness and trailing scrubs. */

import { sanitizeDisplayName } from "./auth";
import {
  ANCHOR_WIRE_LEN,
  isSupersededBy,
  stampAnchor,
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
  joinedAt?: number;
  lastSeenMs?: number;
  probeSentAtMs?: number;
  pending?: { anchor: TimelineAnchor; due: number };
  lastInput?: Pick<TimelineAnchor, "epoch" | "seq">;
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
  setAlarm(at: number): Promise<void>;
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

export const PEER_TIMEOUT_MS = 60_000, PROBE_GRACE_MS = 15_000, EMPTY_GRACE_MS = 45_000;
const SEEN_WRITE_MS = 15_000;
const RATE_LIMITS = {
  social: { burst: 20, perSecond: 10 },
  control: { burst: 10, perSecond: 5 },
  ntp: { burst: 20, perSecond: 10 },
  anchor: { burst: 6, perSecond: 8 },
};
type Bucket = { tokens: number; lastMs: number };
type Peer = { ws: RoomSocket; att: PeerAttachment };
type Identity = Pick<PeerAttachment, "id" | "name" | "isGuest">;

export class PartyRoomCore {
  private anchor: TimelineAnchor | null = null;
  private control: "host" | "everyone" = "host";
  private emptyUntil: number | null = null;
  private alarmAt: number | null = null;
  private loadPromise: Promise<void> | null = null;
  private tail = Promise.resolve();
  private readonly replacedSockets = new WeakSet<RoomSocket>();
  private readonly rateLimits = new WeakMap<RoomSocket, Partial<Record<keyof typeof RATE_LIMITS, Bucket>>>();

  constructor(private readonly ctx: RoomContext, private readonly nowMs: () => number = Date.now) {}

  private ensureLoaded(): Promise<void> {
    this.loadPromise ??= this.loadFromStorage().catch((err) => {
      this.loadPromise = null;
      throw err;
    });
    return this.loadPromise;
  }

  private async loadFromStorage(): Promise<void> {
    const [saved, ctrl, emptyUntil] = await Promise.all([
      this.ctx.storage.get<Uint8Array>("anchor"),
      this.ctx.storage.get<"host" | "everyone">("control"),
      this.ctx.storage.get<number>("emptyUntil"),
    ]);
    if (saved) this.anchor = decodeTimelineAnchor(saved);
    if (ctrl === "host" || ctrl === "everyone") this.control = ctrl;
    this.emptyUntil = emptyUntil ?? null;
  }

  // Include membership changes and alarm callbacks in the same order as durable writes.
  private run<T>(fn: () => Promise<T>): Promise<T> {
    const result = this.tail.then(async () => {
      await this.ensureLoaded();
      return fn();
    });
    this.tail = result.then(() => {}, () => {});
    return result;
  }

  private peers(): Peer[] {
    const out: Peer[] = [];
    for (const ws of this.ctx.getWebSockets()) {
      if (this.replacedSockets.has(ws)) continue;
      const att = ws.deserializeAttachment();
      if (att && !att.replaced) out.push({ ws, att });
    }
    return out;
  }

  private remove({ ws, att }: Peer, reason?: string) {
    this.replacedSockets.add(ws);
    this.rateLimits.delete(ws);
    try {
      ws.serializeAttachment({ ...att, pending: undefined, isHost: false, buffering: false, replaced: true });
    } catch { /* Already closed. */ }
    if (reason) {
      try { ws.close(reason === "replaced" ? 4000 : 4001, reason); } catch { /* Already closed. */ }
    }
  }

  /** Returns the wait for one token, or zero when consumed. */
  private throttle(ws: RoomSocket, kind: keyof typeof RATE_LIMITS): number {
    const now = this.nowMs();
    const { burst, perSecond } = RATE_LIMITS[kind];
    const buckets = this.rateLimits.get(ws) ?? {};
    this.rateLimits.set(ws, buckets);
    const bucket = buckets[kind] ??= { tokens: burst, lastMs: now };
    bucket.tokens = Math.min(burst, bucket.tokens + Math.max(0, now - bucket.lastMs) * perSecond / 1000);
    bucket.lastMs = now;
    if (bucket.tokens < 1) return Math.ceil((1 - bucket.tokens) * 1000 / perSecond);
    bucket.tokens--;
    return 0;
  }

  private send(peer: Peer, data: string | Uint8Array): boolean {
    try {
      peer.ws.send(data);
      return true;
    } catch {
      this.remove(peer, "send_failed");
      return false;
    }
  }

  private async broadcast(data: string | Uint8Array, skip?: RoomSocket) {
    let changed = false;
    for (const peer of this.peers()) if (peer.ws !== skip && !this.send(peer, data)) changed = true;
    if (changed) await this.roster();
  }

  // A roster send can itself discover more broken peers. Each retry removes at least one.
  private async roster() {
    for (;;) {
      const peers = this.peers();
      if (!peers.length) {
        if (this.emptyUntil == null) {
          this.emptyUntil = this.nowMs() + EMPTY_GRACE_MS;
          await this.ctx.storage.put("emptyUntil", this.emptyUntil);
        }
        await this.schedule(this.emptyUntil);
        return;
      }
      if (!peers.some(({ att }) => att.isHost)) {
        const first = peers.reduce((a, b) => {
          const age = (a.att.joinedAt ?? 0) - (b.att.joinedAt ?? 0);
          return age < 0 || (age === 0 && a.att.id < b.att.id) ? a : b;
        });
        first.att.isHost = true;
        first.ws.serializeAttachment(first.att);
      }
      const members = peers.map(({ att: { id, name, isGuest, isHost, buffering } }) => ({ id, name, isGuest, isHost, buffering }));
      const wire = JSON.stringify({ type: "roster", control: this.control, members });
      if (peers.every((peer) => this.send(peer, wire))) return;
    }
  }

  // The DO has a single alarm. A pending scrub may bring it forward, never postpone a reaper.
  private async schedule(at: number) {
    if (this.alarmAt != null && this.alarmAt <= at) return;
    await this.ctx.storage.setAlarm(at);
    this.alarmAt = at;
  }

  private async clearEmpty() {
    if (this.emptyUntil == null) return;
    if (this.nowMs() >= this.emptyUntil) {
      await this.ctx.storage.delete("anchor");
      await this.ctx.storage.delete("control");
      this.anchor = null;
      this.control = "host";
    }
    await this.ctx.storage.delete("emptyUntil");
    this.emptyUntil = null;
  }

  alarm() {
    return this.run(async () => {
      this.alarmAt = null;
      const now = this.nowMs();
      const peers = this.peers();
      if (!peers.length && this.emptyUntil != null) {
        if (now >= this.emptyUntil) await this.clearEmpty();
        else await this.schedule(this.emptyUntil);
        return;
      }
      let changed = !peers.length;
      for (const peer of peers) {
        const { ws, att } = peer;
        if (att.lastSeenMs == null) {
          att.lastSeenMs = now; // Pre-upgrade socket.
          ws.serializeAttachment(att);
        } else if (att.probeSentAtMs != null) {
          if (now - att.probeSentAtMs >= PROBE_GRACE_MS) {
            this.remove(peer, "idle_timeout");
            changed = true;
          }
        } else if (now - att.lastSeenMs >= PEER_TIMEOUT_MS) {
          if (this.send(peer, '{"type":"ping"}')) {
            att.probeSentAtMs = now;
            ws.serializeAttachment(att);
          } else changed = true;
        }
      }
      if (changed) await this.roster();
      for (const { ws } of this.peers()) {
        // A previous flush could have evicted a socket or changed the host.
        const att = ws.deserializeAttachment();
        if (this.replacedSockets.has(ws) || !att?.pending || att.pending.due > now) continue;
        const cand = att.pending.anchor;
        if (att.isHost || this.control === "everyone") await this.publish({ ws, att }, cand, true);
        else {
          delete att.pending;
          ws.serializeAttachment(att);
        }
      }
      await this.schedulePeers();
    });
  }

  private async schedulePeers() {
    const peers = this.peers();
    if (peers.length) await this.schedule(Math.min(...peers.map(({ att }) =>
      Math.min(att.probeSentAtMs != null ? att.probeSentAtMs + PROBE_GRACE_MS : (att.lastSeenMs ?? this.nowMs()) + PEER_TIMEOUT_MS,
        att.pending?.due ?? Infinity))));
  }

  async canAcceptPeer(peerId: string): Promise<boolean> {
    await this.ensureLoaded();
    return this.peers().filter((p) => p.att.id !== peerId).length < MAX_ROOM_PEERS;
  }

  async attachPeer(ws: RoomSocket, peer: Identity) {
    return (await this.tryAttachPeer(ws, peer)) === "joined";
  }

  tryAttachPeer(ws: RoomSocket, peer: Identity) {
    return this.run<"joined" | "full" | "send_failed">(async () => {
      const peers = this.peers();
      const stale = peers.filter(({ att }) => att.id === peer.id);
      if (peers.length - stale.length >= MAX_ROOM_PEERS) return "full";
      await this.clearEmpty();
      for (const old of stale) {
        await this.finishScrub(old.att, old.ws);
        this.remove(old, "replaced");
      }
      const now = this.nowMs();
      const att: PeerAttachment = {
        ...peer, joinedAt: stale[0]?.att.joinedAt ?? now, lastSeenMs: now,
        isHost: stale.some((p) => p.att.isHost) || peers.length === stale.length, buffering: false, replaced: false,
      };
      this.ctx.acceptWebSocket(ws, [peer.id]);
      ws.serializeAttachment(att);
      if (this.anchor) this.send({ ws, att }, encodeTimelineAnchor(this.anchor));
      await this.roster();
      await this.schedulePeers();
      return this.replacedSockets.has(ws) ? "send_failed" : "joined";
    });
  }

  private async publish(peer: Peer, cand: TimelineAnchor, flushing = false) {
    const { ws, att } = peer;
    const rev = nextAuthoritativeRevision(this.anchor, cand);
    // A publisher may resume at the next room revision after a coalesced burst.
    // Reject skipped input numbers replayed out of order until it rebases.
    const replay = att.lastInput?.epoch === cand.epoch && cand.seq <= att.lastInput.seq &&
      cand.seq !== rev?.seq;
    if (!rev || replay || (!flushing && att.pending && !isSupersededBy(att.pending.anchor, cand))) {
      if (flushing) {
        delete att.pending;
        ws.serializeAttachment(att);
      }
      if (this.anchor && !this.send(peer, encodeTimelineAnchor(this.anchor))) await this.roster();
      return;
    }
    const wait = this.throttle(ws, "anchor");
    if (wait) {
      // Attachments survive hibernation between the last input and the trailing alarm.
      if (cand.epoch === rev.epoch && cand.seq === rev.seq) delete att.lastInput;
      att.pending = { anchor: cand, due: this.nowMs() + wait };
      ws.serializeAttachment(att);
      await this.schedule(att.pending.due);
      return;
    }
    await this.commitAnchor(cand, rev, ws);
  }

  private async finishScrub(att: PeerAttachment, departing: RoomSocket) {
    if (!att.pending || (!att.isHost && this.control !== "everyone")) return;
    const rev = nextAuthoritativeRevision(this.anchor, att.pending.anchor);
    if (rev) await this.commitAnchor(att.pending.anchor, rev, departing, true);
  }

  private async commitAnchor(cand: TimelineAnchor, rev: Pick<TimelineAnchor, "epoch" | "seq">, publisher: RoomSocket, departing = false) {
    const stamped = stampAnchor(this.anchor, cand, rev, this.nowMs());
    const wire = encodeTimelineAnchor(stamped);
    await this.ctx.storage.put("anchor", wire);
    this.anchor = stamped;
    // Every pending scrub was derived from the previous anchor. A commit
    // supersedes all of them, including inputs with larger client counters.
    for (const { ws, att } of this.peers()) {
      const skipped = ws === publisher && cand.epoch === rev.epoch && cand.seq > rev.seq && cand.seq - rev.seq <= 1024n;
      if (!att.pending && !att.lastInput && !skipped) continue;
      delete att.pending;
      if (skipped) att.lastInput = { epoch: cand.epoch, seq: cand.seq };
      else delete att.lastInput;
      ws.serializeAttachment(att);
    }
    await this.broadcast(wire, departing ? publisher : undefined);
  }

  onMessage(ws: RoomSocket, msg: string | ArrayBuffer | Uint8Array) {
    const received = this.nowMs();
    return this.run(async () => {
      if (this.replacedSockets.has(ws)) return;
      const att = ws.deserializeAttachment();
      if (!att || att.replaced) return;
      if (att.lastSeenMs == null || received - att.lastSeenMs > SEEN_WRITE_MS || att.probeSentAtMs != null) {
        att.lastSeenMs = received;
        delete att.probeSentAtMs;
        ws.serializeAttachment(att);
      }
      if (this.alarmAt == null) await this.schedulePeers();
      const peer = { ws, att };
      if (typeof msg !== "string") {
        const bytes = msg instanceof Uint8Array ? msg : new Uint8Array(msg);
        if (bytes.byteLength === NTP_WIRE_LEN) {
          const req = decodeNtpPacket(bytes);
          if (req && !this.throttle(ws, "ntp") && !this.send(peer, encodeNtpPacket(req.t1, received, this.nowMs()))) await this.roster();
        } else if (bytes.byteLength === ANCHOR_WIRE_LEN && (att.isHost || this.control === "everyone")) {
          const cand = decodeTimelineAnchor(bytes);
          if (cand) await this.publish(peer, cand);
        }
        return;
      }
      if (msg.length > MAX_TEXT_FRAME_BYTES || textEnc.encode(msg).byteLength > MAX_TEXT_FRAME_BYTES) return;
      let parsed: Record<string, unknown>;
      try {
        const v: unknown = JSON.parse(msg);
        if (!v || typeof v !== "object") return;
        parsed = v as Record<string, unknown>;
      } catch {
        return;
      }

      if (parsed.type === "rules" && att.isHost && (parsed.control === "host" || parsed.control === "everyone")) {
        if (this.control === parsed.control || this.throttle(ws, "control")) return;
        await this.ctx.storage.put("control", parsed.control);
        this.control = parsed.control;
        if (this.control === "host") {
          for (const peer of this.peers()) {
            if (peer.att.isHost || !peer.att.pending) continue;
            delete peer.att.pending;
            peer.ws.serializeAttachment(peer.att);
          }
        }
        await this.roster();
      } else if (parsed.type === "buffering" && typeof parsed.buffering === "boolean") {
        if (att.buffering === parsed.buffering || (parsed.buffering && this.throttle(ws, "control"))) return;
        att.buffering = parsed.buffering;
        ws.serializeAttachment(att);
        await this.roster();
      } else if (parsed.type === "chat" && typeof parsed.text === "string" && !this.throttle(ws, "social")) {
        const text = sanitizeCodePoints(parsed.text, MAX_CHAT_LEN, " ");
        if (text) await this.broadcast(JSON.stringify({ type: "chat", from: att.id, name: att.name, text, at: this.nowMs() }));
      } else if (parsed.type === "reaction" && typeof parsed.emoji === "string" && !this.throttle(ws, "social")) {
        const emoji = sanitizeCodePoints(parsed.emoji, MAX_REACTION_LEN, "");
        if (emoji) await this.broadcast(JSON.stringify({ type: "reaction", from: att.id, emoji, at: this.nowMs() }));
      }
    });
  }

  onClose(ws: RoomSocket) {
    return this.run(async () => {
      if (this.replacedSockets.has(ws)) return;
      const att = ws.deserializeAttachment();
      if (!att || att.replaced) return;
      this.remove({ ws, att });
      // Normal close can race the last refill. Finish the accepted input before
      // electing a successor or starting the empty-room grace period.
      await this.finishScrub(att, ws);
      await this.roster();
    });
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
    const result = await this.core.tryAttachPeer(pair[1], { id, name, isGuest });
    if (result === "full") return new Response("Room full", { status: 429 });
    if (result === "send_failed") return new Response("WebSocket send failed", { status: 503 });
    return new Response(null, { status: 101, webSocket: pair[0] } as ResponseInit);
  }

  alarm() { return this.core.alarm(); }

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
