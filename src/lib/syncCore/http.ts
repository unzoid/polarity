import type { Clock, Limiter, Priority } from "../net/limiter";
import { isRecord, num, str } from "../parse";

export type Space = string | null;
export type StorageSlice = Pick<Storage, "getItem" | "setItem" | "removeItem">;
export type TokenCaller = { token: string };
export type BaseLink = { token: string; expiresAt: number; refused?: boolean };
export type MediaList = "history" | "watchlist" | "ratings";
export interface BaseCaller { token?: string; clientId?: string; fetch?: typeof fetch; clock?: Clock; priority?: Priority; signal?: AbortSignal; limiter?: Limiter }

export const TOKEN_RE = /^[\x21-\x7e]{1,4096}$/, IMDB_RE = /^tt\d{1,10}$/;
export const isMediaList = (v: unknown): v is MediaList => v === "history" || v === "watchlist" || v === "ratings";
export const spaceKey = (prefix: string) => (space: Space) => `${prefix}.${space ?? "local"}`;
export const bearerHeader = (token?: string): Record<string, string> => (token ? { Authorization: `Bearer ${token}` } : {});
export const envId = (v: unknown) => (typeof v === "string" ? v.trim() : "");
export const readTs = (v: unknown): number => Date.parse(str(v) ?? "");
export const dedupById = <T extends { id: number }>(items: T[]): T[] => [...new Map(items.map((e) => [e.id, e])).values()];
export const isHttpOffline = (e: unknown, Ctor: abstract new (...args: never[]) => ApiError): boolean =>
  e instanceof TypeError || (e instanceof Ctor && (e.status === 429 || e.status >= 500 || e.code?.toUpperCase() === "RATE_LIMIT"));

export class SignedOutError extends Error { constructor(service: string, name: string) { super(`${service} refused the sign-in`); this.name = name; } }
export class ApiError extends Error { constructor(message: string, readonly status: number, name: string, readonly code?: string) { super(message); this.name = name; } }

export const positiveInt = (v: unknown): number | undefined => {
  const n = num(v) ?? (typeof v === "string" && /^\d+$/.test(v) ? Number(v) : undefined);
  return n !== undefined && Number.isInteger(n) && n > 0 ? n : undefined;
};

export function parseJson(text: string): unknown {
  if (!text) return null;
  try { return JSON.parse(text); } catch { return null; }
}

export function apiErrorMessage(body: unknown, fallback: string, ...keys: string[]): string {
  if (isRecord(body)) for (const k of keys) { const s = str(body[k]); if (s) return s; }
  return fallback;
}

export function unwrapApiAnswer<A extends { status: number; body: unknown }>(
  answer: A, signedOut: () => Error, makeError: (message: string, answer: A) => Error,
  service: string, messageKeys = ["error_description", "error", "message"],
): unknown {
  if (answer.status === 401) throw signedOut();
  if (answer.status >= 200 && answer.status < 300) return answer.body;
  throw makeError(apiErrorMessage(answer.body, `${service} answered ${answer.status}`, ...messageKeys), answer);
}

export async function callRelay<T>(fn: () => Promise<T>, service: string, signal?: AbortSignal): Promise<T> {
  let answer: T;
  try { answer = await fn(); } catch { throw new TypeError(`${service} can't be reached`); }
  if (signal?.aborted) throw new DOMException("Aborted", "AbortError");
  return answer;
}

export async function paginate<T>(maxPages: number, fetchPage: (page: number) => Promise<{ items: T[]; more: boolean }>): Promise<T[]> {
  const all: T[] = [];
  for (let page = 1; page <= maxPages; page++) {
    const { items, more } = await fetchPage(page);
    all.push(...items);
    if (!more) break;
  }
  return all;
}
