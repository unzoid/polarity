import {
  AccountError, type AccountBackend, type FriendEntry, type FriendPresence, type FriendPrivacy,
  type FriendRequestResult, type FriendSettings,
} from "../account/backend";
import type { AvatarId } from "../account/avatars";
import { createStore } from "../store";
import { normalizeFriendCode, ownPresence, samePresence, FRIEND_CODE_LENGTH } from "./messages";

export const TRACK_MS = 15_000;
export const INVITE_MS = 120_000;
export const INVITES_MAX = 3;
export const FOLLOW_MAX = 50;
export const CHANGED_SETTLE_MS = 500;

export interface FriendInvite { id: number; from: string; name: string; avatar: AvatarId; party: string }
export interface FriendsState {
  profileId: string | null; checked: boolean; settings: FriendSettings | null; entries: FriendEntry[];
  presence: Record<string, FriendPresence>; invites: FriendInvite[]; loaded: boolean; error: string | null;
}
export interface OwnShown { party: string | null; watching: FriendPresence["watching"] | null }
export interface FriendsDeps {
  friends: () => AccountBackend["friends"] | null;
  now(): number;
  after(fn: () => void, ms: number): () => void;
}

const EMPTY: FriendsState = { profileId: null, checked: false, settings: null, entries: [], presence: {}, invites: [], loaded: false, error: null };
const IDLE: OwnShown = { party: null, watching: null };
const message = (e: unknown) => (e instanceof AccountError || e instanceof Error ? e.message : "Something went wrong.");

