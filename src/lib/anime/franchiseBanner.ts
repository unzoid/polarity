import type { AnimeCard, AnimeTitle } from "./anilist";
import { baseTitle } from "./baseTitle";
import { distinctLabels } from "./seasonLabels";
import type { AnimeSeason } from "./seasons";

export interface BannerBase { base: AnimeCard; linked: string | null; label?: string }

export function bannerBase(
  card: AnimeCard,
  seasons: AnimeSeason[] | undefined,
  linked: (id: number) => string | null | undefined,
  title: (t: AnimeTitle) => string,
): BannerBase | undefined {
  const found = seasons && seasons.length > 1 && seasons.some((s) => s.card.id === card.id) ? seasons : undefined;
  if (!found) {
    const own = linked(card.id);
    return own === undefined ? undefined : { base: seasons?.find((s) => s.card.id === card.id)?.card ?? card, linked: own };
  }
  const base = baseTitle(found.map((s) => s.card), linked);
  const own = base && (base.imdb ?? linked(base.card.id));
  if (!base || own === undefined) return undefined;
  if (base.card.id === card.id) return { base: card, linked: own };
  const labels = distinctLabels(found.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]), found.map((s) => s.label));
  return { base: base.card, linked: own, label: labels[found.findIndex((s) => s.card.id === card.id)] };
}
