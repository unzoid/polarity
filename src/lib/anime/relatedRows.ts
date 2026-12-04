import type { Anime, AnimeCard, RelationType } from "./anilist";
import { FORMAT_LABEL, RELATION_LABEL } from "./format";
import type { AnimeSeason } from "./seasons";

const RELATION_ORDER: RelationType[] = [
  "PREQUEL", "SEQUEL", "PARENT", "SIDE_STORY", "SPIN_OFF", "ALTERNATIVE",
  "SUMMARY", "COMPILATION", "CONTAINS", "CHARACTER", "OTHER", "SOURCE", "ADAPTATION",
];
const WATCH_ORDER: RelationType[] = ["PREQUEL", "SEQUEL", "PARENT"];

export interface RelatedCard { card: AnimeCard; label: string }
export interface RelatedRows { watchOrder: RelatedCard[]; also: RelatedCard[] }
export interface FranchiseTabs { seasons: AnimeSeason[]; active: number; order?: AnimeCard[]; loading?: boolean }

const year = (c: AnimeCard) => c.seasonYear ?? c.startDate?.year;
const facts = (...parts: (string | number | null | undefined)[]) => parts.filter(Boolean).join(" · ");

export function relatedRows(anime: Anime, franchise?: FranchiseTabs): RelatedRows {
  const edges = anime.relations.edges
    .filter((e) => e.node.id !== anime.id)
    .sort((a, b) => RELATION_ORDER.indexOf(a.relationType) - RELATION_ORDER.indexOf(b.relationType) || (a.node.startDate?.year ?? 9999) - (b.node.startDate?.year ?? 9999));
  const edgeCard = (e: (typeof edges)[number]): RelatedCard => ({
    card: e.node,
    label: facts(RELATION_LABEL[e.relationType], e.node.format && FORMAT_LABEL[e.node.format], year(e.node)),
  });
  if (!franchise) {
    const watchOrder = edges.filter((e) => WATCH_ORDER.includes(e.relationType));
    return { watchOrder: watchOrder.map(edgeCard), also: edges.filter((e) => !watchOrder.includes(e)).map(edgeCard) };
  }
  const tabs = new Set(franchise.seasons.map((s) => s.card.id));
  const order = franchise.loading ? [] : (franchise.order ?? franchise.seasons.map((s) => s.card));
  const inOrder = new Set(order.map((c) => c.id));
  return {
    watchOrder: order.filter((c) => c.type !== "MANGA" && !tabs.has(c.id)).map((c) => ({ card: c, label: facts(c.format && FORMAT_LABEL[c.format], year(c)) })),
    also: edges
      .filter((e) => !tabs.has(e.node.id) && !inOrder.has(e.node.id) && !(franchise.loading && (e.relationType === "PREQUEL" || e.relationType === "SEQUEL") && e.node.type !== "MANGA"))
      .map(edgeCard),
  };
}
