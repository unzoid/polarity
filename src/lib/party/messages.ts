import { normalizeAvatar } from "../account/avatars";
import type { PartyPresence } from "../account/backend";
import { isFileId } from "../localFiles/ids";
import { isRecord } from "../parse";
import type { ContentType } from "../types";
import { checkLink, isLinkId, linkId } from "./links";

export interface StreamHint { release?: string; }
export interface PartyMedia { type: ContentType; metaId: string; videoId: string; label?: string; hint?: StreamHint; url?: string; }
export interface Timeline { v: number; by: string; media: PartyMedia; paused: boolean; held: boolean; position: number; lag: number; }
export interface RoomRules { v: number; host: string | null; locked: boolean; control: "everyone" | "host"; wait: boolean; stall: boolean; approve: boolean; out: string[]; }

export const DEFAULT_RULES: RoomRules = { v: 0, host: null, locked: false, control: "everyone", wait: true, stall: false, approve: false, out: [] };
export type Refusal = "locked" | "denied";
export const PARTY_REACTIONS = ["🔥", "😂", "😱", "😭", "❤️", "👏"] as const;
export type PartyReactionEmoji = (typeof PARTY_REACTIONS)[number];
export const OUT_MAX = 50, LAG_MAX = 5, V_JUMP_MAX = 50;

type MsgOf<T extends string, P = object> = T extends unknown ? { t: T; from: string } & P : never;
export type PartyMessage =
  | { t: "ping"; from: string; sent: number; seq?: number; v?: number; by?: string }
  | MsgOf<"hello" | "bye" | "end">
  | { t: "state"; from: string; tl: Timeline; no?: Pick<Timeline, "v" | "by"> }
  | { t: "rules"; from: string; rules: RoomRules }
  | MsgOf<"admit" | "kick" | "presence", { to: string }>
  | { t: "refuse"; from: string; to: string; why: Refusal }
  | { t: "at"; from: string; videoId: string; position: number; paused: boolean; lag: number; stalled?: boolean; seq?: number }
  | { t: "react"; from: string; emoji: PartyReactionEmoji }
  | { t: "chat"; from: string; id: string; text: string };

const [ID_MAX, NAME_MAX, MEDIA_ID_MAX, LABEL_MAX, RELEASE_MAX, POSITION_MAX] = [64, 40, 200, 120, 300, 7 * 24 * 3600];

const text = (x: unknown, max: number): string | undefined => {
  if (typeof x !== "string") return undefined;
  const s = x.replace(/[\u0000-\u001f\u007f]+/g, " ").trim();
  return s ? s.slice(0, max) : undefined;
};
const id = (x: unknown): string | undefined => (typeof x === "string" && x.length > 0 && x.length <= ID_MAX && /^[\w-]+$/.test(x) ? x : undefined);
const mediaId = (x: unknown): string | undefined => (typeof x === "string" && x.length > 0 && x.length <= MEDIA_ID_MAX && /^[^\s\u0000-\u001f\u007f]+$/.test(x) ? x : undefined);
const finite = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x);
const posInt = (x: unknown): number | undefined => (Number.isSafeInteger(x) && (x as number) > 0 ? (x as number) : undefined);
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));
const clampLag = (x: unknown) => (finite(x) ? clamp(x, 0, LAG_MAX) : 0);

export function parseMedia(x: unknown): PartyMedia | undefined {
  if (!isRecord(x) || (x.type !== "movie" && x.type !== "series")) return undefined;
  const [metaId, videoId] = [mediaId(x.metaId), mediaId(x.videoId)];
  if (!metaId || !videoId || isFileId(metaId) || isFileId(videoId)) return undefined;
  const media: PartyMedia = { type: x.type, metaId, videoId };
  if (x.url !== undefined) {
    const link = typeof x.url === "string" ? checkLink(x.url) : undefined;
    if (!link?.ok || link.url !== x.url || videoId !== linkId(link.url) || metaId !== videoId) return undefined;
    media.url = link.url;
  } else if (isLinkId(metaId) || isLinkId(videoId)) return undefined;
  const label = text(x.label, LABEL_MAX);
  if (label) media.label = label;
  const release = isRecord(x.hint) ? text(x.hint.release, RELEASE_MAX) : undefined;
  if (release) media.hint = { release };
  return media;
}

export function parseTimeline(x: unknown): Timeline | undefined {
  if (!isRecord(x)) return undefined;
  const [v, by, media] = [posInt(x.v), id(x.by), parseMedia(x.media)];
  if (!v || !by || !media || typeof x.paused !== "boolean" || typeof x.held !== "boolean" || !finite(x.position)) return undefined;
  return { v, by, media, paused: x.paused, held: x.held, position: clamp(x.position, 0, POSITION_MAX), lag: clampLag(x.lag) };
}

