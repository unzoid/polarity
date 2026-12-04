import { call, inShell } from "./bridge";
import { errorCode, errorMessage } from "../errors";

export interface KeyStorage {
  getItem(key: string): Promise<string | null>;
  setItem(key: string, value: string): Promise<void>;
  removeItem(key: string): Promise<void>;
  peek(key: string): string | null | undefined;
}

export interface KeychainDeps {
  call: <T>(command: string, args: Record<string, unknown>) => Promise<T>;
  local: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  shell: boolean;
}

export function createKeychainStorage({ call, local, shell }: KeychainDeps): KeyStorage {
  const known = new Map<string, string | null>();
  const inflight = new Map<string, Promise<string | null>>();
  const queued = new Map<string, Promise<void>>();
  const inTurn = (key: string, write: () => Promise<void>) => {
    const next = (queued.get(key) ?? Promise.resolve()).then(write, write);
    queued.set(key, next);
    return next;
  };
  let usable = shell;

  const native = async <T>(command: string, args: Record<string, unknown>): Promise<T> => {
    try { return await call<T>(command, args); } catch (e) {
      if (errorCode(e) === "unsupported") usable = false;
      console.warn(`keychain: ${errorMessage(e)}`);
      throw e;
    }
  };

  const keep = async (key: string, value: string) => {
    if (usable) {
      try { await native("keychain_set", { name: key, value }); local.removeItem(key); return; } catch {}
    }
    local.setItem(key, value);
  };

  return {
    async getItem(key) {
      if (known.has(key)) return known.get(key) ?? null;
      const pending = inflight.get(key);
      if (pending) return pending;
      const run = (async (): Promise<string | null> => {
        const here = local.getItem(key);
        let value = here;
        if (here !== null) {
          known.set(key, here);
          if (usable) await inTurn(key, () => keep(key, here));
        } else if (usable) {
          value = await native<string | null>("keychain_get", { name: key }).catch(() => null);
        }
        if (!known.has(key)) known.set(key, value);
        return known.get(key) ?? null;
      })();
      inflight.set(key, run);
      try { return await run; } finally { if (inflight.get(key) === run) inflight.delete(key); }
    },
    setItem: (key, value) => (known.set(key, value), inTurn(key, () => keep(key, value))),
    removeItem(key) {
      const wasAbsent = known.has(key) && known.get(key) === null && local.getItem(key) === null;
      known.set(key, null);
      return inTurn(key, async () => {
        local.removeItem(key);
        if (usable && !wasAbsent) await native("keychain_delete", { name: key }).catch(() => undefined);
      });
    },
    peek: (key) => known.get(key),
  };
}

let shared: KeyStorage | undefined;
export const keychainStorage = (): KeyStorage => (shared ??= createKeychainStorage({ call, local: localStorage, shell: inShell }));
