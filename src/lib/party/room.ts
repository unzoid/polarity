import type { AccountBackend, PartyLink, PartyPresence } from "../account/backend";
import { t } from "../i18n";
import { createListeners } from "../store";
import { createPartyLog, tag } from "./log";
import {
  DEFAULT_RULES, OUT_MAX, PARTY_REACTIONS, parseMessage, roundTrip, takesOver, V_JUMP_MAX,
  type PartyMedia, type PartyMessage, type PartyReactionEmoji, type Refusal, type RoomRules, type Timeline,
} from "./messages";

export interface Playback extends Timeline { at: number; }
export type Member = PartyPresence & { lost?: boolean; reconnecting?: boolean };
export interface PartyNote { id: number; who: Member | null; text: string; system?: boolean; }
export interface MemberPosition { videoId: string; position: number; paused: boolean; stalled?: boolean; at: number; seq?: number; }
export interface PartyReaction { id: number; from: string; who: Member | null; emoji: PartyReactionEmoji; }
export interface PartyChatMessage { id: string; from: string; who: Member | null; text: string; at: number; }
export interface PartyExit { id: number; text: string; }
export interface PartyState {
  code: string; status: "connecting" | "live" | "error"; error?: string; me: string; hostId: string | null;
  members: Member[]; knockers: Member[]; playback: Playback | null; positions: Record<string, MemberPosition>;
  notes: PartyNote[]; reactions: PartyReaction[]; chat: PartyChatMessage[];
  rules: RoomRules; knocking: boolean; quiet: boolean; resync: number;
}
export interface PartyClock { now(): number; wall(): number; every(fn: () => void, ms: number): () => void; after(fn: () => void, ms: number): () => void; }
export interface PartyDeps {
  party: () => AccountBackend["party"] | null; clock: PartyClock; chime: (kind: "join" | "leave") => void;
  formatTime: (seconds: number) => string; newId: () => string; randomBytes: (n: number) => Uint8Array;
}

export const STALL_SETTLE_MS = 500, STALL_HOLD_MAX_MS = 12_000, STALL_HOLDS_MAX = 3, STALL_WINDOW_MS = 120_000;
const STALL_BUDGET_MS = 12_000, LOAD_BUDGET_MS = 18_000;
// Allow one lost 8 s steady ping plus travel time from native peers.
export const PING_MS = 5000, LIVE_MS = 20_000, GHOST_MS = 24_000, ECHO_MISSES = 3, HEAL_MS = 3000;
export const PRESENCE_MAX = 5, PRESENCE_WINDOW_MS = 32_000, SETTLE_MS = 1000, GONE_MS = 6000, BEHIND_SHOWN = 2;
export const KICKED = "The host removed you from the watch party.", ENDED = "The host ended the watch party.", CODE_LENGTH = 6;

const LIMIT = {
  holdMax: 12_000, stallRewind: 2.25, positionFresh: 12_000, cooldown: 6000, heartbeat: 10_000, joinGiveUp: 30_000, duty: 2000,
  joinTimeout: 8000, noteMs: 3500, reactionMs: 2800, reactionCooldown: 250, reactionMax: 16, chatMax: 60, answerMs: 1000,
};
const ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const unreachableText = () => t("social.party.unreachable");
const notSetUpText = () => t("social.party.notSetUp");
const refusedText = (why: Refusal) => (why === "locked" ? t("social.party.lockedError") : t("social.party.deniedError"));

export type PartyRoom = ReturnType<typeof createPartyRoom>;
type MsgHandlers = { [K in PartyMessage["t"]]: (msg: Extract<PartyMessage, { t: K }>, raw: Record<string, unknown>) => void };
const RECONNECT_BASE_MS = 500, RECONNECT_MAX_MS = 15_000, RECONNECT_STABLE_MS = 10_000;
const freshRt = () => ({
  rtts: [] as number[], listed: [] as Member[], cancelJoinTimeout: null as (() => void) | null, cancelEntry: null as (() => void) | null,
  cancelReplay: null as (() => void) | null, entryDue: Infinity, positionSeq: 0, cancelRetry: null as (() => void) | null,
  lastTickNow: 0, lastTickWall: 0, resyncAt: -Infinity, sleepGap: 0, lastEdit: 0,
  heldAt: null as number | null, holdHeard: -Infinity, cancelHoldLease: null as (() => void) | null, localRelease: false,
  roomHolds: [] as { start: number; end: number; loading: boolean }[],
  hold: null as { start: number; until: number; loading: boolean } | null, cooldownUntil: 0,
  cancelReconnect: null as (() => void) | null, reconnectAttempts: 0, joinedAt: 0,
  earlyRelay: null as Record<string, unknown> | null, staleSince: null as number | null, placeInLine: false, presenceSeen: false,
  roomSeen: false, rulesBy: "", unanswered: 0, joinStarted: 0, unconfirmed: 0, sentSeq: 0, lastRenew: -Infinity,
});

