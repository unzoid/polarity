import type { LibraryItem, Progress } from "../types";
import { newsBody, newsNotes, type Note } from "./messages";
import type { News } from "./whatsNew";

export type NotifyPacing = "quiet" | "balanced" | "all";
export interface PacingBudget { perDay: number; perWeek: number }
export interface RankedNews { news: News; tier: 1 | 2 | 3; score: number }

const DAY_MS = 86_400_000;
const WEEK_MS = 7 * DAY_MS;

export function budgetFor(pacing: NotifyPacing, now: number, lastActiveAt?: number): PacingBudget {
  if (pacing === "all") return { perDay: Infinity, perWeek: Infinity };
  if (lastActiveAt != null && now - lastActiveAt > WEEK_MS) return { perDay: 1, perWeek: 1 };
  return pacing === "quiet" ? { perDay: 1, perWeek: 3 } : { perDay: 1, perWeek: 5 };
}

export function rankNewsByEngagement(all: readonly News[], started: readonly Progress[], library: readonly LibraryItem[], now = Date.now()): RankedNews[] {
  const latestProgress = new Map<string, number>();
  for (const p of started) if (p.updatedAt > (latestProgress.get(p.metaId) ?? 0)) latestProgress.set(p.metaId, p.updatedAt);
  const libraryAdded = new Map(library.map((l) => [l.id, l.updatedAt ?? l.addedAt]));

  return all
    .map((news): RankedNews => {
      const lastWatch = latestProgress.get(news.show.id);
      if (lastWatch != null) {
        const ageDays = Math.max(0, (now - lastWatch) / DAY_MS);
        if (ageDays <= 30 || news.kind === "season") return { news, tier: 1, score: 100 + Math.max(0, 30 - ageDays) + (news.kind === "season" ? 20 : 0) };
        return { news, tier: 2, score: 70 + Math.max(0, 90 - ageDays) * 0.2 };
      }
      const added = libraryAdded.get(news.show.id);
      if (added != null) {
        const ageDays = Math.max(0, (now - added) / DAY_MS);
        if (ageDays <= 60) return { news, tier: 2, score: 50 + Math.max(0, 60 - ageDays) * 0.3 };
      }
      return { news, tier: 3, score: 10 };
    })
    .sort((a, b) => b.score - a.score);
}

const toShowNote = ({ news }: RankedNews): Note => ({
  id: `news:${news.show.id}`, title: news.show.name, body: newsBody(news),
  route: { name: "detail", type: news.show.type, id: news.show.id },
});

export function paceNewsNotes(
  ranked: readonly RankedNews[],
  pacing: NotifyPacing,
  sentAt: readonly number[],
  now = Date.now(),
  lastActiveAt?: number,
): { notes: Note[]; nextSentAt: number[] } {
  const recent = sentAt.filter((t) => now - t < WEEK_MS);
  if (!ranked.length) return { notes: [], nextSentAt: recent };
  const stamp = (notes: Note[]) => ({ notes, nextSentAt: [...recent, ...notes.map(() => now)] });
  if (pacing === "all") return stamp(newsNotes(ranked.map((r) => r.news)));

  const budget = budgetFor(pacing, now, lastActiveAt);
  const remaining = Math.max(0, Math.min(budget.perDay - recent.filter((t) => now - t < DAY_MS).length, budget.perWeek - recent.length));
  if (remaining === 0) return { notes: [], nextSentAt: recent };
  if (ranked.length <= remaining) return stamp(ranked.map(toShowNote));

  const individualCount = Math.max(0, remaining - 1);
  const overflow = ranked.slice(individualCount).map((r) => r.news);
  const names = overflow.map((n) => n.show.name);
  const digest: Note = {
    id: "news:digest", title: `New episodes of ${overflow.length} shows`,
    body: overflow.length <= 2 ? names.join(" and ") : `${names.slice(0, 2).join(", ")} and ${overflow.length - 2} more`,
    route: { name: "library" },
  };
  return stamp([...ranked.slice(0, individualCount).map(toShowNote), digest]);
}