export function parseRules(x: unknown): RoomRules | undefined {
  if (!isRecord(x)) return undefined;
  const v = posInt(x.v), host = x.host === null ? null : id(x.host);
  if (!v || host === undefined || !Array.isArray(x.out) || typeof x.locked !== "boolean" || typeof x.wait !== "boolean" || typeof x.approve !== "boolean") return undefined;
  if ((x.control !== "everyone" && x.control !== "host") || (x.stall !== undefined && typeof x.stall !== "boolean")) return undefined;
  return { v, host, locked: x.locked, control: x.control, wait: x.wait, stall: x.stall === true, approve: x.approve, out: [...new Set(x.out.map(id).filter((o): o is string => !!o))].slice(-OUT_MAX) };
}

type MsgParser = (from: string, x: Record<string, unknown>) => PartyMessage | null;
const bare = (t: "hello" | "bye" | "end"): MsgParser => (from) => ({ t, from });
const targeted = (t: "admit" | "kick" | "presence"): MsgParser => (from, x) => { const to = id(x.to); return to ? { t, from, to } : null; };

const PARSERS: Record<string, MsgParser> = {
  hello: bare("hello"), bye: bare("bye"), end: bare("end"),
  admit: targeted("admit"), kick: targeted("kick"), presence: targeted("presence"),
  ping: (from, x) => {
    if (!finite(x.sent)) return null;
    const seq = posInt(x.seq), v = posInt(x.v), by = id(x.by);
    return { t: "ping", from, sent: x.sent, ...(seq && { seq }), ...(v && by && { v, by }) };
  },
  state: (from, x) => {
    const tl = parseTimeline(x.tl);
    if (!tl) return null;
    const no = isRecord(x.no) ? { v: posInt(x.no.v), by: id(x.no.by) } : null;
    return no?.v && no.by ? { t: "state", from, tl, no: { v: no.v, by: no.by } } : { t: "state", from, tl };
  },
  rules: (from, x) => { const rules = parseRules(x.rules); return rules ? { t: "rules", from, rules } : null; },
  refuse: (from, x) => { const to = id(x.to); return to && (x.why === "locked" || x.why === "denied") ? { t: "refuse", from, to, why: x.why } : null; },
  at: (from, x) => {
    const videoId = mediaId(x.videoId);
    if (!videoId || !finite(x.position) || typeof x.paused !== "boolean") return null;
    const seq = posInt(x.seq);
    return { t: "at", from, videoId, ...(seq && { seq }), position: clamp(x.position, 0, POSITION_MAX), paused: x.paused, lag: clampLag(x.lag), ...(typeof x.stalled === "boolean" ? { stalled: x.stalled } : {}) };
  },
  react: (from, x) => (typeof x.emoji === "string" && (PARTY_REACTIONS as readonly string[]).includes(x.emoji) ? { t: "react", from, emoji: x.emoji as PartyReactionEmoji } : null),
  chat: (from, x) => { const [msgId, body] = [id(x.id), text(x.text, 240)]; return msgId && body ? { t: "chat", from, id: msgId, text: body } : null; },
};

export function parseMessage(x: unknown): PartyMessage | null {
  if (!isRecord(x) || typeof x.t !== "string") return null;
  const from = id(x.from);
  return from && Object.hasOwn(PARSERS, x.t) ? PARSERS[x.t](from, x) : null;
}

export function parseMember(x: unknown, key?: string): PartyPresence | undefined {
  if (!isRecord(x)) return undefined;
  const memberId = id(x.id);
  if (!memberId || (key !== undefined && key !== memberId) || !finite(x.joinedAt)) return undefined;
  const seq = posInt(x.seq);
  return {
    id: memberId, name: text(x.name, NAME_MAX) ?? "Guest", avatar: normalizeAvatar(typeof x.avatar === "string" ? x.avatar : ""),
    joinedAt: x.joinedAt, waiting: x.waiting === true,
    ...(x.away === true && { away: true }), ...(x.buffering === true && { buffering: true }),
    ...(x.knock === true && { knock: true }), ...(seq && { seq }), ...(id(x.who) && { who: id(x.who) }),
  };
}

export function parsePresence(state: Record<string, unknown[]>): PartyPresence[] {
  const members: PartyPresence[] = [];
  for (const [key, metas] of Object.entries(state)) {
    if (!Array.isArray(metas)) continue;
    let newest: PartyPresence | undefined;
    for (const meta of metas) {
      const m = parseMember(meta, key);
      if (m && (!newest || (m.seq ?? 0) >= (newest.seq ?? 0))) newest = m;
    }
    if (newest) members.push(newest);
  }
  return members;
}

export function takesOver(
  cur: Pick<Timeline, "v" | "by"> | null, tl: Timeline,
  members: readonly { id: string }[] | null, hostId: string | null, hostOnly = false,
) {
  if ((members && !members.some((m) => m.id === tl.by)) || (hostOnly && hostId && tl.by !== hostId)) return false;
  if (!cur) return true;
  if (tl.v < cur.v || (tl.v === cur.v && tl.by <= cur.by)) return false;
  return tl.v - cur.v <= V_JUMP_MAX || tl.by === hostId;
}

export const roundTrip = (sent: number, now: number) => {
  const rtt = now - sent;
  return rtt >= 0 && rtt <= LAG_MAX * 2000 ? rtt : undefined;
};
