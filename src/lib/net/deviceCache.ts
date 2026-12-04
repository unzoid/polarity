import { isRecord } from "../parse";

const PREFIX = "polar.cache.";
const INDEX = "polar.cache-index";
export const BUDGET = 1_500_000;

type Index = Record<string, { at: number; size: number }>;
const storage = (): Storage | undefined => (typeof localStorage === "undefined" ? undefined : localStorage);

let cachedStorage: Storage | undefined;
let cachedRaw: string | null | undefined;
let cachedIndex: Index = {};
let reconciled = false;

function readIndex(s: Storage): Index {
  const rawStr = s.getItem(INDEX);
  if (rawStr === null) {
    cachedStorage = s; cachedRaw = null; cachedIndex = {}; reconciled = true;
    return {};
  }
  if (s === cachedStorage && rawStr === cachedRaw) return { ...cachedIndex };
  let raw: unknown;
  try { raw = JSON.parse(rawStr); } catch { raw = undefined; }
  const index: Index = {};
  if (isRecord(raw))
    for (const [k, v] of Object.entries(raw))
      if (isRecord(v) && typeof v.at === "number" && typeof v.size === "number") index[k] = { at: v.at, size: v.size };
  cachedStorage = s; cachedRaw = rawStr; cachedIndex = index; reconciled = false;
  return { ...index };
}

export function readCached(key: string, maxAge: number, now = Date.now()): { data: unknown; at: number } | undefined {
  const s = storage();
  if (!s) return undefined;
  try {
    const raw: unknown = JSON.parse(s.getItem(PREFIX + key) ?? "null");
    if (!isRecord(raw) || typeof raw.at !== "number" || !("data" in raw) || now - raw.at > maxAge || raw.at > now) return undefined;
    return { data: raw.data, at: raw.at };
  } catch {
    return undefined;
  }
}

export function writeCached(key: string, data: unknown, now = Date.now()) {
  const s = storage();
  if (!s) return;
  const value = JSON.stringify({ at: now, data });
  if (value.length > BUDGET / 4) return;
  const index = readIndex(s);
  delete index[key];
  if (!reconciled) {
    for (const k of Object.keys(index)) if (s.getItem(PREFIX + k) === null) delete index[k];
    reconciled = true;
  }
  let total = Object.values(index).reduce((n, e) => n + e.size, 0) + value.length;
  const oldest = Object.entries(index).sort((a, b) => a[1].at - b[1].at);
  const drop = () => {
    const [k, e] = oldest.shift()!;
    s.removeItem(PREFIX + k);
    delete index[k];
    total -= e.size;
  };
  while (total > BUDGET && oldest.length) drop();
  for (;;) {
    try {
      s.setItem(PREFIX + key, value);
      index[key] = { at: now, size: value.length };
      break;
    } catch {
      if (!oldest.length) break;
      drop();
    }
  }
  try {
    const serialized = JSON.stringify(index);
    s.setItem(INDEX, serialized);
    cachedStorage = s; cachedRaw = serialized; cachedIndex = { ...index };
  } catch {
    cachedRaw = undefined;
  }
}

export function clearCached() {
  const s = storage();
  if (!s) return;
  for (const k of Object.keys(readIndex(s))) s.removeItem(PREFIX + k);
  s.removeItem(INDEX);
  cachedRaw = null; cachedIndex = {}; reconciled = true;
}

export const cachedBytes = (): number => {
  const s = storage();
  return s ? Object.values(readIndex(s)).reduce((n, e) => n + e.size * 2, 0) : 0;
};