export function createPartyRoom(deps: PartyDeps) {
  const { clock } = deps;
  let state: PartyState | null = null, link: PartyLink | null = null, self: Member | null = null, exit: PartyExit | null = null;
  let pendingJoin: { resolve: () => void; reject: (e: Error) => void } | null = null;
  let entrySent: number[] = [], rt = freshRt(), quiet = false, ephemId = 0, exitId = 0;
  let lastHello = -Infinity, lastAnswer = -Infinity, lastControlNote = -Infinity, lastReactionAt = -Infinity;

  const cancels = new Set<() => void>(), ghosts = new Set<string>(), left = new Map<string, number>(), admitted = new Set<string>();
  const waitingSince = new Map<string, number>(), stallSince = new Map<string, number>(), stallHolds = new Map<string, number[]>();
  const bufferingSince = new Map<string, { at: number; videoId?: string }>();
  const missing = new Map<string, { member: Member; since: number }>(), answered = new Map<string, { at: number; refuse?: Refusal }>();
  const heard = new Map<string, number>(), pinged = new Map<string, number>(), asked = new Map<string, number>(), known = new Map<string, Member>();
  const rejected = new Map<string, number>();

  const { emit, subscribe } = createListeners();
  const { emit: emitExit, subscribe: subscribeExit } = createListeners();
  const log = createPartyLog();
  const say = (text: string) => log.add(clock.now(), text);
  const send = (msg: PartyMessage) => link?.send(msg);
  const findMember = (id: string) => state?.members.find((m) => m.id === id);
  const memberOf = (id: string) => findMember(id) ?? (self?.id === id ? self : null);
  const isActive = () => !!state && !!self && !state.knocking;
  const isHost = () => isActive() && state!.hostId === self!.id;
  const inRoom = (id: string) => !!state?.members.some((m) => m.id === id);
  const isListed = (id: string) => rt.listed.some((m) => m.id === id);
  const isOut = (id: string) => !!state?.rules.out.includes(id);
  const wasRemoved = (m: Member) => !!m.who && isOut(m.who);
  const myLag = () => (rt.rtts.length ? Math.min(...rt.rtts) / 2000 : 0.08);
  const expectedPosition = (p: Playback) => (p.paused || p.held ? p.position : p.position + (clock.now() - p.at) / 1000);
  const clearJoinTimeout = () => { rt.cancelJoinTimeout?.(); rt.cancelJoinTimeout = null; };
  const update = (patch: Partial<PartyState>) => {
    if (!state) return;
    if (patch.playback) {
      const prev = state.playback, next = patch.playback;
      if (!prev || next.v !== prev.v || next.by !== prev.by || next.held) rt.localRelease = false;
      if (!next.held || next.media.videoId !== prev?.media.videoId) {
        if (!isHost() && prev?.held && rt.heldAt != null && !rt.hold) {
          const now = clock.now();
          rt.roomHolds.push({ start: rt.heldAt, end: now, loading: state.members.some((m) => m.waiting && !m.away && !m.lost) });
          rt.cooldownUntil = Math.max(rt.cooldownUntil, now + LIMIT.cooldown);
        }
        rt.heldAt = null;
        rt.cancelHoldLease?.();
        rt.cancelHoldLease = null;
      }
      if (next.held && rt.heldAt == null) {
        rt.heldAt = clock.now();
        if (!isHost()) rt.cancelHoldLease = later(expireHold, LIMIT.holdMax);
      }
    }
    state = { ...state, ...patch };
    emit();
  };
  function expireHold() {
    rt.cancelHoldLease?.();
    rt.cancelHoldLease = null;
    if (!state || isHost() || !state.playback?.held || rt.heldAt == null) return;
    const now = clock.now(), leftMs = LIMIT.holdMax - (now - Math.max(rt.heldAt, rt.holdHeard));
    if (leftMs > 0) { rt.cancelHoldLease = later(expireHold, leftMs); return; }
    rt.localRelease = true;
    update({ playback: { ...state.playback, held: false, at: now } });
    hello();
  }
  const isLost = (id: string) => clock.now() - (heard.get(id) ?? -Infinity) >= (missing.has(id) ? LIVE_MS : GHOST_MS);

  const later = (fn: () => void, ms: number) => {
    const cancel = clock.after(() => { cancels.delete(cancel); fn(); }, ms);
    cancels.add(cancel);
    return () => { cancels.delete(cancel); cancel(); };
  };
  const pushTimed = <K extends "notes" | "reactions">(key: K, item: PartyState[K][number], max: number, ms: number) => {
    if (!state) return;
    update({ [key]: [...state[key].slice(-(max - 1)), item] } as Partial<PartyState>);
    later(() => state && update({ [key]: (state[key] as { id: number }[]).filter((x) => x.id !== item.id) } as Partial<PartyState>), ms);
  };
  const note = (who: Member | null, text: string, system = false) =>
    pushTimed("notes", system ? { id: ++ephemId, who, text, system } : { id: ++ephemId, who, text }, 3, LIMIT.noteMs);
  const pushReaction = (from: string, emoji: PartyReactionEmoji) =>
    pushTimed("reactions", { id: ++ephemId, from, who: memberOf(from), emoji }, LIMIT.reactionMax, LIMIT.reactionMs);
  const pushChat = (id: string, from: string, text: string) =>
    state && !state.chat.some((c) => c.id === id) && update({ chat: [...state.chat.slice(-(LIMIT.chatMax - 1)), { id, from, who: memberOf(from), text, at: clock.wall() }] });
  const track = (patch: Partial<Member>, wait = SETTLE_MS) => {
    if (!self) return;
    self = { ...self, ...patch, seq: (self.seq ?? 0) + 1 };
    sendEntry(wait);
    refreshMembers();
  };
  function sendEntry(wait: number) {
    if (!link) return;
    const now = clock.now();
    entrySent = entrySent.filter((t) => now - t < PRESENCE_WINDOW_MS);
    // Keep a slot for recovery. A pending "buffering" can be replaced by "ready"
    // without waiting for the full presence window to roll over.
    const limit = self?.buffering && rt.sentSeq ? PRESENCE_MAX - 1 : PRESENCE_MAX;
    const free = entrySent.length < limit ? now : entrySent[entrySent.length - limit] + PRESENCE_WINDOW_MS;
    const due = Math.max(now + wait, free);
    if (rt.cancelEntry && rt.entryDue <= due) return;
    rt.cancelEntry?.();
    rt.entryDue = due;
    rt.cancelEntry = later(() => {
      rt.cancelEntry = null;
      rt.entryDue = Infinity;
      if (!self || !link || state?.status !== "live") return;
      const t = clock.now();
      entrySent.push(t);
      rt.unconfirmed++;
      if (rt.staleSince != null) rt.staleSince = t;
      rt.sentSeq = self.seq ?? 0;
      link.track(self);
    }, due - now);
  }
  const reopen = (why: string) => {
    if (!state || rt.cancelReconnect) return;
    rt.cancelRetry?.();
    if (rt.joinedAt > 0 && clock.now() - rt.joinedAt >= RECONNECT_STABLE_MS) rt.reconnectAttempts = 0;
    const base = Math.min(RECONNECT_BASE_MS * 2 ** rt.reconnectAttempts, RECONNECT_MAX_MS);
    const jitter = deps.randomBytes(1)[0] / 255;
    const wait = Math.round(base * (1 + 0.25 * jitter));
    rt.reconnectAttempts = Math.min(rt.reconnectAttempts + 1, 10);
    rt.joinedAt = 0;
    say(`${why} (in ${wait} ms)`);
    rt.unanswered = 0;
    update({ status: "error" });
    rt.cancelReconnect = later(() => {
      rt.cancelReconnect = null;
      rt.cancelRetry = later(() => reopen("no reply to reconnect"), RECONNECT_MAX_MS);
      link?.reconnect();
    }, wait);
  };

  function openSession(code: string, me: Pick<Member, "name" | "avatar">, memberPatch: Partial<Member>, statePatch: (id: string) => Partial<PartyState>, setup: (id: string, s: PartyState) => void) {
    leaveParty();
    self = { id: deps.newId(), name: me.name, avatar: me.avatar, joinedAt: 0, waiting: false, seq: 1, ...memberPatch };
    state = {
      code, status: "connecting", me: self.id, hostId: null, members: [self], playback: null, notes: [],
      reactions: [], chat: [], rules: DEFAULT_RULES, knocking: false, knockers: [], positions: {}, quiet, resync: 0, ...statePatch(self.id),
    };
    rt.lastTickNow = clock.now();
    rt.lastTickWall = clock.wall();
    log.reset(clock.wall(), clock.now());
    setup(self.id, state);
    connect(code);
    emit();
  }
  function startParty(media: PartyMedia, position: number, paused: boolean, me: Pick<Member, "name" | "avatar">) {
    const code = [...deps.randomBytes(CODE_LENGTH)].map((b) => ALPHABET[b % ALPHABET.length]).join("");
    openSession(code, me, {}, (id) => ({ hostId: id, playback: { v: 1, by: id, media, paused, held: false, position, lag: 0, at: clock.now() }, rules: { ...DEFAULT_RULES, v: 1, stall: true } }),
      (id, s) => { rt.rulesBy = id; say(`started a party as ${tag(id)}; ${describeTimeline(s.playback!)}`); });
    return code;
  }
  function joinParty(input: string, me: Pick<Member, "name" | "avatar">) {
    const code = normalizeCode(input);
    if (code.length !== CODE_LENGTH) return Promise.reject(new Error(t("social.party.invalidCode")));
    if (state?.code === code) return Promise.resolve();
    let joinedPromise!: Promise<void>;
    openSession(code, me, { joinedAt: clock.wall(), waiting: true, knock: true }, () => ({ knocking: true }), (id) => {
      say(`joining as ${tag(id)}`);
      joinedPromise = new Promise<void>((resolve, reject) => (pendingJoin = { resolve, reject }));
      Object.assign(rt, { placeInLine: true, joinStarted: clock.now(), cancelJoinTimeout: later(joinTimedOut, LIMIT.joinTimeout) });
    });
    return joinedPromise;
  }
  function leaveParty() {
    if (self) { say("left the party"); send({ t: "bye", from: self.id }); }
    cancels.forEach((c) => c());
    [cancels, known, admitted, heard, asked, pinged, left, ghosts, missing, waitingSince, stallSince, stallHolds, bufferingSince, answered, rejected].forEach((c) => c.clear());
    link?.close();
    link = self = null;
    rt = freshRt();
    entrySent = [];
    lastHello = lastAnswer = lastReactionAt = lastControlNote = -Infinity;
    pendingJoin?.reject(new Error(t("social.party.leftPartyError")));
    pendingJoin = null;
    if (state) { state = null; emit(); }
  }
  const exitWith = (text: string) => { say(`out of the party: ${text}`); leaveParty(); exit = { id: ++exitId, text }; emitExit(); };
  function partyAct(patch: Partial<Pick<Timeline, "media" | "paused" | "held" | "position">>) {
    const cur = state?.playback;
    if (!isActive() || !cur) return false;
    if (state!.rules.control === "host" && state!.hostId !== self!.id) {
      if ((patch.paused !== undefined || patch.position !== undefined || (patch.media && patch.media.videoId !== cur.media.videoId)) && clock.now() - lastControlNote > LIMIT.noteMs) {
        lastControlNote = clock.now();
        note(null, t("social.party.hostOnlyControls"), true);
      }
      return false;
    }
    publishEdit(cur, patch);
    return true;
  }
  function publishEdit(cur: Playback, patch: Partial<Pick<Timeline, "media" | "paused" | "held" | "position">>, no?: Pick<Timeline, "v" | "by">) {
    // Keep local versions unique even after a legacy host rolls a rejected edit back.
    const v = Math.max(cur.v + 1, rt.lastEdit + 1, no ? Math.min(cur.v + V_JUMP_MAX, no.v + 1) : 0);
    if (no && no.v >= v) rejected.set(no.by, no.v);
    rt.lastEdit = v;
    const next: Timeline = {
      v, by: self!.id, media: patch.media ?? cur.media,
      paused: patch.paused ?? cur.paused, held: patch.held ?? (patch.media && patch.media.videoId !== cur.media.videoId ? false : cur.held),
      position: patch.position ?? expectedPosition(cur), lag: myLag(),
    };
    update({ playback: { ...next, at: clock.now() } });
    say(`sent ${describeTimeline(next)}`);
    send({ t: "state", from: self!.id, tl: next, ...(no && { no }) });
    // Coalesce retries across a scrub. A dropped final edit should not have to
    // wait for the next ten-second heartbeat (or a second heartbeat if lost).
    rt.cancelReplay?.();
    const repeat = () => {
      const current = state?.playback;
      if (current?.v !== next.v || current.by !== next.by) return false;
      sendTimeline(no);
      return true;
    };
    rt.cancelReplay = later(() => {
      if (repeat()) rt.cancelReplay = later(repeat, 3000);
    }, 550);
    hostDuty();
  }
  function behind(id: string) {
    const p = state?.playback, at = state?.positions[id];
    if (!p || !at || at.videoId !== p.media.videoId) return undefined;
    const gap = expectedPosition(p) - (at.paused || p.paused || p.held ? at.position : at.position + (clock.now() - at.at) / 1000);
    return gap > BEHIND_SHOWN ? gap : undefined;
  }
  function sendReaction(emoji: PartyReactionEmoji) {
    if (!isActive() || !(PARTY_REACTIONS as readonly string[]).includes(emoji) || clock.now() - lastReactionAt < LIMIT.reactionCooldown) return false;
    lastReactionAt = clock.now();
    pushReaction(self!.id, emoji);
    send({ t: "react", from: self!.id, emoji });
    return true;
  }
  function sendChat(raw: string) {
    const text = isActive() ? raw.replace(/[\u0000-\u001f\u007f]+/g, " ").trim().slice(0, 240) : "";
    if (!text) return false;
    const id = deps.newId();
    pushChat(id, self!.id, text);
    send({ t: "chat", from: self!.id, id, text });
    return true;
  }
  function syncEveryone(position?: number) {
    if (!state?.playback || !isHost()) return false;
    const ok = partyAct(position !== undefined && Number.isFinite(position) ? { position } : {});
    if (ok) note(self!, t("social.party.noteSyncedEveryone"));
    return ok;
  }
  function clearLockedRefusals() {
    for (const [id, entry] of answered) if (entry.refuse === "locked") answered.delete(id);
  }
  function setRules(patch: Partial<Omit<RoomRules, "v">>) {
    if (!isHost()) return;
    const wasLocked = state!.rules.locked;
    const rules = { ...state!.rules, ...patch, v: state!.rules.v + 1 };
    rt.rulesBy = self!.id;
    if (wasLocked && !rules.locked) clearLockedRefusals();
    update({ rules });
    sayRules(rules, self!.id);
    sendRules();
    refreshMembers();
    hostDuty();
  }
  function kick(id: string) {
    if (!isHost() || id === self!.id) return;
    const who = findMember(id);
    send({ t: "kick", from: self!.id, to: id });
    // The account has to ask from now on. Others who use the same one stay.
    const key = who?.who && !state!.members.some((m) => m.id !== id && m.who === who.who) ? [who.who] : [];
    setRules({ out: [...state!.rules.out.filter((o) => o !== id && !key.includes(o)), id, ...key].slice(-OUT_MAX) });
    if (who) note(who, t("social.party.noteRemoved"));
  }
  function answerKnock(id: string, refuse?: Refusal) {
    answered.set(id, refuse ? { at: clock.now(), refuse } : { at: clock.now() });
    if (!refuse) admitted.add(id);
    say(refuse ? `turned ${tag(id)} away${refuse === "locked" ? ": locked" : ""}` : `let ${tag(id)} in`);
    send(refuse ? { t: "refuse", from: self!.id, to: id, why: refuse } : { t: "admit", from: self!.id, to: id });
  }

  function connect(code: string) {
    const party = deps.party();
    if (!party || !self) return;
    rt.presenceSeen = false;
    link = party.connect(code, self, {
      onMessage: receive, onPresence: presence,
      onStatus: (s, detail) => {
        if (s === "closed") return reopen(`connection: closed by the server${detail?.message ? ` (${detail.message})` : ""}: reconnecting`);
        say(`connection: ${s}${detail?.setup ? " (the server refuses watch parties)" : ""}`);
        if (s === "error") {
          if (detail?.setup) {
            if (pendingJoin) return failJoin(notSetUpText());
            rt.cancelRetry?.();
            rt.cancelReconnect?.();
            link?.close();
            link = null;
            return update({ status: "error", error: notSetUpText() });
          }
          return reopen("connection error: reconnecting");
        }
        rt.cancelRetry?.();
        rt.cancelReconnect?.();
        rt.cancelReconnect = null;
        checkWake();
        rt.joinedAt = clock.now();
        rt.unanswered = rt.unconfirmed = 0;
        sendEntry(0);
        for (const m of rt.listed) heard.set(m.id, Math.max(heard.get(m.id) ?? 0, clock.now()));
        if (ghosts.size) { ghosts.clear(); refreshMembers(); }
        update({ status: "live", error: undefined });
        ping();
        hello();
        if (rt.presenceSeen && (isHost() || state?.playback?.by === self?.id)) sendTimeline();
      },
    });
    rt.unanswered = 0;
    for (const [fn, ms] of [[ping, PING_MS], [() => isHost() && broadcastState(), LIMIT.heartbeat], [duty, LIMIT.duty]] as const) cancels.add(clock.every(fn, ms));
  }
  function joinTimedOut() {
    rt.cancelJoinTimeout = null;
    if (!state?.knocking && state?.playback) return;
    if (rt.roomSeen && clock.now() - rt.joinStarted < LIMIT.joinGiveUp) {
      say("no answer from the host yet: still waiting");
      rt.cancelJoinTimeout = later(joinTimedOut, LIMIT.joinTimeout);
      return;
    }
    failJoin(rt.roomSeen || state?.status !== "live" ? unreachableText() : t("social.party.notFoundCode"));
  }
  function failJoin(message: string) {
    const p = pendingJoin;
    if (!p) return;
    say(`join failed: ${message}`);
    pendingJoin = null;
    leaveParty();
    p.reject(new Error(message));
  }
  const joined = () => { if (pendingJoin && state && !state.knocking && state.playback) { pendingJoin.resolve(); pendingJoin = null; } };
  const hello = () => { if (self && link) { lastHello = clock.now(); send({ t: "hello", from: self.id }); } };
  const sendRules = () => state && self && state.rules.v > 0 && send({ t: "rules", from: self.id, rules: state.rules });
  const broadcastState = () => { sendRules(); sendTimeline(); };
  const letIn = () => {
    if (!state?.knocking) return;
    clearJoinTimeout();
    say("let in");
    update({ knocking: false });
    track({ knock: false });
    joined();
  };
  const ping = () => {
    if (!self || !link || !state) return;
    checkWake();
    if (state.status === "live" && rt.unanswered >= ECHO_MISSES) return reopen(`my last ${rt.unanswered} pings haven't come back: reconnecting`);
    const p = state.playback;
    send({ t: "ping", from: self.id, sent: clock.now(), seq: rt.sentSeq, ...(p && { v: p.v, by: p.by }) });
    rt.unanswered++;
  };
  const sendTimeline = (no?: Pick<Timeline, "v" | "by">) => {
    const p = state?.playback;
    if (p && self) send({ t: "state", from: self.id, tl: { v: p.v, by: p.by, media: p.media, paused: p.paused, held: p.held, position: expectedPosition(p), lag: myLag() }, ...(no && { no }) });
  };
  const sayRules = (r: RoomRules, by: string) => {
    const flags = [r.locked && "locked", r.approve && "approve", r.control === "host" && "host-only", !r.wait && "no-wait", r.stall && "stall-hold"].filter(Boolean);
    say(`rules v${r.v} from ${tag(by)}: host ${r.host ? tag(r.host) : "first in line"}${flags.length ? `, ${flags.join(", ")}` : ""}${r.out.length ? `, removed ${r.out.map(tag).join(" ")}` : ""}`);
  };

  const handlers: MsgHandlers = {
    ping: (msg) => {
      if (msg.seq) { pinged.set(msg.from, msg.seq); askIfStale(msg.from); }
      const p = state!.playback;
      if (p && msg.v && msg.by && (p.v > msg.v || (p.v === msg.v && p.by > msg.by)) &&
          (isHost() || p.by === self!.id || !inRoom(p.by)) && clock.now() - lastAnswer >= LIMIT.answerMs) {
        lastAnswer = clock.now();
        sendTimeline();
      }
    },
    presence: (msg) => { if (msg.to === self!.id) renew(`${tag(msg.from)} asked`); },
    hello: () => {
      if (isHost()) broadcastState();
      else if (state!.playback && (state!.playback.by === self!.id || !inRoom(state!.playback.by))) sendTimeline();
    },
    refuse: (msg) => { if (msg.to === self!.id && state!.knocking && inRoom(msg.from)) failJoin(refusedText(msg.why)); },
    kick: (msg) => { if (msg.to === self!.id && msg.from === state!.hostId) exitWith(t("social.party.kicked")); },
    end: (msg) => { if (msg.from === state!.hostId) exitWith(t("social.party.ended")); },
    react: (msg) => { if (inRoom(msg.from)) pushReaction(msg.from, msg.emoji); },
    chat: (msg) => { if (inRoom(msg.from)) pushChat(msg.id, msg.from, msg.text); },
    bye(msg) {
      const who = findMember(msg.from);
      left.set(msg.from, known.get(msg.from)?.joinedAt ?? 0);
      admitted.delete(msg.from);
      answered.delete(msg.from);
      [known, heard, pinged, missing, bufferingSince, stallSince, waitingSince, rejected].forEach((m) => m.delete(msg.from));
      clearPosition(msg.from);
      rt.listed = rt.listed.filter((m) => m.id !== msg.from);
      if (who && !state!.quiet) { note(who, t("social.party.noteLeft")); deps.chime("leave"); }
      refreshMembers();
    },
    rules(msg) {
      const st = state!, cur = st.rules, { rules, from } = msg;
      if (!(from === st.hostId && from !== rt.rulesBy && rt.presenceSeen) && (rules.v < cur.v || (rules.v === cur.v && from <= rt.rulesBy))) return;
      if ((from !== st.hostId && from !== cur.host && cur.v !== 0) || (rt.presenceSeen && !inRoom(from) && from !== self!.id)) return;
      if (rules.out.includes(self!.id)) return exitWith(t("social.party.kicked"));
      if (rules.v !== cur.v || from !== rt.rulesBy) sayRules(rules, from);
      rt.rulesBy = from;
      if (cur.locked && !rules.locked) clearLockedRefusals();
      update({ rules });
      if (state!.knocking && rules.approve) clearJoinTimeout();
      st.members.filter((m) => rules.out.includes(m.id) && !cur.out.includes(m.id)).forEach((m) => note(m, t("social.party.noteRemovedByHost")));
      refreshMembers();
      hostDuty();
    },
    admit(msg) {
      if (msg.from === state!.hostId && msg.to !== self!.id && !admitted.has(msg.to)) { admitted.add(msg.to); refreshMembers(); }
      if (msg.to !== self!.id || (state!.hostId ? msg.from !== state!.hostId : !inRoom(msg.from))) return;
      if (!state!.knocking) renew("the host still has me knocking");
      letIn();
    },
    at(msg) {
      const prev = state!.positions[msg.from];
      if (!inRoom(msg.from) || msg.videoId !== state!.playback?.media.videoId || (msg.seq && prev?.seq && msg.seq <= prev.seq)) return;
      const at = clock.now() - (msg.lag + myLag()) * 1000;
      update({ positions: { ...state!.positions, [msg.from]: { videoId: msg.videoId, position: msg.position, paused: msg.paused, stalled: msg.stalled, at, seq: msg.seq } } });
      if (msg.stalled !== prev?.stalled || msg.stalled) {
        refreshMembers();
        hostDuty();
      }
    },
    state(msg, raw) {
      const st = state!, { tl, from } = msg, cur = st.playback, relay = tl.by !== from;
      if (cur && tl.v === cur.v && tl.by === cur.by) {
        // The host may hold for longer than one lease, and says so again and again.
        if (tl.held && from === st.hostId) {
          rt.holdHeard = clock.now();
          if (!cur.held && rt.localRelease) return void update({ playback: { ...tl, at: clock.now() } });
        }
        if (cur.paused || cur.held || tl.paused || tl.held || cur.media.videoId !== tl.media.videoId ||
            (relay && from !== st.hostId) || !inRoom(from)) return;
        // Project both samples to the same media position. Only a faster path
        // can improve the estimate. A delayed duplicate must never rewind it.
        const now = clock.now(), waking = now - rt.resyncAt <= LIVE_MS;
        if (relay && cur.by === self!.id && !waking) return;
        const sampleAt = now - (tl.position - cur.position + tl.lag + myLag()) * 1000;
        const gain = cur.at - sampleAt;
        if (gain > (waking ? 0 : 150) && gain <= 2500 + (waking ? rt.sleepGap : 0)) {
          if (gain >= rt.sleepGap - 2500) rt.resyncAt = -Infinity;
          update({ playback: { ...cur, at: sampleAt } });
        }
        return;
      }
      if (relay && !rt.presenceSeen) return void (rt.earlyRelay = raw);
      // The jump limit may leave a refused input ahead of our new revision.
      // Do not admit its delayed duplicates once they fall inside the limit.
      if (msg.no && from === st.hostId && msg.no.v >= tl.v) rejected.set(msg.no.by, msg.no.v);
      const refused = !!msg.no && !!cur && from === st.hostId && msg.no.v === cur.v && msg.no.by === cur.by;
      if (refused) say(`the host refused v${cur.v} by ${tag(cur.by)}: taking its timeline`);
      const takes = refused || (rejected.get(tl.by) !== tl.v && (relay ? relayTakes(from, cur, tl) : takesOver(cur, tl, rt.presenceSeen ? st.members : null, st.hostId, st.rules.control === "host")));
      if (!takes) {
        const ahead = cur && (cur.v > tl.v || (cur.v === tl.v && cur.by > tl.by));
        if (cur && (tl.v !== cur.v || tl.by !== cur.by)) say(`not taken: ${describeTimeline(tl)} (ours v${cur.v} by ${tag(cur.by)})`);
        if (clock.now() - lastAnswer >= LIMIT.answerMs && ((ahead && !st.knocking) || (!ahead && cur && isHost() && !relay))) {
          lastAnswer = clock.now();
          say(ahead ? `answered with ours, v${cur.v}` : `refused v${tl.v} by ${tag(tl.by)}: answered with ours, v${cur.v}`);
          if (!ahead && cur) publishEdit(cur, {}, { v: tl.v, by: tl.by });
          else sendTimeline();
        }
        return;
      }
      const next: Playback = { ...tl, at: clock.now() - (tl.lag + myLag()) * 1000 };
      rt.resyncAt = -Infinity;
      if (!cur || tl.v !== cur.v || tl.by !== cur.by) {
        say(`took ${describeTimeline(tl)}${relay ? `, passed on by ${tag(from)}` : ""}${cur && cur.media.videoId !== tl.media.videoId ? ", another video" : ""}`);
        if (cur) describe(cur, next);
      }
      update({ playback: next });
      joined();
      hostDuty();
    },
  };
  const dispatch = (m: PartyMessage, r: Record<string, unknown>) => (handlers[m.t] as (m: PartyMessage, r: Record<string, unknown>) => void)(m, r);

  function checkWake() {
    const now = clock.now(), wall = clock.wall();
    const elapsed = now - rt.lastTickNow, gap = wall - rt.lastTickWall - elapsed;
    rt.lastTickNow = now;
    rt.lastTickWall = wall;
    if (elapsed >= LIVE_MS || gap > 5000) {
      // Timers and message delivery both stop during sleep. Give existing peers
      // one liveness window to answer before electing a replacement host.
      for (const id of heard.keys()) if (!ghosts.has(id)) heard.set(id, now);
      const replyWindow = Math.max(HEAL_MS, 2000 + myLag() * 2000);
      rt.unanswered = 0;
      // Keep the minimum RTT estimate until the first post-wake samples.
      rt.resyncAt = now;
      rt.sleepGap = Math.max(0, gap);
      hello();
      later(() => {
        if (state?.status === "live" && rt.unanswered > 0) reopen("no reply after wake");
      }, replyWindow);
      ping();
    }
  }

  function receive(raw: Record<string, unknown>) {
    const msg = state && self ? parseMessage(raw) : null;
    if (!msg) return;
    checkWake();
    const { from } = msg;
    if (from === self!.id) {
      rt.unanswered = 0;
      if (msg.t === "ping") { const rtt = roundTrip(msg.sent, clock.now()); if (rtt !== undefined) rt.rtts = [...rt.rtts.slice(-23), rtt]; }
      else if (msg.t === "at" || msg.t === "rules") dispatch(msg, raw);
      return;
    }
    if (isOut(from) || left.has(from)) return;
    rt.roomSeen = true;
    sayHeard(msg);
    const wasGhost = ghosts.delete(from), wasLost = isLost(from) || wasGhost;
    if (wasGhost) say(`${tag(from)} heard from again`);
    heard.set(from, clock.now());
    if (wasLost) refreshMembers();
    dispatch(msg, raw);
  }
  const renew = (why: string) => { if (self && clock.now() - rt.lastRenew >= HEAL_MS) { rt.lastRenew = clock.now(); say(`sending my entry again: ${why}`); sendEntry(0); } };
  const askForEntry = (id: string, why: string) => { if (self && clock.now() - (asked.get(id) ?? -Infinity) >= HEAL_MS) { asked.set(id, clock.now()); say(`asked ${tag(id)} for its entry: ${why}`); send({ t: "presence", from: self.id, to: id }); } };
  const askIfStale = (id: string) => {
    const entry = rt.listed.find((m) => m.id === id), theirs = pinged.get(id) ?? 0;
    if (entry && (entry.seq ?? 0) < theirs) askForEntry(id, `my copy of ${tag(id)}'s entry is #${entry.seq ?? 0}, it's on #${theirs}`);
  };
  const relayTakes = (from: string, cur: Playback | null, tl: Timeline) =>
    !!state && inRoom(from) && (from === state.hostId || (state.rules.control === "everyone" && (!inRoom(tl.by) ||
      (missing.has(tl.by) && state.members.find((m) => !m.lost && !m.reconnecting && m.id !== self!.id)?.id === from)))) &&
    (!cur || ((tl.v > cur.v || (tl.v === cur.v && tl.by > cur.by)) && (from === state.hostId || tl.v - cur.v <= V_JUMP_MAX)));

  function clearPosition(id: string) {
    if (!state?.positions[id]) return;
    const positions = { ...state.positions };
    delete positions[id];
    update({ positions });
  }

  function presence(list: Member[]) {
    if (!state || !self) return;
    checkWake();
    list = list.filter((m) => {
      if (!left.has(m.id)) return true;
      if (!m.knock || m.joinedAt === left.get(m.id)) return false;
      left.delete(m.id);
      return true;
    }).map((m) => {
      const prev = known.get(m.id);
      if (prev && prev.joinedAt === m.joinedAt && (prev.seq ?? 0) > (m.seq ?? 0)) return prev;
      if (prev && prev.joinedAt !== m.joinedAt && !prev.knock) {
        if (m.knock) {
          admitted.delete(m.id);
          answered.delete(m.id);
        }
        [pinged, bufferingSince, stallSince, waitingSince, rejected].forEach((map) => map.delete(m.id));
        clearPosition(m.id);
      }
      return m;
    });
    if (list.some((m) => m.id !== self!.id)) rt.roomSeen = true;
    if (rt.placeInLine) {
      rt.placeInLine = false;
      const last = Math.max(0, ...list.filter((m) => m.id !== self!.id).map((m) => m.joinedAt));
      if (self.joinedAt <= last) track({ joinedAt: last + 1 });
    }
    say(`presence: ${list.map(describeEntry).join(", ") || "empty"}`);
    const now = clock.now(), before = new Map(rt.listed.map((m) => [m.id, m])), after = new Set(list.map((m) => m.id));
    for (const m of list) {
      if (!m.buffering) bufferingSince.delete(m.id);
      else if (!known.get(m.id)?.buffering) bufferingSince.set(m.id, { at: now, videoId: state.playback?.media.videoId });
      known.set(m.id, m);
      if (m.id !== self.id && !heard.has(m.id)) heard.set(m.id, now);
    }
    if (rt.presenceSeen) {
      const joinedList = list.filter((m) => !m.knock && (!before.get(m.id) || before.get(m.id)!.knock) && !missing.has(m.id) && m.id !== self!.id && !isOut(m.id));
      if (!state.quiet && joinedList.length) { joinedList.forEach((m) => note(m, t("social.party.noteJoined"))); deps.chime("join"); }
      for (const m of rt.listed)
        if (!after.has(m.id) && !m.knock && m.id !== self.id && !missing.has(m.id)) { say(`${tag(m.id)} missing from presence without a bye`); missing.set(m.id, { member: m, since: now }); }
    }
    for (const id of after) if (missing.delete(id)) say(`${tag(id)} back in presence`);
    rt.presenceSeen = true;
    rt.listed = list;
    refreshMembers();
    if (rt.earlyRelay) { const raw = rt.earlyRelay; rt.earlyRelay = null; receive(raw); }
    hostDuty();
  }
  const talkingUnlisted = () => state && self ? [...heard].filter(([id, at]) => clock.now() - at < LIVE_MS && id !== self!.id && known.has(id) && !missing.has(id) && !isListed(id) && !isOut(id) && (!known.get(id)!.knock || admitted.has(id))).map(([id]) => id) : [];
  function refreshMembers() {
    if (!state || !self) return;
    checkWake();
    const me = self, upToDate = rt.listed.some((m) => m.id === me.id && (m.seq ?? 0) >= (me.seq ?? 0));
    rt.staleSince = !rt.presenceSeen || upToDate ? null : rt.staleSince ?? clock.now();
    if (rt.presenceSeen && upToDate) rt.unconfirmed = 0;
    const others = rt.listed.filter((m) => m.id !== me.id && !missing.has(m.id) && !ghosts.has(m.id) && !isOut(m.id))
      .map((m) => {
        let c = m.knock && admitted.has(m.id) ? { ...m, knock: undefined } : m;
        const at = freshPosition(m.id);
        if (at?.stalled !== undefined && at.stalled !== !!m.buffering) c = { ...c, buffering: at.stalled };
        return isLost(c.id) ? { ...c, lost: true } : c;
      });
    const lost = [...missing.values()].filter((x) => !isOut(x.member.id)).map((x) => ({ ...x.member, ...(isLost(x.member.id) ? { lost: true } : { reconnecting: true }) }));
    const members = [...others.filter((m) => !m.knock), ...lost, ...talkingUnlisted().map((id) => ({ ...known.get(id)!, knock: undefined, reconnecting: true })), me]
      .sort((a, b) => a.joinedAt - b.joinedAt || a.id.localeCompare(b.id));
    const knockers = others.filter((m) => m.knock && answered.get(m.id)?.refuse === undefined), present = members.filter((m) => !m.lost && !m.knock);
    const hostId = ((state.rules.host ? present.find((m) => m.id === state!.rules.host) : undefined) ?? present[0])?.id ?? null, before = state.hostId;
    const sameMember = (a: Member, b: Member) =>
      a.id === b.id && a.name === b.name && a.avatar === b.avatar && a.joinedAt === b.joinedAt &&
      a.waiting === b.waiting && a.buffering === b.buffering && a.away === b.away &&
      a.knock === b.knock && a.seq === b.seq && a.lost === b.lost && a.reconnecting === b.reconnecting;
    const sameList = (a: Member[], b: Member[]) => a.length === b.length && a.every((m, i) => sameMember(m, b[i]));
    if (before === hostId && sameList(state.members, members) && sameList(state.knockers, knockers)) return;
    update({ members, knockers, hostId });
    if (before && before !== hostId && hostId === me.id && state.playback) {
      if (rt.localRelease) { sendRules(); rt.localRelease = false; publishEdit(state.playback, { held: false }); }
      else broadcastState();
    }
    if (before !== hostId) say(`host is now ${hostId === me.id ? "me" : tag(hostId)}`);
    if (rt.presenceSeen && before && hostId && before !== hostId) note(members.find((m) => m.id === hostId) ?? null, t("social.party.noteIsHost"));
  }

  function duty() {
    if (!state || !self) return;
    checkWake();
    const now = clock.now();
    // A disconnected guest can miss the release. A hold is a temporary lease,
    // never a permanent user pause. Expire it locally without issuing an edit.
    expireHold();
    if (!state.playback && state.status === "live" && now - lastHello >= HEAL_MS) { say("no timeline yet: asked again"); hello(); }
    if (rt.staleSince != null && now - rt.staleSince >= HEAL_MS && link && !rt.cancelEntry && state.status === "live") {
      rt.staleSince = now;
      if (rt.unconfirmed >= 2) reopen(`the server's copy of my entry is still out of date after sending it again (#${self.seq ?? 0}): reconnecting`);
      else { say(`the server's copy of my entry is out of date: sending it again (#${self.seq ?? 0})`); sendEntry(0); }
    }
    let gone = false;
    const markGone = (m: Member, why: string, since: number, show = true) => {
      say(`${tag(m.id)} gone: ${why} not heard from for ${Math.round((now - since) / 1000)} s`);
      if (show && !state!.quiet && !isOut(m.id)) note(m, t("social.party.noteLeft"));
      gone = true;
    };
    for (const [id, { member, since }] of missing) {
      if (!isLost(id) || now - Math.max(since, (heard.get(id) ?? -Infinity) + LIVE_MS) < GONE_MS) continue;
      const seen = heard.get(id) ?? since;
      missing.delete(id);
      heard.delete(id);
      markGone(member, "missing from presence,", seen);
    }
    for (const m of state.status === "live" ? rt.listed : []) {
      if (m.id === self.id || missing.has(m.id) || ghosts.has(m.id) || now - (heard.get(m.id) ?? now) < GHOST_MS + GONE_MS) continue;
      ghosts.add(m.id);
      markGone(m, "in presence, but", heard.get(m.id)!, !m.knock);
    }
    if (gone && !state.quiet) deps.chime("leave");
    for (const id of pinged.keys()) askIfStale(id);
    for (const [id, at] of heard) if (now - at < LIVE_MS && !isOut(id) && id !== self.id && (!isListed(id) || missing.has(id))) askForEntry(id, "talking, but missing from my presence list");
    const sig = (ms: Member[]) => ms.map((m) => m.id).sort().join();
    if (gone || sig(state.members.filter((m) => m.lost)) !== sig(state.members.filter((m) => m.id !== self!.id && isLost(m.id))) || sig(state.members.filter((m) => m.reconnecting && !missing.has(m.id))) !== talkingUnlisted().sort().join())
      refreshMembers();
    hostDuty();
  }
  function hostDuty() {
    const p = state?.playback;
    if (!p || !isHost()) return;
    if (state!.rules.host && state!.rules.host !== self!.id) return setRules({ host: self!.id });
    if (state!.rules.v === 0) return setRules({});
    if (rt.localRelease) { rt.localRelease = false; return publishEdit(p, { held: false }); }
    const now = clock.now();
    for (const k of rt.listed.filter((m) => m.knock && !isOut(m.id) && answered.get(m.id)?.refuse !== "denied")) {
      const a = answered.get(k.id);
      if (a && now - a.at < LIMIT.duty) continue;
      if (state!.rules.locked) answerKnock(k.id, "locked");
      else if (admitted.has(k.id) || !(state!.rules.approve || wasRemoved(k))) answerKnock(k.id);
    }
    for (const m of state!.members) state!.rules.wait && m.waiting && !m.away && !m.lost ? waitingSince.set(m.id, waitingSince.get(m.id) ?? now) : waitingSince.delete(m.id);
    for (const id of waitingSince.keys()) if (!inRoom(id)) waitingSince.delete(id);
    const loading = !p.paused && [...waitingSince.values()].some((since) => now - since < LIMIT.holdMax);
    const stalled = stallsHeld(state!.members, state!.rules.stall && !p.paused && !loading);
    const hold = canHold(loading, stalled);
    if (hold !== p.held) partyAct(hold && !loading ? { held: true, position: stallPosition(stalled, p) } : { held: hold });
  }
  function freshPosition(id: string) {
    const at = state?.positions[id];
    return at && at.videoId === state?.playback?.media.videoId && clock.now() - at.at < LIMIT.positionFresh ? at : undefined;
  }
  function isStalled(m: Member) {
    if (m.waiting || m.away || m.lost) return false;
    const at = state?.positions[m.id];
    if (at?.stalled !== undefined) return freshPosition(m.id)?.stalled === true;
    const start = bufferingSince.get(m.id);
    return m.buffering && start && start.videoId === state?.playback?.media.videoId && clock.now() - start.at < LIVE_MS;
  }
  function stallsHeld(members: Member[], on: boolean) {
    const now = clock.now();
    const stalling = on ? members.filter(isStalled) : [];
    for (const id of stallSince.keys()) if (!stalling.some((m) => m.id === id)) stallSince.delete(id);
    for (const [id, holds] of stallHolds) {
      const recent = holds.filter((t) => now - t < STALL_WINDOW_MS);
      if (recent.length) stallHolds.set(id, recent);
      else stallHolds.delete(id);
    }
    const ready = stalling.filter((m) => {
      const since = stallSince.get(m.id);
      if (since === undefined) { stallSince.set(m.id, now); later(hostDuty, STALL_SETTLE_MS); return false; }
      if (now - since < STALL_SETTLE_MS || now - since >= STALL_HOLD_MAX_MS) return false;
      const holds = stallHolds.get(m.id) ?? [];
      return holds.includes(since) || holds.length < STALL_HOLDS_MAX;
    });

    return ready;
  }
  function canHold(loading: boolean, stalled: Member[]) {
    const now = clock.now(), needed = loading || stalled.length > 0;
    // Both reasons share a cooldown. A new waiter or a change of reason
    // cannot extend a hold that's already running.
    rt.roomHolds = rt.roomHolds.filter((h) => now - h.end < STALL_WINDOW_MS);
    if (rt.hold && (!needed || loading !== rt.hold.loading || now >= rt.hold.until)) {
      rt.roomHolds.push({ start: rt.hold.start, end: now, loading: rt.hold.loading });
      rt.hold = null;
      rt.cooldownUntil = now + LIMIT.cooldown;
    }
    if (!rt.hold) {
      if (!needed || now < rt.cooldownUntil) return false;
      const recent = rt.roomHolds.filter((h) => h.loading === loading);
      if (!loading && recent.length >= STALL_HOLDS_MAX) return false;
      const spent = recent.reduce((sum, h) => sum + h.end - Math.max(h.start, now - STALL_WINDOW_MS), 0);
      const remaining = (loading ? LOAD_BUDGET_MS : STALL_BUDGET_MS) - spent;
      const start = rt.heldAt ?? now;
      const until = start + Math.min(remaining, loading ? LIMIT.holdMax : STALL_HOLD_MAX_MS);
      if (until <= now) return false;
      rt.hold = { start, until, loading };
      later(hostDuty, until - now);
    }
    for (const m of stalled) {
      const holds = stallHolds.get(m.id) ?? [], since = stallSince.get(m.id)!;
      if (holds.includes(since)) continue;
      stallHolds.set(m.id, [...holds, since]);
      say(`holding for ${tag(m.id)}: buffering`);
    }
    return true;
  }
  const stallPosition = (stalled: Member[], p: Playback) => {
    const room = expectedPosition(p);
    const stops = stalled.map((m) => freshPosition(m.id)).filter((at): at is MemberPosition =>
      !!at?.stalled && at.paused && room - at.position > 0 && room - at.position <= LIMIT.stallRewind);
    return stops.length ? Math.min(...stops.map((at) => at.position)) : room;
  };

  function describe(prev: Playback, next: Playback) {
    if (next.held !== prev.held) return;
    const who = findMember(next.by) ?? null;
    if (prev.media.videoId !== next.media.videoId) return note(who, next.media.label ? t("social.party.notePutOn", { title: next.media.label }) : t("social.party.noteChangedPlaying"));
    if (JSON.stringify(prev.media) !== JSON.stringify(next.media)) return;
    if (prev.paused !== next.paused) return note(who, next.paused ? t("social.party.notePaused") : t("social.party.noteResumed"));
    if (Math.abs(next.position - expectedPosition(prev)) > 3) note(who, t("social.party.noteJumpedTo", { time: deps.formatTime(next.position) }));
  }
  const describeTimeline = (tl: Timeline) => `v${tl.v} by ${tag(tl.by)}: ${tl.paused ? "paused" : "playing"}${tl.held ? ", held" : ""} at ${tl.position.toFixed(1)} s`;
  const describeEntry = (m: Member) => {
    const f = [m.knock && "knocking", m.waiting && "loading", m.away && "away", m.buffering && "buffering"].filter(Boolean);
    return `${tag(m.id)}${m.id === self?.id ? " (me)" : ""} #${m.seq ?? 0}${f.length ? ` ${f.join(" ")}` : ""}`;
  };
  const sayHeard = (msg: PartyMessage) => {
    if (msg.t === "hello" || msg.t === "bye" || msg.t === "end") say(`${msg.t} from ${tag(msg.from)}`);
    else if (msg.t === "admit" || msg.t === "kick" || msg.t === "refuse") say(`${msg.t} ${tag(msg.to)}${msg.t === "refuse" ? ` (${msg.why})` : ""} from ${tag(msg.from)}`);
  };
  const partyLog = (about: string[] = []) => log.text([...about, ...(state ? [
    `Now: me ${tag(state.me)}, host ${tag(state.hostId)}, ${state.status}${state.knocking ? ", knocking" : ""}; round trip ${rt.rtts.length ? `${Math.round(Math.min(...rt.rtts))} ms` : "not measured"}`,
    `Members: ${state.members.map((m) => `${tag(m.id)} ${memberStatus(m, state!.playback)}`).join(", ")}`,
    ...(state.playback ? [`Timeline: ${describeTimeline(state.playback)}`] : []),
  ] : ["Now: not in a party"])]);

  return {
    getParty: () => state, partyLog, getExit: () => exit, subscribe, subscribeExit, expectedPosition,
    dismissExit: () => { if (exit) { exit = null; emitExit(); } },
    partyPosition: (videoId: string) => (state?.playback?.media.videoId === videoId ? expectedPosition(state.playback) : undefined),
    startParty, joinParty, leaveParty, partyAct, behind, syncEveryone, sendReaction, sendChat, setRules, kick,
    setPartyWaiting: (waiting: boolean) => self && self.waiting !== waiting && track({ waiting }),
    setPartyBuffering: (buffering: boolean) => self && !!self.buffering !== buffering && track({ buffering }, buffering ? SETTLE_MS : 0),
    setPartyAway: (away: boolean, waiting = self?.waiting) => {
      if (!self) return;
      const loading = !away && !!waiting;
      if (!!self.away !== away || self.waiting !== loading || (away && self.buffering)) {
        track({ away, waiting: loading, ...(away && { buffering: false }) });
      }
    },
    reportPosition: (videoId: string, position: number, paused: boolean, stalled = false) => isActive() && send({ t: "at", from: self!.id, seq: ++rt.positionSeq, videoId, position, paused, lag: myLag(), stalled }),
    syncNow: () => state && update({ resync: state.resync + 1 }),
    setQuiet: (on: boolean) => { if (quiet !== on) { quiet = on; update({ quiet }); } },
    makeHost: (id: string) => state?.members.some((m) => m.id === id && !m.lost) && setRules({ host: id }),
    admit: (id: string) => {
      if (!isHost()) return;
      const key = known.get(id)?.who;
      answerKnock(id);
      if (key && isOut(key)) setRules({ out: state!.rules.out.filter((o) => o !== key) });
    },
    deny: (id: string) => { if (isHost()) { answerKnock(id, "denied"); refreshMembers(); } },
    endParty: () => { if (isHost()) { send({ t: "end", from: self!.id }); leaveParty(); } },
  };
}

