import {
  AccountError, type AccountBackend, type AccountUser, type FriendEntry, type FriendPresence, type FriendSettings,
  type FriendsHandlers, type PartyHandlers, type PartyPresence, type Passkey, type Profile,
} from "../../account/backend";
import { normalizeAvatar } from "../../account/avatars";
import { normalizeTvCode, type TvClaim } from "../../account/tvSignIn";
import { NO_LOCK, type ProfileLock } from "../../account/profileLock";

/** Stand-in account backend for fake.html (`?account=1` / `?account=signed-out`, `?friends=1` / `new`). */
type Member = { key: string; handlers: PartyHandlers; presence: PartyPresence };
type BusMessage =
  | { code: string; kind: "m"; message: Record<string, unknown> }
  | { code: string; kind: "p"; key: string; presence: PartyPresence | null }
  | { code: string; kind: "who" };

const rooms = new Map<string, Set<Member>>();
const remote = new Map<string, Map<string, PartyPresence>>();
const page = Math.random().toString(36).slice(2);
let nextMember = 0;

const bus = typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel("polar-fake-party");
const soon = (fn: () => void) => void setTimeout(fn, 0);
const post = (m: BusMessage) => bus?.postMessage(m);
const deliver = (code: string, message: Record<string, unknown>) => rooms.get(code)?.forEach((m) => soon(() => m.handlers.onMessage(message)));

function announce(code: string) {
  const room = rooms.get(code);
  if (!room) return;
  const all = [...[...room].map((m) => m.presence), ...(remote.get(code)?.values() ?? [])];
  room.forEach((m) => soon(() => m.handlers.onPresence(all)));
}

if (bus) {
  bus.onmessage = ({ data }: MessageEvent<BusMessage>) => {
    if (data.kind === "m") return deliver(data.code, data.message);
    if (data.kind === "who") return rooms.get(data.code)?.forEach((m) => post({ code: data.code, kind: "p", key: m.key, presence: m.presence }));
    const there = remote.get(data.code) ?? new Map<string, PartyPresence>();
    remote.set(data.code, there);
    if (data.presence) there.set(data.key, data.presence);
    else there.delete(data.key);
    announce(data.code);
  };
  addEventListener("pagehide", () => rooms.forEach((room, code) => room.forEach((m) => post({ code, kind: "p", key: m.key, presence: null }))));
}

const SAM = "00000000-0000-4000-8000-00000000005a";
const ALEX = "00000000-0000-4000-8000-0000000000a1";
const KAI = "00000000-0000-4000-8000-0000000000ca";
const SAM_PARTY = "SAMPTY";
const people: Record<string, Omit<FriendEntry, "state" | "incoming">> = {
  [SAM]: { id: SAM, name: "Sam", avatar: normalizeAvatar("lagoon") },
  [ALEX]: { id: ALEX, name: "Alex", avatar: normalizeAvatar("coral") },
  [KAI]: { id: KAI, name: "Kai", avatar: normalizeAvatar("dusk") },
};
const online: Record<string, FriendPresence> = {
  [SAM]: { id: SAM, seq: 1, party: SAM_PARTY, watching: { type: "movie", metaId: "tt0000001", title: "Big Buck Bunny" } },
  [ALEX]: { id: ALEX, seq: 1 },
};
const FRIENDS_ON: FriendSettings = { code: "FAKE2345", online: true, watching: true, join: true };
const friendsParam = new URLSearchParams(location.search).get("friends");
let friendSettings: FriendSettings | null = friendsParam && friendsParam !== "new" ? { ...FRIENDS_ON } : null;
let friendsChosen = friendsParam !== "new";
let friendList: FriendEntry[] = [
  { ...people[SAM], state: "accepted", incoming: false },
  { ...people[ALEX], state: "pending", incoming: true },
];
let friendHandlers: FriendsHandlers | null = null;
const setState = (id: string, patch: Partial<FriendEntry> | null) => {
  friendList = patch ? friendList.map((f) => (f.id === id ? { ...f, ...patch } : f)) : friendList.filter((f) => f.id !== id);
};
(globalThis as { __polarFakeFriendInvite?: () => void }).__polarFakeFriendInvite = () =>
  soon(() => friendHandlers?.onInvite({ from: SAM, party: SAM_PARTY }));

const profile: Profile = { id: "fake-profile", name: "Robin", avatar: normalizeAvatar(""), position: 0 };
const user: AccountUser = { id: "fake-user", email: "robin@example.com" };
let profileLock: ProfileLock = { ...NO_LOCK };
let signedIn = true;
export const startSignedOut = () => void (signedIn = false);

