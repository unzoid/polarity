import { backend } from "../account";
import { createStore } from "../store";
import { askToJoin, createJoinDesk, type AskProgress, type JoinDeps, type JoinDesk, type JoinMode, type JoinRequest } from "./discordJoin";
import { getParty, joinParty } from "./party";
import type { Member } from "./room";

const deps: JoinDeps = {
  connect(topic, onMessage, onReady, onClose) {
    const party = backend?.party;
    if (!party) return { send: () => {}, close: () => {} };
    const { send, close } = party.connect(
      topic,
      { id: crypto.randomUUID(), name: "", avatar: "", joinedAt: Date.now(), waiting: false },
      {
        onMessage,
        onPresence: () => {},
        onStatus: (s) => {
          if (s === "joined") onReady();
          else if (s === "closed" || s === "error") onClose?.();
        },
      },
    );
    return { send, close };
  },
  randomBytes: (n) => crypto.getRandomValues(new Uint8Array(n)),
  newId: () => crypto.randomUUID(),
  after: (fn, ms) => { const t = window.setTimeout(fn, ms); return () => window.clearTimeout(t); },
  subtle: crypto.subtle,
};

interface DeskState { token: string | null; party: string | null; requests: JoinRequest[]; }
const NO_DESK: DeskState = { token: null, party: null, requests: [] }, deskStore = createStore<DeskState>(NO_DESK);
let desk: JoinDesk | null = null, deskCode: string | null = null, deskParty: string | null = null, mode: JoinMode = "ask";

function changed() {
  const token = desk && !getParty()?.rules.locked ? desk.token() : null;
  const requests = desk?.requests() ?? [], prev = deskStore.get();
  if (token === prev.token && requests.length === prev.requests.length && requests.every((r, i) => r.id === prev.requests[i]?.id)) return;
  deskStore.set(token || requests.length ? { token, party: token ? deskParty : null, requests } : NO_DESK);
}

export function runJoinDesk(code: string | null, joinMode: JoinMode) {
  mode = joinMode;
  const wanted = code && joinMode !== "nobody" ? code : null;
  if (wanted === deskCode) return changed();
  desk?.stop();
  desk = null;
  deskCode = wanted;
  deskParty = wanted ? deps.newId() : null;
  if (wanted) {
    desk = createJoinDesk(
      deps,
      () => { const p = getParty(); return { code: p && p.code === wanted && !p.knocking ? p.code : null, locked: !!p?.rules.locked }; },
      () => mode,
    );
    desk.subscribe(changed);
  }
  changed();
}
export const refreshJoinDesk = () => changed();
export const answerJoinRequest = (id: string, allow: boolean) => desk?.answer(id, allow);
export const useJoinDesk = deskStore.use;

export interface LinkJoin { id: number; progress: "confirm" | AskProgress | "joining"; name?: string; error?: string; }
const linkJoinStore = createStore<LinkJoin | null>(null);
let cancelLinkJoin: (() => void) | null = null, confirmed: (() => void) | null = null, nextJoin = 1;

export function joinFromLink(token: string, me: Pick<Member, "name" | "avatar"> | null) {
  dismissLinkJoin();
  const id = nextJoin++, fail = (error: string) => linkJoinStore.set({ id, progress: "asking", error });
  if (!me || !backend) return fail("Sign in to Polarity to join watch parties.");
  if (getParty()) return fail("You're already in a watch party. Leave it first to join another one.");
  linkJoinStore.set({ id, progress: "confirm", name: me.name });
  confirmed = () => {
    const mine = () => linkJoinStore.get()?.id === id;
    const req = askToJoin(deps, token, me.name, (progress) => mine() && linkJoinStore.set({ id, progress }));
    cancelLinkJoin = req.cancel;
    linkJoinStore.set({ id, progress: "asking" });
    req.done
      .then((code) => {
        if (!mine()) return;
        linkJoinStore.set({ id, progress: "joining" });
        return joinParty(code, me).then(() => mine() && linkJoinStore.set(null));
      })
      .catch((e: Error) => mine() && e.message !== "cancelled" && linkJoinStore.set({ id, progress: "asking", error: e.message }));
  };
}
export const confirmLinkJoin = () => { const go = confirmed; confirmed = null; go?.(); };
export const dismissLinkJoin = () => { cancelLinkJoin?.(); cancelLinkJoin = confirmed = null; linkJoinStore.set(null); };
export const useLinkJoin = linkJoinStore.use;
