import { useSyncExternalStore } from "react";
import { backend } from "../account";
import type { FriendPresence } from "../account/backend";
import { createFriends } from "./friends";
import { closePartySurface, openPartySurface, usePartySurface } from "../party/surface";
import { createStore } from "../store";

export * from "./messages";
export { FOLLOW_MAX, INVITE_MS, TRACK_MS, type FriendInvite, type FriendsState, type OwnShown } from "./friends";

export const friends = createFriends({
  friends: () => backend?.friends ?? null,
  now: () => performance.now(),
  after(fn, ms) {
    const t = window.setTimeout(fn, ms);
    return () => window.clearTimeout(t);
  },
});

export const friendsAvailable = () => !!backend;
export const useFriends = () => useSyncExternalStore(friends.subscribe, friends.get);

const watchingStore = createStore<FriendPresence["watching"] | null>(null);
export function setWatching(w: FriendPresence["watching"] | null) {
  const cur = watchingStore.get();
  if (w && cur ? w.metaId === cur.metaId && w.title === cur.title && w.label === cur.label : w === cur) return;
  watchingStore.set(w);
}
export const useWatching = watchingStore.use;

export function setFriendsOpen(open: boolean) {
  if (!open) return closePartySurface("friends");
  openPartySurface("friends");
  void friends.refresh();
}

export const useFriendsOpen = () => usePartySurface() === "friends";
