/**
 * Small checks for data this app didn't just make: what localStorage kept from an older version,
 * rows pulled from the account, documents another device wrote (critique M9). Each reader keeps
 * what fits and drops the rest, so one bad field never takes the whole thing down with it.
 */
import type { ContentType } from "./types";

export const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

export const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);

/** A finite number. */
export const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);

/** A whole number ≥ 0 (what Rust reads as u32/u64). Numeric strings count: Postgres `bigint` arrives as one. */
export function count(v: unknown): number | undefined {
  if (typeof v === "number") return Number.isSafeInteger(v) && v >= 0 ? v : undefined;
  if (typeof v !== "string" || v.length === 0) return undefined;
  const first = v.charCodeAt(0);
  const last = v.charCodeAt(v.length - 1);
  const n = first >= 48 && first <= 57 && last >= 48 && last <= 57 ? Number(v) : v.trim() !== "" ? Number(v) : NaN;
  return Number.isSafeInteger(n) && n >= 0 ? n : undefined;
}

export const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === "string") : []);

export const contentType = (v: unknown): ContentType | undefined => (v === "movie" || v === "series" ? v : undefined);

/** Each element through `read`; the ones it returns `undefined` for are left out. */
export function listOf<T>(v: unknown, read: (item: unknown) => T | undefined): T[] {
  if (!Array.isArray(v)) return [];
  const out: T[] = [];
  for (let i = 0; i < v.length; i++) {
    const r = read(v[i]);
    if (r !== undefined) out.push(r);
  }
  return out;
}

/** JSON stored under `key`, or `undefined` when there is none or it doesn't parse. */
export function storedJson(storage: Pick<Storage, "getItem"> | undefined, key: string): unknown {
  try {
    const raw = storage?.getItem(key);
    return raw == null ? undefined : JSON.parse(raw);
  } catch {
    return undefined;
  }
}

const hasOwn = Object.prototype.hasOwnProperty;

/**
 * The fields of `v` that have the same kind as `template`'s. Keys `template` doesn't have are
 * dropped; where its value is `null` or missing (an optional setting), any string, number,
 * boolean or `null` is kept.
 */
export function likeTemplate<T extends object>(template: T, v: unknown): Partial<T> {
  if (!isRecord(v)) return {};
  const out: Record<string, unknown> = {};
  const t = template as Record<string, unknown>;
  for (const k in v) {
    if (!hasOwn.call(v, k)) continue;
    const val = v[k];
    if (val === undefined || !(k in t)) continue;
    const tk = t[k];
    if (tk === null || tk === undefined) {
      if (val === null || typeof val === "string" || typeof val === "number" || typeof val === "boolean") out[k] = val;
    } else if (Array.isArray(tk)) {
      if (Array.isArray(val)) out[k] = val;
    } else if (val !== null && !Array.isArray(val) && typeof val === typeof tk) {
      out[k] = val;
    }
  }
  return out as Partial<T>;
}
