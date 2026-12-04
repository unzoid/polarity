import { Limiter, type Clock } from "../../src/lib/net/limiter";
import type { KeyStorage } from "../../src/lib/platform/keychain";

export interface MemoryStorage {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
  removeItem(k: string): void;
  clear(): void;
  m: Map<string, string>;
}

export function memoryStorage(init?: Iterable<[string, string]>): MemoryStorage {
  const m = new Map<string, string>(init);
  return {
    getItem: (k) => m.get(k) ?? null,
    setItem: (k, v) => void m.set(k, v),
    removeItem: (k) => void m.delete(k),
    clear: () => m.clear(),
    m,
  };
}

export function memoryKeychain(init?: Iterable<[string, string]>): KeyStorage & { m: Map<string, string> } {
  const m = new Map<string, string>(init);
  return {
    getItem: async (k) => m.get(k) ?? null,
    setItem: async (k, v) => void m.set(k, v),
    removeItem: async (k) => void m.delete(k),
    peek: (k) => m.get(k),
    m,
  };
}

export const freeLimiter = () => new Limiter({ burst: 1000, perMinute: 60_000, retries: 0, defaultWait: 0, maxWait: 0 });

export interface AskedReq {
  method: string;
  url: string;
  parsed: URL;
  headers: Record<string, string>;
  body: unknown;
}

export type MockAnswer = { status: number; body?: unknown; headers?: Record<string, string> };

export function mockServer(answer: (req: AskedReq) => MockAnswer, startNow = 1_800_000_000_000) {
  const asked: AskedReq[] = [];
  const slept: number[] = [];
  const fetch = (async (url: string, init: RequestInit = {}) => {
    const headers = (init.headers ?? {}) as Record<string, string>;
    const raw = init.body ? String(init.body) : undefined;
    const body =
      raw === undefined
        ? undefined
        : headers["Content-Type"]?.includes("x-www-form-urlencoded")
          ? Object.fromEntries(new URLSearchParams(raw))
          : (() => {
              try { return JSON.parse(raw); } catch { return raw; }
            })();
    const req: AskedReq = { method: init.method ?? "GET", url, parsed: new URL(url), headers, body };
    asked.push(req);
    const a = answer(req);
    return new Response(a.body === undefined ? null : JSON.stringify(a.body), { status: a.status, headers: a.headers });
  }) as unknown as typeof globalThis.fetch;
  let now = startNow;
  const clock: Clock = { now: () => now, sleep: async (ms) => void (slept.push(ms), (now += ms)) };
  return { asked, slept, fetch, clock, advance: (ms: number) => (now += ms) };
}

export const jsonRes = (body: unknown, status = 200, headers?: Record<string, string>) =>
  new Response(body === undefined ? null : JSON.stringify(body), { status, headers });

export const settle = () => new Promise<void>((r) => setTimeout(r, 0));