export function createFriends(deps: FriendsDeps) {
  const store = createStore<FriendsState>(EMPTY);
  let link: ReturnType<AccountBackend["friends"]["connect"]> | null = null;
  let epoch = 0, seq = 0, lastTrack = -Infinity, inviteId = 0;
  let shown: OwnShown = IDLE, sent: FriendPresence | null = null;
  let cancelTrack: (() => void) | null = null, cancelChanged: (() => void) | null = null;
  const inviteTimers = new Map<number, () => void>();

  const set = (patch: Partial<FriendsState>) => void store.set((s) => ({ ...s, ...patch }));
  const api = () => {
    const f = deps.friends(), p = store.get().profileId;
    if (!f || !p) throw new AccountError("not_set_up", "Friends need an account.");
    return { f, p };
  };

  function stop(): Promise<void> {
    const closing = link?.close(); link = null;
    cancelTrack?.(); cancelTrack = null;
    cancelChanged?.(); cancelChanged = null;
    inviteTimers.forEach((c) => c());
    inviteTimers.clear();
    sent = null;
    return closing ? Promise.resolve(closing).then(() => undefined, () => undefined) : Promise.resolve();
  }

  async function disconnect(): Promise<void> {
    const done = stop();
    ++epoch;
    store.set({ ...EMPTY, profileId: null });
    await done;
  }

  function start(profileId: string | null) {
    if (profileId === store.get().profileId) return;
    void stop();
    const mine = ++epoch;
    store.set({ ...EMPTY, profileId });
    const f = deps.friends();
    if (!profileId || !f) return;
    f.settings(profileId)
      .then((settings) => settings ?? (mine === epoch ? f.defaultOn(profileId) : null))
      .then(
        (settings) => { if (mine === epoch) { set({ checked: true, settings }); if (settings) begin(); } },
        (e) => mine === epoch && set({ checked: true, error: message(e) }),
      );
  }

  function begin() {
    const f = deps.friends(), p = store.get().profileId;
    if (!f || !p || link) return;
    const mine = epoch;
    link = f.connect(p, {
      onPresence: (id, presence) => mine === epoch && onPresence(id, presence),
      onInvite: (inv) => mine === epoch && onInvite(inv),
      onChanged: () => mine === epoch && changedSoon(),
    });
    track();
    void refresh();
  }

  async function setOn(on: boolean) {
    const { f, p } = api(), mine = epoch;
    if (on) {
      const settings = await f.on(p);
      if (mine !== epoch) return;
      set({ settings, error: null });
      begin();
    } else {
      await f.off(p);
      if (mine !== epoch) return;
      stop();
      set({ settings: null, entries: [], presence: {}, invites: [], loaded: false });
    }
  }

  async function setPrivacy(patch: Partial<FriendPrivacy>) {
    const { f, p } = api(), before = store.get().settings;
    if (!before) throw new AccountError("friends_off", "Friends is off for this profile.");
    const next = { ...before, ...patch };
    set({ settings: next });
    track();
    try {
      await f.setPrivacy(p, { online: next.online, watching: next.watching, join: next.join });
    } catch (e) {
      if (store.get().settings === next) { set({ settings: before }); track(); }
      throw e;
    }
  }

  function onPresence(id: string, p: FriendPresence | null) {
    const cur = store.get();
    if (!cur.entries.some((e) => e.id === id && e.state === "accepted")) return;
    if (samePresence(cur.presence[id] ?? null, p)) return;
    const presence = { ...cur.presence };
    if (p) presence[id] = p; else delete presence[id];
    set({ presence });
  }

  const forgetTimer = (id: number) => { inviteTimers.get(id)?.(); inviteTimers.delete(id); };
  const dismissInvite = (id: number) => {
    forgetTimer(id);
    const invites = store.get().invites;
    if (invites.some((i) => i.id === id)) set({ invites: invites.filter((i) => i.id !== id) });
  };

  function onInvite({ from, party }: { from: string; party: string }) {
    const cur = store.get();
    const friend = cur.entries.find((e) => e.id === from && e.state === "accepted");
    if (!friend || party === shown.party || cur.invites.some((i) => i.from === from && i.party === party)) return;
    const invite: FriendInvite = { id: ++inviteId, from, name: friend.name, avatar: friend.avatar, party };
    const all = [...cur.invites, invite];
    all.slice(0, -INVITES_MAX).forEach((old) => forgetTimer(old.id));
    inviteTimers.set(invite.id, deps.after(() => dismissInvite(invite.id), INVITE_MS));
    set({ invites: all.slice(-INVITES_MAX) });
  }

  function changedSoon() {
    cancelChanged?.();
    cancelChanged = deps.after(() => { cancelChanged = null; void refresh(); }, CHANGED_SETTLE_MS);
  }

  async function refresh() {
    const f = deps.friends(), { profileId: p, settings } = store.get();
    if (!f || !p || !settings) return;
    const mine = epoch;
    try {
      const entries = await f.list(p);
      if (mine !== epoch) return;
      const friends = entries.filter((e) => e.state === "accepted").map((e) => e.id);
      const presence = Object.fromEntries(Object.entries(store.get().presence).filter(([id]) => friends.includes(id)));
      set({ entries, presence, loaded: true, error: null });
      link?.follow(friends.slice(0, FOLLOW_MAX));
    } catch (e) { if (mine === epoch) set({ error: message(e), loaded: true }); }
  }

  function track() {
    const { profileId, settings } = store.get();
    if (!link || !profileId || !settings) return;
    const next = ownPresence(profileId, seq + 1, settings, shown.party, shown.watching);
    if (samePresence(next, sent)) { cancelTrack?.(); cancelTrack = null; return; }
    const wait = lastTrack + TRACK_MS - deps.now();
    if (wait > 0) { cancelTrack ??= deps.after(() => { cancelTrack = null; track(); }, wait); return; }
    seq += 1; sent = next; lastTrack = deps.now();
    link.track(next);
  }

  async function change<T>(run: (f: AccountBackend["friends"], p: string) => Promise<T>): Promise<T> {
    const { f, p } = api();
    const out = await run(f, p);
    await refresh();
    return out;
  }

  return {
    subscribe: store.subscribe, get: store.get, start, disconnect, refresh, dismissInvite, setOn, setPrivacy,
    setShown(next: OwnShown) {
      shown = next;
      if (next.party) {
        const cur = store.get().invites;
        const matching = cur.filter((i) => i.party === next.party);
        if (matching.length) {
          matching.forEach((i) => forgetTimer(i.id));
          set({ invites: cur.filter((i) => i.party !== next.party) });
        }
      }
      track();
    },
    add(input: string): Promise<FriendRequestResult> {
      const code = normalizeFriendCode(input);
      if (code.length !== FRIEND_CODE_LENGTH) return Promise.reject(new Error("Friend codes are 8 letters and numbers."));
      if (code === store.get().settings?.code) return Promise.reject(new AccountError("friend_self", "That's your own friend code."));
      return change((f, p) => f.request(p, code));
    },
    respond: (id: string, accept: boolean) => change((f, p) => f.respond(p, id, accept)),
    remove: (id: string) => change((f, p) => f.remove(p, id)),
    block: (id: string) => change((f, p) => f.block(p, id)),
    unblock: (id: string) => change((f, p) => f.unblock(p, id)),
    async newCode() {
      const { f, p } = api(), mine = epoch;
      const code = await f.resetCode(p);
      const settings = store.get().settings;
      if (mine === epoch && settings) set({ settings: { ...settings, code } });
      return code;
    },
    invite(id: string) {
      const { f, p } = api();
      if (!shown.party) return Promise.reject(new Error("Start or join a watch party first."));
      return f.invite(p, id, shown.party);
    },
  };
}

export type FriendsStore = ReturnType<typeof createFriends>;
