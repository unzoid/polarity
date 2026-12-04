import { useSyncExternalStore } from "react";
import { backend } from "../account";
import { formatTime } from "../format";
import type { Stream } from "../types";
import type { StreamHint } from "./messages";
import { createPartyRoom, type PartyState } from "./room";
import { partyChime } from "./sounds";

export { PARTY_REACTIONS, type PartyMedia, type PartyReactionEmoji, type StreamHint } from "./messages";
export {
  BEHIND_SHOWN, CODE_LENGTH, memberStatus, normalizeCode,
  type Member, type MemberPosition, type MemberStatus, type PartyChatMessage,
  type PartyExit, type PartyNote, type PartyReaction, type PartyState, type Playback,
} from "./room";

const room = createPartyRoom({
  party: () => backend?.party ?? null,
  clock: {
    now: () => performance.now(), wall: () => Date.now(),
    every: (fn, ms) => { const t = window.setInterval(fn, ms); return () => window.clearInterval(t); },
    after: (fn, ms) => { const t = window.setTimeout(fn, ms); return () => window.clearTimeout(t); },
  },
  chime: partyChime, formatTime,
  newId: () => crypto.randomUUID(),
  randomBytes: (n) => crypto.getRandomValues(new Uint8Array(n)),
});

export const {
  getParty, expectedPosition, partyPosition, startParty, joinParty, leaveParty, partyAct,
  setPartyWaiting, setPartyBuffering, setPartyAway, reportPosition, behind, syncNow, syncEveryone,
  sendReaction, sendChat, setQuiet, setRules, makeHost, kick, admit, deny, endParty, dismissExit, partyLog,
} = room;

export const partyAvailable = () => !!backend;
export const useParty = () => useSyncExternalStore(room.subscribe, room.getParty);

/** Subscribe to a derived slice of party state so unrelated position/chat/reaction ticks never re-render. */
export function usePartySelector<T>(selector: (party: PartyState | null) => T): T {
  return useSyncExternalStore(room.subscribe, () => selector(room.getParty()));
}

export const usePartyExit = () => useSyncExternalStore(room.subscribeExit, room.getExit);
export const streamHint = (s?: Stream): StreamHint | undefined => {
  const release = s ? (s.title ?? s.description ?? "").split("\n")[0].trim() : "";
  return release ? { release } : undefined;
};
export const sameFile = (s: Stream, hint: StreamHint) => {
  const h = streamHint(s);
  return !!h && !!hint.release && hint.release.toLowerCase() === h.release?.toLowerCase();
};
