import type { FriendPresence, FriendPrivacy } from "../account/backend";
import { t } from "../i18n";
import { contentType, isRecord } from "../parse";

export const FRIEND_CODE_LENGTH = 8;
const CODE_CHARS = /[^2-9A-HJ-NP-Z]/g;
const ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const PARTY = /^[A-Z0-9]{6}$/;

export const normalizeFriendCode = (input: string) =>
  (input.trim().split(/[/=]/).pop() ?? "").toUpperCase().replace(CODE_CHARS, "").slice(0, FRIEND_CODE_LENGTH);

export const formatFriendCode = (code: string) => (code.length === FRIEND_CODE_LENGTH ? `${code.slice(0, 4)}-${code.slice(4)}` : code);
export const isProfileId = (x: string) => ID.test(x);

function text(x: unknown, max: number): string | undefined {
  if (typeof x !== "string") return undefined;
  const s = x.replace(/[\u0000-\u001f\u007f]+/g, " ").trim();
  return s ? s.slice(0, max) : undefined;
}

const mediaId = (x: unknown) =>
  typeof x === "string" && x.length > 0 && x.length <= 200 && /^[^\s\u0000-\u001f\u007f]+$/.test(x) ? x : undefined;

export function parseFriendPresence(x: unknown, friendId: string): FriendPresence | undefined {
  if (!isRecord(x) || x.id !== friendId) return undefined;
  const out: FriendPresence = { id: friendId, seq: Number.isSafeInteger(x.seq) && (x.seq as number) > 0 ? (x.seq as number) : 0 };
  if (typeof x.party === "string" && PARTY.test(x.party)) out.party = x.party;
  if (isRecord(x.watching)) {
    const type = contentType(x.watching.type), metaId = mediaId(x.watching.metaId), title = text(x.watching.title, 120), label = text(x.watching.label, 60);
    if (type && metaId && title) out.watching = { type, metaId, title, ...(label ? { label } : {}) };
  }
  return out;
}

export function friendFromState(state: Record<string, unknown[]>, friendId: string): FriendPresence | null {
  const metas = state[friendId];
  if (!Array.isArray(metas)) return null;
  let newest: FriendPresence | null = null;
  for (const meta of metas) {
    const p = parseFriendPresence(meta, friendId);
    if (p && (!newest || p.seq >= newest.seq)) newest = p;
  }
  return newest;
}

export function parseInvite(x: unknown): { from: string; party: string } | undefined {
  if (!isRecord(x) || typeof x.from !== "string" || !ID.test(x.from) || typeof x.party !== "string" || !PARTY.test(x.party)) return undefined;
  return { from: x.from, party: x.party };
}

export const ownPresence = (id: string, seq: number, privacy: FriendPrivacy, party: string | null, watching: FriendPresence["watching"] | null): FriendPresence | null =>
  privacy.online ? { id, seq, ...(privacy.join && party ? { party } : {}), ...(privacy.watching && watching ? { watching } : {}) } : null;

export function samePresence(a: FriendPresence | null, b: FriendPresence | null) {
  if (!a || !b) return a === b;
  const w = (p: FriendPresence) => (p.watching ? [p.watching.type, p.watching.metaId, p.watching.title, p.watching.label ?? ""].join("\n") : "");
  return a.id === b.id && a.party === b.party && w(a) === w(b);
}

export function friendStatus(p: FriendPresence | null | undefined): string {
  if (!p) return t("social.offline");
  const what = p.watching ? [p.watching.title, p.watching.label].filter(Boolean).join(" · ") : "";
  return p.party
    ? what ? t("social.inWatchPartyWatching", { title: what }) : t("social.inWatchParty")
    : what ? t("social.watchingNow", { title: what }) : t("social.online");
}

export const friendRank = (p: FriendPresence | null | undefined) => (!p ? 3 : p.party ? 0 : p.watching ? 1 : 2);
export const joiningText = (party: { knocking: boolean; rules: { approve?: boolean } } | null) =>
  !party?.knocking ? null : party.rules.approve ? t("social.party.waitingHost") : t("social.party.joining");
