import type { AnimeCard } from "./anilist";
import { norm } from "./merge";

const FRANCHISE_SPLIT_RE = /:\s|\s[-–—~]\s?|\s(?:season|part|cour|the movie|movie|film|\d+(?:st|nd|rd|th) season)\b/i;

export function franchiseName(title: string | null | undefined): string {
  if (!title) return "";
  const idx = title.search(FRANCHISE_SPLIT_RE);
  return norm(idx >= 0 ? title.slice(0, idx) : title);
}

export function nameKeys(a: Pick<AnimeCard, "title">): string[] {
  const out: string[] = [];
  const en = franchiseName(a.title.english);
  if (en.length >= 3) out.push(`en:${en}`);
  const ro = franchiseName(a.title.romaji);
  if (ro.length >= 3) out.push(`ro:${ro}`);
  return out;
}

export function franchiseGroups<T extends AnimeCard>(items: T[]): T[][] {
  const root = new Map<number, number>(items.map((a) => [a.id, a.id]));
  const find = (id: number): number => {
    const up = root.get(id)!;
    if (up === id) return id;
    const top = find(up);
    root.set(id, top);
    return top;
  };
  const join = (a: number, b: number) => {
    const [ra, rb] = [find(a), find(b)];
    if (ra !== rb) root.set(rb, ra);
  };
  const byName = new Map<string, number>();
  for (const a of items) {
    for (const b of a.chain ?? []) if (root.has(b)) join(b, a.id);
    for (const key of nameKeys(a)) {
      const other = byName.get(key);
      other === undefined ? byName.set(key, a.id) : join(other, a.id);
    }
  }
  const groups = new Map<number, T[]>();
  for (const a of items) {
    const r = find(a.id);
    const group = groups.get(r);
    group ? group.push(a) : groups.set(r, [a]);
  }
  return [...groups.values()];
}

export const oneFranchiseEach = <T extends AnimeCard>(items: T[]): T[] => franchiseGroups(items).map((g) => g[0]);
export const cardsShown = <T extends AnimeCard>(items: T[], separate: boolean): T[] => (separate ? items : oneFranchiseEach(items));
