import { useListSpace } from "../lists/useListLink";
import { str } from "../parse";
import { createLinkLifecycle, createMediaLinkStore, useServiceLink, type LinkLifecycleDeps, type ServiceLinkState } from "../syncCore/link";
import { TraktSignedOut, type TraktCaller } from "./api";
import { refreshTrakt, revokeTrakt, traktViewer, type TraktTokens } from "./signIn";

export interface TraktLink { token: string; expiresAt: number; refreshToken: string; slug: string; name: string; watchlist?: boolean; refused?: boolean }
export type TraktLinkDeps = LinkLifecycleDeps<TraktLink, { slug: string; name: string }, TraktCaller>;
export type TraktLinkState = ServiceLinkState;

export const { name: traktLinkName, setStorage: setTraktLinkStorage, read: readTraktLink, get: getTraktLink, save: saveTraktLink, remove: removeTraktLink } =
  createMediaLinkStore<TraktLink>("trakt", (v) => { const slug = str(v.slug); return slug ? { slug, name: str(v.name) ?? slug } : undefined; });

export const { onLinkChange: onTraktLinkChange, linkChanged: traktLinkChanged, onLinked: onTraktLinked, liveLink: liveTraktLink, link: linkTrakt, unlink: unlinkTrakt, linkState: traktLinkState } =
  createLinkLifecycle<TraktLink, TraktTokens, { slug: string; name: string }, TraktCaller>({
    isSignedOut: (e) => e instanceof TraktSignedOut, revokeToken: (link) => link.token,
    sameAccount: (before, who) => before.slug === who.slug, buildLink: (tokens, who) => ({ ...tokens, slug: who.slug, name: who.name }),
    getLink: getTraktLink, saveLink: saveTraktLink, removeLink: removeTraktLink,
    refresh: (link, now) => refreshTrakt(link, { now }), viewer: traktViewer, revoke: (t) => revokeTrakt(t),
  });

export function useTraktLink() {
  const space = useListSpace();
  return useServiceLink(space, () => getTraktLink(space), onTraktLinkChange, traktLinkState);
}