export const FAKE_TWO_STEP_CODE = "123456";
export const FAKE_EMAIL_CODE = "654321";
const FAKE_QR = `data:image/svg+xml;charset=utf-8,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><path d="M0 0h3v3H0zM5 0h3v3H5zM0 5h3v3H0zM4 4h1v1H4zM6 6h2v2H6z"/></svg>')}`;
let factors: { id: string; name: string; verified: boolean }[] = [];
let fakePasskeys: Passkey[] = [];
let nextPasskey = 1;
let fakePasskeysSupported = true;
let secondStepDone = true;
let emailChange: { to: string; newDone: boolean; currentDone: boolean } | null = null;
let nextFactor = 1;

export function resetFakeSecurity() {
  factors = [];
  fakePasskeys = [];
  nextPasskey = 1;
  fakePasskeysSupported = true;
  secondStepDone = true;
  emailChange = null;
  nextFactor = 1;
  user.email = "robin@example.com";
  delete user.newEmail;
}
export const setFakePasskeysSupported = (on: boolean) => void (fakePasskeysSupported = on);
const confirmed = () => factors.filter((f) => f.verified).map(({ id, name }) => ({ id, name }));
const checkCode = (id: string, code: string) => {
  if (!factors.some((f) => f.id === id)) throw new AccountError("unknown", "That authenticator isn't on the account any more.");
  if (code !== FAKE_TWO_STEP_CODE) throw new AccountError("invalid_code", "That code is wrong. Check your authenticator app and try again.");
  secondStepDone = true;
};
const newSession = () => {
  signedIn = true;
  secondStepDone = !confirmed().length;
  return { ...user };
};

type TvRequest = { code: string; poll: string; device: string; answer: TvClaim["state"] };
const tvRequests: TvRequest[] = [];
const tvCodes = ["HJKMNPQR", "STUVWXYZ", "ABCDEFGH", "23456789"];
const tvRequest = (device: string) => {
  const r: TvRequest = { code: tvCodes[tvRequests.length % tvCodes.length], poll: `poll-${tvRequests.length}`, device, answer: "pending" };
  tvRequests.push(r);
  return r;
};
const liveTvRequest = (code: string) => tvRequests.find((r) => r.code === normalizeTvCode(code) && r.answer === "pending");
const noTvCode = () => new AccountError("invalid_code", "That code is wrong or has expired. Check the code on the TV.");

Object.assign(globalThis, {
  __polarFakeTv: {
    answer: (approve: boolean) => {
      const r = tvRequests.findLast((x) => x.answer === "pending");
      if (r) r.answer = approve ? "approved" : "denied";
    },
    waiting: (device: string) => tvRequest(device).code,
    state: (code: string) => tvRequests.find((r) => r.code === normalizeTvCode(code))?.answer,
  },
});

