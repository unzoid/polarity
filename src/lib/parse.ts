import type { ContentType } from "./types";

export const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
export const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
export const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);

export function count(v: unknown): number | undefined {
  const n = typeof v === "string" && v.trim() !== "" ? Number(v) : v;
  return typeof n === "number" && Number.isSafeInteger(n) && n >= 0 ? n : undefined;
}

export const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((s): s is string => typeof s === "string") : []);
export const contentType = (v: unknown): ContentType | undefined => (v === "movie" || v === "series" ? v : undefined);

export function listOf<T>(v: unknown, read: (item: unknown) => T | undefined): T[] {
  if (!Array.isArray(v)) return [];
  const out: T[] = [];
  for (const item of v) {
    const r = read(item);
    if (r !== undefined) out.push(r);
  }
  return out;
}

export function storedJson(storage: Pick<Storage, "getItem"> | undefined, key: string): unknown {
  try {
    const raw = storage?.getItem(key);
    return raw == null ? undefined : JSON.parse(raw);
  } catch { return undefined; }
}

const kind = (v: unknown) => (v === null ? "null" : Array.isArray(v) ? "array" : typeof v);

export function likeTemplate<T extends object>(template: T, v: unknown): Partial<T> {
  if (!isRecord(v)) return {};
  const out: Record<string, unknown> = {};
  const t = template as Record<string, unknown>;
  for (const [k, val] of Object.entries(v)) {
    if (!(k in t) || val === undefined) continue;
    const want = kind(t[k]);
    const loose = want === "null" || want === "undefined";
    if (loose ? ["null", "string", "number", "boolean"].includes(kind(val)) : kind(val) === want) out[k] = val;
  }
  return out as Partial<T>;
}
