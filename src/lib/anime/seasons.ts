import type { AnimeCard, ChainLink, MediaFormat } from "./anilist";
import { sameSplitEntry } from "./splitParts";

export interface AnimeSeason { card: AnimeCard; label: string }
export interface SeasonWalk { seasons: AnimeSeason[]; order: AnimeCard[]; complete: boolean }

const SEASON_FORMATS = new Set<MediaFormat>(["TV", "TV_SHORT", "ONA", "MOVIE"]);
const MAX_HOPS = 20;

export const isSeason = (card: Pick<AnimeCard, "format" | "episodes">): boolean =>
  !!card.format && SEASON_FORMATS.has(card.format) && (card.format !== "ONA" && card.format !== "TV_SHORT" || card.episodes == null || card.episodes > 3);

export const noSeasonBefore = (anime: Pick<ChainLink, "relations">): boolean =>
  !anime.relations.edges.some((e) => e.relationType === "PREQUEL" && e.node.type !== "MANGA" && isSeason(e.node));

export const nothingKnownYet = (card: Pick<AnimeCard, "status" | "startDate" | "nextAiringEpisode" | "description">): boolean =>
  card.status === "NOT_YET_RELEASED" && !card.startDate?.year && !card.nextAiringEpisode && card.description !== undefined && !card.description?.trim();

const nextPartName = (name: string) => name.replace(/\b(part|cour)\s+(\d+)$/i, (_, word: string, n: string) => `${word} ${Number(n) + 1}`);

export async function walkSeasons(root: ChainLink, link: (id: number) => Promise<ChainLink>): Promise<SeasonWalk> {
  const known = new Map([[root.id, root]]);
  let complete = true;
  const walk = async (from: ChainLink, way: "PREQUEL" | "SEQUEL", hops: number) => {
    const [seen, out] = [new Set([from.id]), [] as ChainLink[]];
    for (let at = from, hop = 0; hop < hops; hop++) {
      const next = at.relations.edges
        .filter((e) => e.relationType === way && e.node.type !== "MANGA" && !seen.has(e.node.id))
        .sort((a, b) => Number(!SEASON_FORMATS.has(a.node.format!)) - Number(!SEASON_FORMATS.has(b.node.format!)))[0];
      if (!next) break;
      seen.add(next.node.id);
      try { at = known.get(next.node.id) ?? next.node.full ?? (await link(next.node.id)); } catch { complete = false; break; }
      known.set(at.id, at);
      out.push(at);
    }
    return out;
  };
  const [before, after] = await Promise.all([walk(root, "PREQUEL", MAX_HOPS), walk(root, "SEQUEL", MAX_HOPS)]);
  const first = before.at(-1) ?? root;
  const forward = [first, ...(await walk(first, "SEQUEL", 2 * MAX_HOPS))];
  const through = forward.some((n) => n.id === root.id) ? forward : [...before.reverse(), root, ...after];
  const all: ChainLink[] = [];
  for (const n of through.filter((x) => !nothingKnownYet(x))) {
    const prev = all.at(-1);
    const english = !n.title.english && prev?.title.english && sameSplitEntry(n, prev) ? nextPartName(prev.title.english) : undefined;
    all.push(english && english !== prev?.title.english ? { ...n, title: { ...n.title, english } } : n);
  }
  const part = (n: ChainLink, i: number) => [all[i - 1], all[i + 1]].some((m) => !!m && m.format !== "MOVIE" && isSeason(m) && sameSplitEntry(n, m));
  const chain = all.filter((n, i) => (n.format == null || SEASON_FORMATS.has(n.format)) && (isSeason(n) || part(n, i)));
  let season = 0;
  return { seasons: chain.map((card) => ({ card, label: card.format === "MOVIE" ? "Movie" : `Season ${++season}` })), order: all, complete };
}