export const fakeAccount: AccountBackend = {
  name: "fake",
  party: {
    connect(code, me, handlers) {
      const room = rooms.get(code) ?? new Set<Member>();
      rooms.set(code, room);
      const member: Member = { key: `${page}-${nextMember++}`, handlers, presence: me };
      room.add(member);
      soon(() => handlers.onStatus("joined"));
      post({ code, kind: "who" });
      post({ code, kind: "p", key: member.key, presence: me });
      announce(code);
      return {
        send: (message) => { deliver(code, message); post({ code, kind: "m", message }); },
        track: (presence) => { member.presence = presence; post({ code, kind: "p", key: member.key, presence }); announce(code); },
        reconnect: () => soon(() => handlers.onStatus("joined")),
        close: () => {
          room.delete(member);
          post({ code, kind: "p", key: member.key, presence: null });
          if (room.size) announce(code);
          else rooms.delete(code);
        },
      };
    },
  },
  friends: {
    settings: async () => friendSettings && { ...friendSettings },
    on: async () => { friendsChosen = true; return { ...(friendSettings ??= { ...FRIENDS_ON }) }; },
    defaultOn: async () => {
      if (friendsChosen) return null;
      friendsChosen = true;
      return { ...(friendSettings ??= { ...FRIENDS_ON, watching: false }) };
    },
    off: async () => { friendsChosen = true; friendSettings = null; },
    resetCode: async () => (friendSettings ? (friendSettings.code = "NEWC2345") : ""),
    setPrivacy: async (_p, v) => void (friendSettings &&= { ...friendSettings, ...v }),
    list: async () => friendList.map((f) => ({ ...f })),
    request: async (_p, code) => {
      if (code === friendSettings?.code || friendList.some((f) => f.id === KAI)) return "already";
      friendList = [...friendList, { ...people[KAI], state: "pending", incoming: false }];
      return "sent";
    },
    respond: async (_p, other, accept) => setState(other, accept ? { state: "accepted" } : null),
    remove: async (_p, other) => setState(other, null),
    block: async (_p, other) => setState(other, { state: "blocked" }),
    unblock: async (_p, other) => setState(other, null),
    invite: async () => {},
    connect(_profileId, handlers) {
      friendHandlers = handlers;
      let followed: string[] = [];
      return {
        track: () => {},
        follow: (ids) => {
          followed = ids;
          for (const id of ids) if (online[id]) soon(() => followed.includes(id) && handlers.onPresence(id, online[id]));
        },
        close: () => { if (friendHandlers === handlers) friendHandlers = null; },
      };
    },
  },
  auth: {
    current: async () => (signedIn ? user : null),
    onChange: () => () => {},
    sendCode: async () => {},
    verifyCode: async (_email, code) => {
      if (code === "000000") throw new AccountError("invalid_code", "That code is wrong or has expired.");
      return newSession();
    },
    signOut: async () => void (signedIn = false),
    deleteAccount: async () => void (signedIn = false),
    changeEmail: async (email) => {
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) throw new AccountError("invalid_email", "Enter a valid email address.");
      if (email === "taken@example.com") throw new AccountError("email_taken", "That email address is already used by another account.");
      emailChange = { to: email, newDone: false, currentDone: false };
      user.newEmail = email;
    },
    confirmEmailChange: async (address, code) => {
      if (!emailChange || code !== FAKE_EMAIL_CODE) throw new AccountError("invalid_code", "That code is wrong or has expired.");
      if (address === emailChange.to) emailChange.newDone = true;
      else if (address === user.email) emailChange.currentDone = true;
      else throw new AccountError("invalid_code", "That code is wrong or has expired.");
      if (emailChange.newDone && emailChange.currentDone) {
        user.email = emailChange.to;
        delete user.newEmail;
        emailChange = null;
      }
      return { ...user };
    },
    refreshUser: async () => (signedIn ? { ...user } : null),
  },
  passkeys: {
    supported: () => fakePasskeysSupported,
    list: async () => fakePasskeys.map((p) => ({ ...p })),
    register: async (friendlyName) => {
      const p: Passkey = { id: `fake-passkey-${nextPasskey}`, name: friendlyName?.trim() || `Passkey ${nextPasskey}`, createdAt: new Date().toISOString() };
      nextPasskey++;
      fakePasskeys = [...fakePasskeys, p];
      return { ...p };
    },
    signIn: async () => {
      if (!fakePasskeys.length) throw new AccountError("invalid_code", "No account matched that passkey.");
      return newSession();
    },
    remove: async (id) => void (fakePasskeys = fakePasskeys.filter((p) => p.id !== id)),
  },
  twoStep: {
    list: async () => confirmed(),
    pending: async () => (signedIn && !secondStepDone ? confirmed() : []),
    add: async () => {
      if (confirmed().length && !secondStepDone) throw new AccountError("unknown", "Enter a code from your authenticator app first.");
      factors = factors.filter((f) => f.verified);
      const f = { id: `fake-factor-${nextFactor++}`, name: `Authenticator ${confirmed().length + 1}`, verified: false };
      factors.push(f);
      return { id: f.id, qr: FAKE_QR, secret: "FAKESECRETXXXXXX" };
    },
    confirmAdd: async (id, code) => { checkCode(id, code); factors = factors.map((f) => (f.id === id ? { ...f, verified: true } : f)); },
    cancelAdd: async (id) => void (factors = factors.filter((f) => f.id !== id || f.verified)),
    verify: async (id, code) => { checkCode(id, code); return { ...user }; },
    remove: async (ids, proof) => { checkCode(proof.id, proof.code); factors = factors.filter((f) => !ids.includes(f.id)); },
  },
  tvSignIn: {
    start: async (device) => { const r = tvRequest(device); return { code: r.code, poll: r.poll, expiresAt: Date.now() + 5 * 60_000 }; },
    claim: async (poll) => {
      const r = tvRequests.find((x) => x.poll === poll);
      if (!r) return { state: "expired" };
      const state = r.answer;
      if (state !== "pending") r.answer = "expired";
      return state === "approved" ? { state, tokenHash: "TOKEN" } : { state };
    },
    finish: async () => newSession(),
    look: async (code) => liveTvRequest(code)?.device ?? Promise.reject(noTvCode()),
    answer: async (code, approve) => { const r = liveTvRequest(code); if (!r) throw noTvCode(); r.answer = approve ? "approved" : "denied"; },
  },
  profiles: {
    list: async () => [{ ...profile, lock: { ...profileLock } }],
    create: async (input) => ({ ...profile, ...input, lock: { ...NO_LOCK } }),
    update: async (_id, patch) => ({ ...profile, ...patch, lock: { ...profileLock } }),
    remove: async () => {},
    setLock: async (_id, patch) => { profileLock = { ...profileLock, ...patch }; return { ...profile, lock: { ...profileLock } }; },
  },
  reauth: {
    start: async () => {},
    verify: async (code) => { if (!code.trim()) throw new AccountError("invalid_code", "That code is wrong or has expired."); },
  },
  sync: { pull: async () => ({ library: [], progress: [], links: [], cursor: null }), push: async () => ({ links: true, unsent: [] }) },
  settings: { get: async () => null, put: async (_id, s) => s.updatedAt },
  playlists: { pull: async () => ({ playlists: [], cursor: null }), push: async () => {} },
};
