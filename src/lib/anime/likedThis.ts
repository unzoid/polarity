import type { Anime, AnimeCard } from "./anilist";
import { franchiseGroups, nameKeys } from "./franchise";

export const LIKED_THIS_FILL = 12;
type Recommendation = Anime["recommendations"]["nodes"][number];

export function likedThis(anime: Anime, recs: Recommendation[], own: AnimeCard[], separate: boolean): AnimeCard[] {
  const ownCards = [anime, ...own];
  const ownIds = new Set([...ownCards.map((c) => c.id), ...anime.relations.edges.map((e) => e.node.id)]);
  const ownNames = new Set(ownCards.flatMap(nameKeys));
  const rating = new Map<number, number>();
  const cards: AnimeCard[] = [];
  for (const r of recs) {
    const card = r.mediaRecommendation;
    if (!card || rating.has(card.id)) continue;
    rating.set(card.id, r.rating);
    cards.push(card);
  }
  const ownFranchise = (g: AnimeCard[]) => g.some((c) => ownIds.has(c.id) || (c.chain ?? []).some((id) => ownIds.has(id)) || nameKeys(c).some((k) => ownNames.has(k)));
  const groups = franchiseGroups(cards).filter((g) => !ownFranchise(g));
  if (separate) return cards.filter((c) => groups.some((g) => g.includes(c)));
  const score = (g: AnimeCard[]) => g.reduce((sum, c) => sum + Math.max(0, rating.get(c.id) ?? 0), 0);
  return groups
    .map((g) => ({ card: g.reduce((best, c) => ((rating.get(c.id) ?? 0) > (rating.get(best.id) ?? 0) ? c : best)), score: score(g) }))
    .sort((a, b) => b.score - a.score)
    .map((g) => g.card);
}
