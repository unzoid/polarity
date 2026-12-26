import { t } from "../i18n";
import { createListeners } from "../store";

export const JOIN_TOKEN_MS = 10 * 60_000, PENDING_MAX = 3, ASK_MS = 2 * 60_000, SEEN_MS = 10_000;
const [NAME_MAX, HEARD_MAX] = [40, 500];

export type JoinMode = "nobody" | "ask" | "anyone";
export type JoinRefusal = "declined" | "locked" | "busy" | "closed" | "expired";
export type AskProgress = "asking" | "waiting";
export interface JoinRequest { id: string; name: string; }
export interface JoinChannel { send(message: Record<string, unknown>): void; close(): void; }
export interface DeskRoom { code: string | null; locked: boolean; }
export interface JoinDeps {
  connect(topic: string, onMessage: (message: Record<string, unknown>) => void, onReady: () => void, onClose?: () => void): JoinChannel;
  randomBytes(n: number): Uint8Array; newId(): string; after(fn: () => void, ms: number): () => void; subtle: SubtleCrypto;
}
export const REFUSALS: Record<JoinRefusal, string> = {
  get declined() { return t("social.party.discord.declined"); },
  get locked() { return t("social.party.discord.locked"); },
  get busy() { return t("social.party.discord.busy"); },
  get closed() { return t("social.party.discord.closed"); },
  get expired() { return t("social.party.discord.expired"); },
};

interface PublicKey { x: string; y: string; }
type JoinMessage = { t: "ask"; id: string; name: string; key: PublicKey } | { t: "seen" | "ok" | "no"; to: string; key: PublicKey; iv: string; box: string };

