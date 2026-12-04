import { canonicalId, dedupeByTitle } from "../library/identity";
import type { MetaPreview } from "../types";
import type { AnimeCard } from "./anilist";

const NORM_RE = /[^\p{L}\p{N}]+/gu;
const ASCII_NORM_RE = /[^a-z0-9]+/g;
const YEAR_4_RE = /\d{4}/;

export const norm = (s?: string | null) => {
  if (!s) return "";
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

export function withoutAnime(items: MetaPreview[] | undefined, anime: AnimeCard[] | undefined, aliases: ReadonlyMap<string, string> = new Map()) {
  if (!items) return items;
  const claimed = new Set<string>();
  const byTitle = new Map<string, (number | undefined)[]>();
  for (const a of anime ?? []) {
    const own = `anilist:${a.id}`;
    const canonical = canonicalId(own, aliases);
    if (canonical !== own) { claimed.add(canonical); continue; }
    const year = a.seasonYear ?? a.startDate?.year ?? undefined;
    const titles = [a.title.english, a.title.romaji, a.title.native];
    for (let i = 0; i < titles.length; i++) {
      const k = norm(titles[i]);
      if (!k) continue;
      let arr = byTitle.get(k);
      if (!arr) {
        arr = [];
        byTitle.set(k, arr);
      }
      arr.push(year);
    }
  }
  const kept = items.filter((m) => {
    if (claimed.has(canonicalId(m.id, aliases))) return false;
    const years = byTitle.get(norm(m.name));
    if (!years) return true;
    const year = Number(m.releaseInfo?.match(YEAR_4_RE)?.[0]);
    return !years.some((y) => !y || !year || Math.abs(y - year) <= 1);
  });
  return dedupeByTitle(kept, (m) => m.id, aliases);
}
