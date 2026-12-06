import { useEffect, useMemo, useState } from "react";
import { isRecord, num, str } from "../parse";
import { keychainStorage, type KeyStorage } from "../platform/keychain";
import { createListeners } from "../store";
import { spaceKey, type BaseLink, type Space, type TokenCaller } from "./http";

export function createKeychainLinkStore<L, K extends unknown[]>(keyOf: (...args: K) => string, parse: (v: Record<string, unknown>) => L | undefined) {
  let storage: KeyStorage | undefined;
  const store = () => (storage ??= keychainStorage());
  const read = (raw: unknown): L | undefined => {
    if (typeof raw !== "string") return undefined;
    try { const v: unknown = JSON.parse(raw); return isRecord(v) ? parse(v) : undefined; } catch { return undefined; }
  };
  return {
    setStorage: (s: KeyStorage | undefined) => { storage = s; }, read,
    get: async (...args: K): Promise<L | undefined> => read(await store().getItem(keyOf(...args))),
    save: (...args: [...K, L]): Promise<void> => store().setItem(keyOf(...(args.slice(0, -1) as unknown as K)), JSON.stringify(args[args.length - 1])),
    remove: (...args: K): Promise<void> => store().removeItem(keyOf(...args)),
  };
}

export function createMediaLinkStore<L extends BaseLink & { refreshToken: string; watchlist?: boolean }>(
  service: string, readExtra: (v: Record<string, unknown>) => Omit<L, keyof BaseLink | "refreshToken" | "watchlist"> | undefined,
) {
  const name = spaceKey(`polar.link.${service}`);
  return {
    name,
    ...createKeychainLinkStore<L, [Space]>(name, (v) => {
      const [token, refreshToken, expiresAt] = [str(v.token), str(v.refreshToken), num(v.expiresAt)];
      const extra = token && refreshToken && expiresAt !== undefined ? readExtra(v) : undefined;
      return extra && ({ token, refreshToken, expiresAt, ...extra, ...(v.watchlist === true ? { watchlist: true } : {}), ...(v.refused === true ? { refused: true } : {}) } as L);
    }),
  };
}

export function useRefreshOn(...subscribes: ((cb: () => void) => () => void)[]) {
  const [version, setVersion] = useState(0);
  useEffect(() => { const offs = subscribes.map((sub) => sub(() => setVersion((v) => v + 1))); return () => offs.forEach((off) => off()); }, []);
  return version;
}

export function useServiceLink<L, S>(
  space: Space, readLink: () => Promise<L | undefined>, onChange: (cb: () => void) => () => void,
  stateOf: (link: L | undefined) => S, deps: readonly unknown[] = [],
): { space: Space; link: L | undefined; state: S | undefined } {
  const [read, setRead] = useState<{ space: Space; link: L | undefined }>(), version = useRefreshOn(onChange);
  useEffect(() => {
    let live = true;
    readLink().then((link) => live && setRead({ space, link }), () => live && setRead({ space, link: undefined }));
    return () => { live = false; };
  }, [space, version, ...deps]);
  const ready = read?.space === space;
  const link = ready ? read.link : undefined;
  const state = ready ? stateOf(read.link) : undefined;
  return useMemo(() => ({ space, link, state }), [space, link, state]);
}

export function createRefreshLock<T>() {
  const pending = new Map<string, Promise<T>>();
  return (key: string, run: () => Promise<T>): Promise<T> => {
    const mine = (pending.get(key)?.catch(() => undefined) ?? Promise.resolve()).then(run);
    pending.set(key, mine);
    void mine.finally(() => pending.get(key) === mine && pending.delete(key)).catch(() => {});
    return mine;
  };
}