const enc = new TextEncoder(), dec = new TextDecoder();
const KEY_PART = /^[A-Za-z0-9_-]{43}$/, ID = /^[A-Za-z0-9-]{8,64}$/, ECDH = { name: "ECDH", namedCurve: "P-256" } as const;
const b64url = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const fromB64url = (text: string) => Uint8Array.from(atob(text.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const sha256Half = async (subtle: SubtleCrypto, input: string) => new Uint8Array(await subtle.digest("SHA-256", enc.encode(input))).slice(0, 16);
const fingerprint = (subtle: SubtleCrypto, key: PublicKey) => sha256Half(subtle, `polarity-join-key:${key.x}.${key.y}`);
const sameBytes = (a: Uint8Array, b: Uint8Array) => a.length === b.length && a.every((x, i) => x === b[i]);

export const isJoinToken = (text: string) => KEY_PART.test(text);
export const joinTopic = async (subtle: SubtleCrypto, token: string) =>
  Array.from(await sha256Half(subtle, `polarity-join:${token}`), (b) => b.toString(16).padStart(2, "0")).join("");

async function keyPair(subtle: SubtleCrypto) {
  const pair = (await subtle.generateKey(ECDH, false, ["deriveKey"])) as CryptoKeyPair;
  const jwk = await subtle.exportKey("jwk", pair.publicKey);
  return { pair, pub: { x: jwk.x!, y: jwk.y! } };
}
async function sharedKey(subtle: SubtleCrypto, mine: CryptoKey, theirs: PublicKey) {
  const pub = await subtle.importKey("jwk", { kty: "EC", crv: "P-256", x: theirs.x, y: theirs.y, ext: true }, ECDH, false, []);
  return subtle.deriveKey({ name: "ECDH", public: pub }, mine, { name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

const str = (v: unknown, max: number) => (typeof v === "string" && v.length <= max ? v : null);
const keyOf = (v: unknown): PublicKey | null => {
  const k = v as Partial<PublicKey> | null;
  return k && typeof k === "object" && KEY_PART.test(String(k.x)) && KEY_PART.test(String(k.y)) ? { x: k.x!, y: k.y! } : null;
};
const cleanName = (v: unknown) => (typeof v === "string" ? v : "").replace(/[\p{Cc}\p{Cf}]/gu, "").trim().slice(0, NAME_MAX) || t("social.party.someone");

export function parseJoinMessage(raw: Record<string, unknown>): JoinMessage | null {
  const key = raw && typeof raw === "object" ? keyOf(raw.key) : null;
  if (!key) return null;
  if (raw.t === "ask") { const id = str(raw.id, 64); return id && ID.test(id) ? { t: "ask", id, name: cleanName(raw.name), key } : null; }
  if (raw.t === "seen" || raw.t === "ok" || raw.t === "no") {
    const [to, iv, box] = [str(raw.to, 64), str(raw.iv, 16), str(raw.box, 128)];
    return to && iv && box ? { t: raw.t, to, key, iv, box } : null;
  }
  return null;
}

export function createJoinDesk(deps: JoinDeps, room: () => DeskRoom, mode: () => JoinMode) {
  interface Live { token: string; pair: CryptoKeyPair; pub: PublicKey; channel: JoinChannel; ready: boolean; retired: boolean; closed: boolean; sending: number; }
  interface Pending extends JoinRequest { key: CryptoKey; live: Live; expire: () => void; }
  const RECONNECT_BASE_MS = 1000, RECONNECT_MAX_MS = 30_000;
  let live: Live[] = [], pending: Pending[] = [], current: string | null = null, stopRotation: (() => void) | null = null;
  let stopped = false, heardInTurn = Promise.resolve(), rotateGen = 0, reconnectAttempt = 0;
  const listeners = createListeners(), heard = new Set<string>(), retiring = new Set<Live>();

  function maybeCloseRetired(l: Live) {
    if (!l.retired || l.closed || l.sending > 0 || pending.some((p) => p.live === l)) return;
    l.closed = true;
    retiring.delete(l);
    l.channel.close();
  }
  function dropClosed(l: Live) {
    if (stopped || l.closed) return;
    l.closed = true;
    l.retired = true;
    l.ready = false;
    live = live.filter((x) => x !== l);
    retiring.delete(l);
    l.channel.close();
    const dropped = pending.filter((p) => p.live === l);
    if (dropped.length) {
      dropped.forEach((p) => p.expire());
      pending = pending.filter((p) => p.live !== l);
    }
    if (current === l.token) {
      current = null;
      stopRotation?.();
      const wait = Math.min(RECONNECT_BASE_MS * 2 ** reconnectAttempt, RECONNECT_MAX_MS);
      reconnectAttempt = Math.min(reconnectAttempt + 1, 10);
      stopRotation = deps.after(rotate, wait);
    }
    listeners.emit();
  }
  function rotate() {
    if (stopped) return;
    stopRotation?.();
    stopRotation = null;
    for (const l of live.slice(0, -1)) {
      l.retired = true;
      if (l.sending > 0 || pending.some((p) => p.live === l)) retiring.add(l);
      else maybeCloseRetired(l);
    }
    live = live.slice(-1);
    const myGen = ++rotateGen;
    void (async () => {
      const { pair, pub } = await keyPair(deps.subtle), bytes = new Uint8Array(32);
      bytes.set(deps.randomBytes(16));
      bytes.set(await fingerprint(deps.subtle, pub), 16);
      const token = b64url(bytes), topic = await joinTopic(deps.subtle, token);
      if (stopped || myGen !== rotateGen) return;
      current = token;
      const l: Live = { token, pair, pub, channel: null as unknown as JoinChannel, ready: false, retired: false, closed: false, sending: 0 };
      l.channel = deps.connect(
        `join-${topic}`,
        (m) => void (heardInTurn = heardInTurn.then(() => hear(l, m)).catch(() => {})),
        () => {
          if (stopped || l.closed || l.retired) return;
          reconnectAttempt = 0;
          if (!l.ready) { l.ready = true; listeners.emit(); }
        },
        () => dropClosed(l),
      );
      live.push(l);
    })();
    stopRotation = deps.after(rotate, JOIN_TOKEN_MS);
  }
  async function reply(l: Live, to: string, key: CryptoKey, text: string) {
    if (l.closed) return;
    l.sending++;
    try {
      const iv = deps.randomBytes(12);
      const box = new Uint8Array(await deps.subtle.encrypt({ name: "AES-GCM", iv: iv as BufferSource }, key, enc.encode(text)));
      if (!l.closed) l.channel.send({ t: text.split(":")[0], to, key: l.pub, iv: b64url(iv), box: b64url(box) });
    } finally {
      l.sending--;
      maybeCloseRetired(l);
    }
  }
  const letIn = async (l: Live, to: string, key: CryptoKey) => { if (!stopped) await reply(l, to, key, room().code ? `ok:${room().code}` : "no:closed"); };
  async function hear(l: Live, raw: Record<string, unknown>) {
    const msg = parseJoinMessage(raw);
    if (stopped || l.retired || l.closed || msg?.t !== "ask" || heard.has(msg.id)) return;
    if (pending.some((p) => p.id === msg.id)) return;
    if (heard.size >= HEARD_MAX) heard.delete(heard.values().next().value!);
    heard.add(msg.id);
    l.sending++;
    try {
      let key: CryptoKey;
      try { key = await sharedKey(deps.subtle, l.pair.privateKey, msg.key); } catch { return; }
      if (stopped || l.retired || l.closed) return;
      const [r, m] = [room(), mode()];
      const denial = !r.code || m === "nobody" ? "closed" : r.locked ? "locked" : pending.length >= PENDING_MAX ? "busy" : null;
      if (denial) return await reply(l, msg.id, key, `no:${denial}`);
      await reply(l, msg.id, key, "seen");
      if (stopped || l.closed) return;
      if (m === "anyone") return await letIn(l, msg.id, key);
      if (l.retired) retiring.add(l);
      pending = [...pending, { id: msg.id, name: msg.name, key, live: l, expire: deps.after(() => answer(msg.id, false), ASK_MS) }];
      listeners.emit();
    } finally {
      l.sending--;
      maybeCloseRetired(l);
    }
  }
  function answer(id: string, allow: boolean) {
    const p = pending.find((x) => x.id === id);
    if (!p) return;
    p.expire();
    pending = pending.filter((x) => x !== p);
    listeners.emit();
    if (!allow) void reply(p.live, id, p.key, "no:declined");
    else if (room().locked) void reply(p.live, id, p.key, "no:locked");
    else void letIn(p.live, id, p.key);
  }

  rotate();
  return {
    token: () => (current && live.some((l) => l.token === current && l.ready) ? current : null),
    requests: (): JoinRequest[] => pending.map(({ id, name }) => ({ id, name })),
    answer,
    subscribe: listeners.subscribe,
    stop() {
      stopped = true;
      stopRotation?.();
      stopRotation = null;
      const closing = pending.map((p) => (p.expire(), reply(p.live, p.id, p.key, "no:closed")));
      const channels = [...live, ...retiring];
      pending = []; live = []; retiring.clear(); current = null;
      void Promise.allSettled(closing).then(() => channels.forEach((l) => {
        if (!l.closed) { l.closed = true; l.channel.close(); }
      }));
      listeners.emit();
    },
  };
}

export type JoinDesk = ReturnType<typeof createJoinDesk>;

export function askToJoin(deps: JoinDeps, token: string, name: string, progress?: (p: AskProgress) => void): { done: Promise<string>; cancel: () => void } {
  let cancel = () => {};
  const done = new Promise<string>((resolve, reject) => {
    if (!isJoinToken(token)) return reject(new Error(REFUSALS.expired));
    const id = deps.newId(), stops: (() => void)[] = [];
    let channel: JoinChannel | null = null, over = false, asked = false, stopSeen = () => {}, inTurn = Promise.resolve();
    const finish = (fn: () => void) => { if (!over) { over = true; stops.forEach((s) => s()); channel?.close(); fn(); } };
    const fail = (msg: string) => finish(() => reject(new Error(msg)));
    cancel = () => fail("cancelled");
    progress?.("asking");
    void (async () => {
      const [{ pair, pub }, topic] = await Promise.all([keyPair(deps.subtle), joinTopic(deps.subtle, token)]);
      const desk = fromB64url(token).slice(16);
      if (over) return;
      channel = deps.connect(
        `join-${topic}`,
        (raw) => {
          const msg = parseJoinMessage(raw);
          if (!msg || msg.t === "ask" || msg.to !== id || over) return;
          inTurn = inTurn.then(async () => {
            if (!sameBytes(await fingerprint(deps.subtle, msg.key), desk)) return;
            const key = await sharedKey(deps.subtle, pair.privateKey, msg.key);
            const text = dec.decode(await deps.subtle.decrypt({ name: "AES-GCM", iv: fromB64url(msg.iv) as BufferSource }, key, fromB64url(msg.box) as BufferSource));
            const rest = text.slice(msg.t.length + 1);
            if (over || text.split(":")[0] !== msg.t) return;
            if (msg.t === "seen") { stopSeen(); progress?.("waiting"); stops.push(deps.after(() => fail(REFUSALS.declined), ASK_MS + SEEN_MS)); }
            else if (msg.t === "no") { if (Object.hasOwn(REFUSALS, rest)) fail(REFUSALS[rest as JoinRefusal]); }
            else if (rest) finish(() => resolve(rest));
          }).catch(() => {});
        },
        () => {
          if (asked || over) return;
          asked = true;
          channel?.send({ t: "ask", id, name: cleanName(name), key: pub });
          stopSeen = deps.after(() => fail(REFUSALS.expired), SEEN_MS);
          stops.push(() => stopSeen());
        },
        () => { void inTurn.then(() => fail(REFUSALS.closed)); },
      );
      stops.push(deps.after(() => !asked && fail(REFUSALS.expired), 2 * SEEN_MS));
    })().catch(() => fail(REFUSALS.expired));
  });
  return { done, cancel: () => cancel() };
}