const INVITE_URL_CODE = new RegExp(`://(?:[^\\s/]+/)*party/([A-Za-z0-9]{${CODE_LENGTH}})(?![A-Za-z0-9])`, "i");
const INVITE_PATH_CODE = new RegExp(`(?:^|\\s)party/([A-Za-z0-9]{${CODE_LENGTH}})(?![A-Za-z0-9])`, "i");
const INVITE_LABEL_CODE = new RegExp(`\\bparty\\s+code\\s*[:#-]?\\s*([A-Za-z0-9](?:[\\s-]?[A-Za-z0-9]){${CODE_LENGTH - 1}})(?![A-Za-z0-9])`, "i");

export function normalizeCode(input: string): string {
  const extracted =
    INVITE_URL_CODE.exec(input)?.[1] ??
    INVITE_LABEL_CODE.exec(input)?.[1] ??
    INVITE_PATH_CODE.exec(input)?.[1];
  return (extracted ?? input).toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, CODE_LENGTH);
}
export type MemberStatus = "Disconnected" | "Reconnecting" | "Away" | "Loading" | "Buffering" | "Paused" | "Watching";
export const memberStatus = (m: Member, playback: Playback | null): MemberStatus =>
  m.lost ? "Disconnected" : m.reconnecting ? "Reconnecting" : m.away ? "Away" : m.waiting ? "Loading" : m.buffering ? "Buffering" : playback?.paused ? "Paused" : "Watching";
