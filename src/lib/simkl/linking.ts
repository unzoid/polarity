import { useListSpace } from "../lists/useListLink";
import { num, str } from "../parse";
import { createLinkLifecycle, createMediaLinkStore, useServiceLink, type LinkLifecycleDeps, type ServiceLinkState } from "../syncCore/link";
import { SimklSignedOut, type SimklCaller } from "./api";
import { refreshSimkl, revokeSimkl, simklViewer, type SimklTokens } from "./signIn";

export interface SimklLink { token: string; expiresAt: number; refreshToken: string; account: number; name: string; watchlist?: boolean; refused?: boolean }
export type SimklLinkDeps = LinkLifecycleDeps<SimklLink, { account: number; name: string }, SimklCaller>;
export type SimklLinkState = ServiceLinkState;
export class SimklReadOnly extends Error { constructor() { super("Simkl gave read-only access"); this.name = "SimklReadOnly"; } }

export const { name: simklLinkName, setStorage: setSimklLinkStorage, read: readSimklLink, get: getSimklLink, save: saveSimklLink, remove: removeSimklLink } =
  createMediaLinkStore<SimklLink>("simkl", (v) => {
    const account = num(v.account);
    return account === undefined ? undefined : { account, name: str(v.name) || `Simkl ${account}` };
  });

export const { onLinkChange: onSimklLinkChange, linkChanged: simklLinkChanged, onLinked: onSimklLinked, liveLink: liveSimklLink, link: linkSimkl, unlink: unlinkSimkl, linkState: simklLinkState } =
  createLinkLifecycle<SimklLink, SimklTokens, { account: number; name: string }, SimklCaller>({
    isSignedOut: (e) => e instanceof SimklSignedOut, revokeToken: (link) => link.refreshToken,
    sameAccount: (before, who) => before.account === who.account,
    buildLink: ({ token, refreshToken, expiresAt }, { account, name }) => ({ token, refreshToken, expiresAt, account, name }),
    beforeLink: async (tokens, deps) => { if (!tokens.canWrite) { await deps.revoke(tokens.refreshToken).catch(() => undefined); throw new SimklReadOnly(); } },
    getLink: getSimklLink, saveLink: saveSimklLink, removeLink: removeSimklLink,
    refresh: (link, now) => refreshSimkl(link, { now }), viewer: simklViewer, revoke: (t) => revokeSimkl(t),
  });

export function useSimklLink() {
  const space = useListSpace();
  return useServiceLink(space, () => getSimklLink(space), onSimklLinkChange, simklLinkState);
}
