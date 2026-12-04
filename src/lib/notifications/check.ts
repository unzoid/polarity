import { concurrency } from "../net/limiter";
import type { NativeNote, PlannedNote } from "../platform/notifications";
import type { ContentType, LibraryItem, Meta, Progress } from "../types";
import { newsNotes, type Note } from "./messages";
import { paceNewsNotes, rankNewsByEngagement, type NotifyPacing } from "./pacing";
import { loadMemory, routePayload, saveMemory, type Memory, type PlannedMemory } from "./store";
import { upcoming, whatsNew, type News, type Planned, type Wanted } from "./whatsNew";

export type Scope = "library" | "started";
export interface CheckOptions extends Wanted { scope: Scope; pacing?: NotifyPacing }
export interface CheckDeps {
  library(): Promise<LibraryItem[]>;
  started(): Promise<Progress[]>;
  meta(type: ContentType, id: string): Promise<Meta>;
  show(note: NativeNote): Promise<void>;
  plan: ((notes: PlannedNote[]) => Promise<void>) | null;
}

export const PLAN_DAYS = 14;
export const MAX_SHOWS = 200;
const lookup = concurrency(4);
const DAY = 86_400_000;

export function followed(library: readonly LibraryItem[], started: readonly Progress[], scope: Scope): string[] {
  const out = new Set<string>();
  for (const p of [...started].sort((a, b) => b.updatedAt - a.updatedAt)) if (p.type === "series") out.add(p.metaId);
  if (scope === "library")
    for (const l of [...library].sort((a, b) => (b.updatedAt ?? b.addedAt) - (a.updatedAt ?? a.addedAt))) if (l.type === "series") out.add(l.id);
  return [...out].slice(0, MAX_SHOWS);
}

const toNative = (n: Note): NativeNote => ({ id: n.id, title: n.title, body: n.body, payload: routePayload(n.route) });

function plannedNotes(plans: { id: string; plan: Planned }[]): PlannedNote[] {
  const byAt = new Map<number, News[]>();
  for (const { plan } of plans) byAt.set(plan.at, [...(byAt.get(plan.at) ?? []), plan.news]);
  return [...byAt].flatMap(([at, news]) => newsNotes(news).map((n) => ({ ...toNative(n), id: `${n.id}@${at}`, at })));
}

function caughtUp(memory: Memory, id: string, now: number) {
  const passed = (memory.planned[id] ?? []).filter((p) => p.at <= now);
  return passed.length ? passed[passed.length - 1].memory : memory.shows[id];
}

export async function runCheck(profile: string, options: CheckOptions, deps: CheckDeps, now = Date.now()): Promise<number | undefined> {
  const memory = loadMemory(profile);
  if (!options.episodes && !options.seasons) {
    saveMemory(profile, { shows: {}, planned: {} });
    await deps.plan?.([]);
    return undefined;
  }
  const [library, started] = await Promise.all([deps.library(), deps.started()]);
  const ids = followed(library, started, options.scope);
  const typeOf = (id: string) => (library.find((l) => l.id === id)?.type ?? started.find((p) => p.metaId === id)?.type ?? "series") as ContentType;

  const shows = await Promise.all(ids.map((id) => lookup(() => deps.meta(typeOf(id), id)).catch(() => undefined)));
  const next: Memory = { shows: {}, planned: {} };
  const news: News[] = [];
  const plans: { id: string; plan: Planned }[] = [];

  ids.forEach((id, i) => {
    const meta = shows[i];
    const before = caughtUp(memory, id, now);
    if (!meta || meta.type !== "series" || (before && before.known.length > 0 && meta.videos.length === 0)) {
      if (before) next.shows[id] = before;
      return;
    }
    const show = { id, type: meta.type, name: meta.name, videos: meta.videos };
    if (before && before.known.length >= 4) {
      const currentIds = new Set(meta.videos.map((v) => v.id));
      if (before.known.filter((k) => !currentIds.has(k)).length * 2 > before.known.length) {
        next.shows[id] = whatsNew(show, before, now, { episodes: false, seasons: false }).memory;
        return;
      }
    }
    const r = whatsNew(show, before, now, options);
    if (r.news) news.push(r.news);
    next.shows[id] = r.memory;
    const ahead = upcoming(show, r.memory, now, now + PLAN_DAYS * DAY, options);
    plans.push(...ahead.map((plan) => ({ id, plan })));
    if (deps.plan && ahead.length) next.planned[id] = ahead.map((p): PlannedMemory => ({ at: p.at, memory: p.memory }));
  });

  const { notes, nextSentAt } = paceNewsNotes(rankNewsByEngagement(news, started, library, now), options.pacing ?? "all", memory.sentAt ?? [], now, memory.lastActiveAt);
  if (nextSentAt.length) next.sentAt = nextSentAt;
  next.lastActiveAt = now;

  saveMemory(profile, next);
  for (const note of notes) await deps.show(toNative(note)).catch(() => undefined);
  await deps.plan?.(plannedNotes(plans)).catch(() => undefined);
  return plans.reduce<number | undefined>((t, p) => (t == null || p.plan.at < t ? p.plan.at : t), undefined);
}
