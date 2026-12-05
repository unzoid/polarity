import { storeLocal } from "../errors";
import { isRecord, num, storedJson } from "../parse";
import type { SourceRecord } from "./bestMatch";

/** Per-addon/group EWMA reliability history & measured throughput on this device (#230). */
const KEY = "polar.sourceHistory";
const MAX = 200;
const SPEED_WEIGHT = 0.3;
export const HISTORY_HALF_LIFE_MS = 7 * 86_400_000;
export const FAST_OUTAGE_WINDOW_MS = 30 * 60_000;
const DECAY_MIN_GAP_MS = 60_000;
const DECAY_FIELDS = ["tries", "starts", "fails", "through", "startMs"] as const;

interface StoredRecord extends SourceRecord { used: number; failStreak?: number }
interface Stored { records: Record<string, StoredRecord>; connectionMbps: number | null }

export interface SourceKind { addon?: string; group?: string | null }
export interface FailOptions { offline?: boolean; kind?: "health" | "content" }

function read(storage: Pick<Storage, "getItem"> | undefined): Stored {
  const v = storedJson(storage, KEY);
  const out: Stored = { records: {}, connectionMbps: null };
  if (!isRecord(v)) return out;
  out.connectionMbps = num(v.connectionMbps) ?? null;
  if (isRecord(v.records)) {
    const n = (x: unknown) => Math.max(0, num(x) ?? 0);
    for (const [k, r] of Object.entries(v.records)) {
      if (!isRecord(r)) continue;
      const streak = num(r.failStreak);
      const used = num(r.used);
      out.records[k] = {
        tries: n(r.tries), starts: n(r.starts), fails: n(r.fails), through: n(r.through),
        startMs: n(r.startMs), lastFail: num(r.lastFail), used: used != null ? Math.max(0, used) : -1,
        ...(streak != null && streak > 0 ? { failStreak: streak } : {}),
      };
    }
  }
  return out;
}

let state: Stored = read(globalThis.localStorage);
const keyOf = (kind: "addon" | "group", name: string) => `${kind}:${name.trim().toLowerCase()}`;

function save() {
  const entries = Object.entries(state.records);
  if (entries.length > MAX) state.records = Object.fromEntries(entries.sort((a, b) => b[1].used - a[1].used).slice(0, MAX));
  storeLocal(KEY, JSON.stringify(state));
}

function decayRecord(r: StoredRecord, now: number) {
  if (r.used < 0 || now - r.used < DECAY_MIN_GAP_MS) return;
  const factor = Math.pow(0.5, (now - r.used) / HISTORY_HALF_LIFE_MS);
  for (const field of DECAY_FIELDS) r[field] = Math.round(r[field] * factor * 1000) / 1000;
}

function update(kind: SourceKind, now: number, change: (r: StoredRecord) => void) {
  const keys = [kind.addon && keyOf("addon", kind.addon), kind.group && keyOf("group", kind.group)].filter((k): k is string => !!k);
  if (!keys.length) return;
  for (const k of keys) {
    const r: StoredRecord = state.records[k] ?? { tries: 0, starts: 0, fails: 0, through: 0, startMs: 0, used: -1 };
    decayRecord(r, now);
    change(r);
    r.used = now;
    state.records[k] = r;
  }
  save();
}

export const recordTry = (kind: SourceKind, now = Date.now()) => update(kind, now, (r) => r.tries++);

export const recordStart = (kind: SourceKind, ms: number, now = Date.now()) =>
  update(kind, now, (r) => {
    r.starts++;
    r.startMs += Math.max(0, Math.min(ms, 120_000));
    delete r.failStreak;
  });

export function recordFail(kind: SourceKind, now = Date.now(), opts?: FailOptions) {
  const offline = opts?.offline ?? (typeof navigator !== "undefined" && navigator.onLine === false);
  if (offline || opts?.kind === "content") return;
  update(kind, now, (r) => {
    r.fails++;
    const withinWindow = r.lastFail != null && now >= r.lastFail && now - r.lastFail <= FAST_OUTAGE_WINDOW_MS;
    r.failStreak = withinWindow ? (r.failStreak ?? 1) + 1 : 1;
    r.lastFail = now;
  });
}

export const recordPlayedThrough = (kind: SourceKind, now = Date.now()) => update(kind, now, (r) => r.through++);

export function sourceRecord(kind: "addon" | "group", name: string, now = Date.now()): SourceRecord | undefined {
  const r = state.records[keyOf(kind, name)];
  if (!r) return undefined;
  const copy: StoredRecord = { ...r };
  decayRecord(copy, now);
  const { used: _, failStreak, ...rec } = copy;
  if (failStreak != null && failStreak >= 2) rec.recentFails = failStreak;
  return rec;
}

export function recordThroughput(mbps: number) {
  if (!Number.isFinite(mbps) || mbps <= 0) return;
  const was = state.connectionMbps;
  state.connectionMbps = was == null ? mbps : was + (mbps - was) * SPEED_WEIGHT;
  save();
}

export const connectionMbps = () => state.connectionMbps;
export const resetSourceHistory = (storage: Pick<Storage, "getItem"> | undefined = undefined) => { state = read(storage); };
