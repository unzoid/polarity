/**
 * One card per franchise in every anime list (test report 1, item 11): search, shelves, genres,
 * browse and TV rails; or, with Settings → Anime → Seasons as separate shows (#22), every entry
 * as it came. Pure; type-only imports.
 */
import type { AnimeCard } from "./anilist";

const NORM_RE = /[^\p{L}\p{N}]+/gu;
const ASCII_NORM_RE = /[^a-z0-9]+/g;
const FRANCHISE_SPLIT_RE = /:\s|\s[-–—~]\s?|\s(?:season|part|cour|the movie|movie|film|\d+(?:st|nd|rd|th) season)\b/i;

const norm = (s: string) => {
  let ascii = true;
  for (let i = 0; i < s.length; i++) {
    if (s.charCodeAt(i) > 127) {
      ascii = false;
      break;
    }
  }
  const low = s.toLowerCase();
  return ascii ? low.replace(ASCII_NORM_RE, "") : low.replace(NORM_RE, "");
};

/**
 * The franchise a title names: what comes before its subtitle or season ("Ginbou: THE LAST CURTAIN",
 * "Ginbou Season 3" and "Ginbou°" are all "ginbou"; "Re:START -Another Morning-"
 * is "restart"). Empty when nothing's left.
 */
export function franchiseName(title: string | null | undefined): string {
  if (!title) return "";
  const idx = title.search(FRANCHISE_SPLIT_RE);
  const head = idx >= 0 ? title.slice(0, idx) : title;
  return norm(head);
}

/**
 * Lists answer with several entries of one franchise (Paleblade, then each part of Thousand-Year Blood
 * War; Ginbou twice in Highest Rated): keep the first of each, in the order given. Its page has the
 * rest as season tabs. Entries count as one franchise when one is the other's prequel or sequel,
 * directly or through the others, or when their titles name the same franchise in the same language.
 */
export function oneFranchiseEach<T extends AnimeCard>(items: T[]): T[] {
  return franchiseGroups(items).map((g) => g[0]);
}

/** A list's entries by franchise, as {@link oneFranchiseEach} tells them apart: each group in the order given, groups by their first entry. */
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
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) root.set(rb, ra);
  };
  const byName = new Map<string, number>();
  for (const a of items) {
    for (const b of a.chain ?? []) if (root.has(b)) join(b, a.id);
    for (const key of nameKeys(a)) {
      const other = byName.get(key);
      if (other === undefined) byName.set(key, a.id);
      else join(other, a.id);
    }
  }
  const groups = new Map<number, T[]>();
  for (const a of items) {
    const r = find(a.id);
    const group = groups.get(r);
    if (group) group.push(a);
    else groups.set(r, [a]);
  }
  return [...groups.values()];
}

/** The franchise an entry's English and romaji titles name, per language; none for names under 3 characters. */
export function nameKeys(a: Pick<AnimeCard, "title">): string[] {
  const out: string[] = [];
  const en = franchiseName(a.title.english);
  if (en.length >= 3) out.push(`en:${en}`);
  const ro = franchiseName(a.title.romaji);
  if (ro.length >= 3) out.push(`ro:${ro}`);
  return out;
}

/** A list as the cards to show: every entry with seasons as separate shows (#22), else one per franchise. */
export function cardsShown<T extends AnimeCard>(items: T[], separate: boolean): T[] {
  return separate ? items : oneFranchiseEach(items);
}
