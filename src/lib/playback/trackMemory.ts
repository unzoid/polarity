import { storeLocal } from "../errors";
import { isRecord, num, str, storedJson } from "../parse";
import type { Stream } from "../types";
import { ISO3, langMatches } from "./languages";
import { sourceKey } from "./savedSource";

/** Per-source remembered audio/subtitle tracks and delays (#418), stored hashed on-device only. */
const KEY = "polar.sourceTracks";
export const MAX = 500;

export interface TrackTraits { id?: string; lang?: string; title?: string; codec?: string; channels?: number }
export type RememberedSubtitle = { off: true } | { embedded: TrackTraits } | { addon: { lang: string; id: string } };
export interface RememberedTracks { audio?: TrackTraits; subtitle?: RememberedSubtitle; delay?: number; audioDelay?: number }
interface Entry extends RememberedTracks { video: string; used: number }

type TrackStorage = Pick<Storage, "getItem" | "setItem">;

export function hashed(text: string): string {
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 2654435761);
    h2 = Math.imul(h2 ^ c, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return (4294967296 * (2097151 & h2) + (h1 >>> 0)).toString(36);
}

export function trackMemoryKey(videoId: string, stream: Stream | undefined): string | undefined {
  const source = stream && sourceKey(stream);
  return videoId && source ? hashed(`${videoId}\n${source}`) : undefined;
}

function traits(v: unknown): TrackTraits | undefined {
  if (!isRecord(v)) return undefined;
  const t: TrackTraits = { id: str(v.id), lang: str(v.lang), title: str(v.title), codec: str(v.codec), channels: num(v.channels) };
  return Object.values(t).some((x) => x !== undefined) ? t : undefined;
}

function subtitle(v: unknown): RememberedSubtitle | undefined {
  if (!isRecord(v)) return undefined;
  if (v.off === true) return { off: true };
  const embedded = traits(v.embedded);
  if (embedded) return { embedded };
  if (isRecord(v.addon)) {
    const lang = str(v.addon.lang);
    const id = str(v.addon.id);
    if (lang !== undefined && id) return { addon: { lang, id } };
  }
  return undefined;
}

function read(s: Pick<Storage, "getItem"> | undefined): Record<string, Entry> {
  const v = storedJson(s, KEY);
  const out: Record<string, Entry> = {};
  if (!isRecord(v)) return out;
  for (const [k, e] of Object.entries(v)) {
    const video = isRecord(e) ? str(e.video) : undefined;
    if (!video || !isRecord(e)) continue;
    out[k] = { video, used: num(e.used) ?? 0, audio: traits(e.audio), subtitle: subtitle(e.subtitle), delay: num(e.delay), audioDelay: num(e.audioDelay) };
  }
  return out;
}

let storage: TrackStorage | undefined = globalThis.localStorage;
let entries = read(storage);

function save() {
  const list = Object.entries(entries);
  if (list.length > MAX) entries = Object.fromEntries(list.sort((a, b) => b[1].used - a[1].used).slice(0, MAX));
  storeLocal(KEY, JSON.stringify(entries), storage);
}

export function recallTracks(key: string | undefined): RememberedTracks | undefined {
  const e = key ? entries[key] : undefined;
  if (!e) return undefined;
  const { video: _, used: __, ...tracks } = e;
  return tracks;
}

export function rememberTracks(key: string | undefined, videoId: string, patch: RememberedTracks, now = Date.now()) {
  if (!key) return;
  entries[key] = { ...entries[key], ...patch, video: hashed(videoId), used: now };
  save();
}

export const rememberedSources = () => Object.keys(entries).length;

export function forgetTracks(videoIds?: readonly string[]) {
  const gone = videoIds && new Set(videoIds.map(hashed));
  entries = gone ? Object.fromEntries(Object.entries(entries).filter(([, e]) => !gone.has(e.video))) : {};
  save();
}

export function resetTrackMemory(from: TrackStorage | undefined = undefined) {
  storage = from;
  entries = read(from);
}

export function matchTrack<T extends TrackTraits>(want: TrackTraits, tracks: readonly T[]): T | undefined {
  const differs = (a?: string | number, b?: string | number) => a !== undefined && b !== undefined && a !== b;
  const wantLang = want.lang && (ISO3[want.lang.toLowerCase()] ?? want.lang);
  const sameLang = (t: TrackTraits) => !wantLang || !t.lang || langMatches(t.lang, wantLang);
  const byId = want.id !== undefined ? tracks.find((t) => t.id === want.id) : undefined;
  if (byId && sameLang(byId) && !differs(byId.codec, want.codec) && !differs(byId.title, want.title)) return byId;
  let best: T | undefined;
  let bestScore = 0;
  for (const t of tracks) {
    if (!sameLang(t)) continue;
    const score =
      (want.lang && t.lang ? 8 : 0) + (want.title !== undefined && t.title === want.title ? 4 : 0) +
      (want.codec !== undefined && t.codec === want.codec ? 2 : 0) + (want.channels !== undefined && t.channels === want.channels ? 1 : 0);
    if (score > bestScore) { best = t; bestScore = score; }
  }
  return best;
}
