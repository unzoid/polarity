import { storeLocal } from "../errors";
import { contentType, isRecord, listOf, num, str, storedJson, strings } from "../parse";
import type { Route } from "../router";
import type { ShowMemory } from "./whatsNew";

export interface PlannedMemory { at: number; memory: ShowMemory }
export interface Memory {
  shows: Record<string, ShowMemory>;
  planned: Record<string, PlannedMemory[]>;
  sentAt?: number[];
  lastActiveAt?: number;
}

const key = (profile: string) => `polar.notifications.${profile}`;

function readShow(v: unknown): ShowMemory | undefined {
  if (!isRecord(v)) return undefined;
  const since = num(v.since);
  if (since == null) return undefined;
  const day = str(v.notifiedDay);
  return {
    known: strings(v.known),
    seasons: listOf(v.seasons, (s) => (num(s) != null && Number.isInteger(s) ? (s as number) : undefined)),
    since,
    ...(day ? { notifiedDay: day } : {}),
  };
}

const readPlanned = (v: unknown): PlannedMemory | undefined => {
  if (!isRecord(v)) return undefined;
  const at = num(v.at), memory = readShow(v.memory);
  return at != null && memory ? { at, memory } : undefined;
};

export function readMemory(v: unknown): Memory {
  const out: Memory = { shows: {}, planned: {} };
  if (!isRecord(v)) return out;
  if (isRecord(v.shows)) for (const [id, m] of Object.entries(v.shows)) { const show = readShow(m); if (show) out.shows[id] = show; }
  if (isRecord(v.planned)) for (const [id, list] of Object.entries(v.planned)) { const plans = listOf(list, readPlanned); if (plans.length) out.planned[id] = plans; }
  const sentAt = listOf(v.sentAt, num);
  if (sentAt.length) out.sentAt = sentAt;
  const lastActiveAt = num(v.lastActiveAt);
  if (lastActiveAt != null) out.lastActiveAt = lastActiveAt;
  return out;
}

export const loadMemory = (profile: string, storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): Memory =>
  readMemory(storedJson(storage, key(profile)));

export const saveMemory = (profile: string, memory: Memory, storage?: Pick<Storage, "setItem">) =>
  storeLocal(key(profile), JSON.stringify(memory), storage ?? globalThis.localStorage);

export const routePayload = (route: Route) => JSON.stringify(route);

const ID = /^[\w:.-]{1,80}$/;

export function payloadRoute(payload: string): Route | undefined {
  let v: unknown;
  try { v = JSON.parse(payload); } catch { return undefined; }
  if (!isRecord(v)) return undefined;
  if (v.name === "library") return { name: "library" };
  if (v.name === "library-collection" && v.view === "downloads") return { name: "library-collection", view: "downloads" };
  if (v.name === "detail") {
    const type = contentType(v.type), id = str(v.id);
    if (type && id && ID.test(id)) return { name: "detail", type, id };
  }
  return undefined;
}