export async function resolveRefreshableLink<L extends { expiresAt: number; refused?: boolean }>(opts: {
  now: number; renew: boolean; refreshAhead: number;
  getLink: () => Promise<L | undefined>; saveLink: (link: L) => Promise<void>; refresh: (link: L, now: number) => Promise<L>;
  isSignedOut: (e: unknown) => boolean; onRefused?: () => void; canUse?: (link: L | undefined, now: number) => link is L; canRefresh?: (link: L) => boolean;
}): Promise<L | undefined> {
  const link = await opts.getLink();
  if (!link || (opts.canUse ? !opts.canUse(link, opts.now) : link.refused)) return undefined;
  if (opts.canRefresh && !opts.canRefresh(link)) return opts.renew || link.expiresAt <= opts.now ? undefined : link;
  if (!opts.renew && link.expiresAt - opts.now > opts.refreshAhead) return link;
  try {
    const fresh = await opts.refresh(link, opts.now);
    const cur = await opts.getLink();
    if (!cur || ("token" in cur && "token" in link && cur.token !== link.token)) return undefined;
    await opts.saveLink(fresh);
    return fresh;
  } catch (e) {
    if (!opts.isSignedOut(e)) { if (link.expiresAt > opts.now && !opts.renew) return link; throw e; }
    const cur = await opts.getLink();
    if (cur && (!("token" in cur && "token" in link) || cur.token === link.token)) {
      await opts.saveLink({ ...cur, refused: true });
      opts.onRefused?.();
    }
    return undefined;
  }
}

export type ServiceLinkState = "none" | "linked" | "refused";
export const serviceLinkState = <L extends { refused?: boolean }>(link: L | undefined): ServiceLinkState => !link ? "none" : link.refused ? "refused" : "linked";

export interface LinkLifecycleDeps<L, V, C = TokenCaller> {
  now: () => number; getLink: (space: Space) => Promise<L | undefined>; saveLink: (space: Space, link: L) => Promise<void>;
  removeLink: (space: Space) => Promise<void>; refresh: (link: L, now: number) => Promise<L>;
  viewer: (caller: C) => Promise<V>; revoke: (token: string) => Promise<void>; changed: (space: Space, linked: boolean) => void;
}

export function createLinkLifecycle<L extends BaseLink & { watchlist?: boolean }, T extends { token: string }, V, C extends { token?: string } = TokenCaller>(
  cfg: Pick<LinkLifecycleDeps<L, V, C>, "getLink" | "saveLink" | "removeLink" | "refresh" | "viewer" | "revoke"> & {
    isSignedOut: (e: unknown) => boolean; revokeToken: (link: L) => string; sameAccount: (before: L, who: V) => boolean;
    buildLink: (tokens: T, who: V) => L; beforeLink?: (tokens: T, deps: LinkLifecycleDeps<L, V, C>) => Promise<void>;
  },
) {
  type D = LinkLifecycleDeps<L, V, C>;
  const listeners = createListeners(), linkHooks = createListeners<[Space, boolean]>(), lock = createRefreshLock<L | undefined>();
  const defaults = (): D => ({ now: Date.now, ...cfg, changed: (space, linked) => (linkHooks.emit(space, linked), listeners.emit()) });
  return {
    onLinkChange: listeners.subscribe, linkChanged: listeners.emit, onLinked: linkHooks.subscribe,
    linkState: serviceLinkState as (link: L | undefined) => ServiceLinkState,
    liveLink: (space: Space, renew = false, deps: D = defaults()) =>
      lock(space ?? "local", () => resolveRefreshableLink({
        now: deps.now(), renew, refreshAhead: 24 * 60 * 60_000, getLink: () => deps.getLink(space), saveLink: (next) => deps.saveLink(space, next),
        refresh: deps.refresh, isSignedOut: cfg.isSignedOut, onRefused: () => deps.changed(space, true),
      })),
    link: async (space: Space, tokens: T, deps: D = defaults()): Promise<L> => {
      await cfg.beforeLink?.(tokens, deps);
      const who = await deps.viewer({ token: tokens.token } as C), next = cfg.buildLink(tokens, who);
      const before = await deps.getLink(space).catch(() => undefined);
      if (before && cfg.sameAccount(before, who) && before.watchlist) next.watchlist = true;
      await deps.saveLink(space, next);
      deps.changed(space, true);
      return next;
    },
    unlink: async (space: Space, deps: D = defaults()): Promise<void> => {
      const existing = await deps.getLink(space).catch(() => undefined);
      await deps.removeLink(space);
      deps.changed(space, false);
      if (existing) await deps.revoke(cfg.revokeToken(existing)).catch(() => undefined);
    },
  };
}
