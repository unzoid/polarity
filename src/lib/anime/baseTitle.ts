import type { AnimeCard, MediaFormat } from "./anilist";

export interface BaseTitle { card: AnimeCard; imdb?: string }

const TV_LIKE = new Set<MediaFormat>(["TV_SHORT", "ONA"]);
const aired = (c: AnimeCard) => (c.startDate?.year ? c.startDate.year * 10_000 + (c.startDate.month ?? 12) * 100 + (c.startDate.day ?? 31) : Infinity);
const earliest = (cards: AnimeCard[]) => cards.reduce((a, b) => (aired(b) < aired(a) ? b : a));

export function baseTitle(entries: AnimeCard[], linked: (id: number) => string | null | undefined): BaseTitle | undefined {
  if (!entries.length) return undefined;
  const tv = entries.filter((e) => e.format === "TV");
  const series = tv.length ? tv : entries.filter((e) => e.format && TV_LIKE.has(e.format));
  if (!series.length) return { card: entries[0] };
  if (tv.length) {
    const ids = tv.map((e) => linked(e.id));
    if (ids.some((id) => id === undefined)) return undefined;
    const bySeries = new Map<string, AnimeCard[]>();
    tv.forEach((e, i) => {
      const id = ids[i];
      if (id?.startsWith("tt")) bySeries.set(id, [...(bySeries.get(id) ?? []), e]);
    });
    let best: { imdb: string; cards: AnimeCard[] } | undefined;
    for (const [imdb, cards] of bySeries)
      if (!best || cards.length > best.cards.length || (cards.length === best.cards.length && aired(earliest(cards)) < aired(earliest(best.cards)))) best = { imdb, cards };
    if (best) return { card: earliest(best.cards), imdb: best.imdb };
  }
  return { card: earliest(series) };
}
