import type { AnimeCard } from "./anilist";
import { baseTitle, type BaseTitle } from "./baseTitle";

export interface HeroImdb { of: number; id: string | null | undefined }
export interface PageArtSource { base?: BaseTitle; first?: AnimeCard; hero?: number; known: boolean; firstEntry: boolean; imdb: string | null | undefined }

export function pageArtSource({
  separate, seasonsLoading, found, shown, active, separateFirst, linked, played,
}: {
  separate: boolean; seasonsLoading: boolean; found: AnimeCard[] | undefined; shown: AnimeCard | undefined;
  active: number; separateFirst: boolean | undefined; linked: (id: number) => string | null | undefined; played: HeroImdb | undefined;
}): PageArtSource {
  const base = found && baseTitle(found, linked);
  const first = found ? base?.card : shown;
  const hero = found ? base?.card.id : shown?.id;
  const plays = hero !== undefined && played?.of === hero ? played.id : undefined;
  const known = separate ? separateFirst !== undefined : !seasonsLoading && (!found || !!base);
  const firstEntry = separate ? !!separateFirst : known && (!base || base.card.id === active);
  const imdb = !known || !first ? undefined : separate ? (firstEntry ? plays : null) : (base?.imdb ?? artTitle(linked(first.id), plays));
  return { base: base || undefined, first, hero, known, firstEntry, imdb };
}

export const artTitle = (linked: string | null | undefined, played: string | null | undefined): string | null | undefined =>
  linked !== null ? linked : played === undefined ? undefined : played?.startsWith("tt") ? played : null;
