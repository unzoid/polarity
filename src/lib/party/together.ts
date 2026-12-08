import { api } from "../api";
import { createStore } from "../store";
import type { Readiness } from "../types";
import { checkLink, isStreamLink, linkMedia, youtubeId, youtubeLinkProblem } from "./links";
import { getParty, partyAct, startParty } from "./party";
import type { Member } from "./room";

type Me = Pick<Member, "name" | "avatar">;
const PAGE = "Answered with a page, not a video";

export async function watchLink(
  input: string, me: Me,
  { position = 0, ready = api.streamReady, wanted = () => true }: { position?: number; ready?: (url: string) => Promise<Readiness>; wanted?: () => boolean } = {},
): Promise<string | null> {
  const link = checkLink(input);
  if (!link.ok) return link.reason;
  const problem = youtubeLinkProblem(link.url);
  if (problem) return problem;
  if (!youtubeId(link.url)) {
    let r: Readiness;
    try { r = await ready(link.url); } catch (e) { return `That link couldn't be checked: ${(e as Error).message}`; }
    if (r.state === "notReady" && !(r.reason === PAGE && isStreamLink(link.url))) {
      return r.reason === PAGE
        ? "That page isn't a video Polarity can play. Paste a YouTube video's link, or the address of a video file or stream (.mp4, .mkv, .m3u8, .mpd…)."
        : `That link didn't play: ${r.reason}.`;
    }
  }
  if (!wanted()) return null;
  const media = linkMedia(link.url);
  const party = getParty();
  if (party?.knocking) return "You're joining a watch party. Try again once you're in.";
  if (party?.playback) {
    if (!partyAct({ media, position, paused: false })) return "Only the host controls playback in this party.";
  } else startParty(media, position, false, me);
  return null;
}

export type TogetherOffer = { id: number; url: string; at: number; name?: string; inParty: boolean; busy?: boolean; error?: string };
const offerStore = createStore<TogetherOffer | null>(null);
let me: Me | null = null, nextOffer = 1;

export function offerTogether(link: { url: string; at: number; name?: string }, profile: Me | null) {
  const cur = offerStore.get();
  if (cur && !cur.error) return;
  me = profile;
  const party = getParty();
  const error = !profile ? "Sign in to Polarity to watch together."
    : party && (party.knocking || !party.playback) ? "You're joining a watch party. Try again once you're in." : undefined;
  offerStore.set({ id: nextOffer++, ...link, inParty: !!party && !party.knocking && !!party.playback, ...(error ? { error } : {}) });
}

export function confirmTogether(ready?: (url: string) => Promise<Readiness>) {
  const at = offerStore.get();
  if (!at || at.busy || at.error || !me) return;
  const mine = () => offerStore.get()?.id === at.id;
  offerStore.set({ ...at, busy: true });
  void watchLink(at.url, me, { position: at.at, ready, wanted: mine }).then((error) => {
    if (mine()) offerStore.set(error ? { ...at, busy: false, error } : null);
  });
}

export const dismissTogether = () => offerStore.set(null);
export const useTogether = offerStore.use;
