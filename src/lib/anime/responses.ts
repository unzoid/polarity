/** Safe runtime readers for AniList, ani.zip and AniSkip payloads (type-only imports). */
import { isRecord, listOf, num, str, strings } from "../parse";
import type { Span } from "../types";
import type { Anime, AnimeCard, AnimeTag, ChainLink, CharacterEdge, FuzzyDate, MediaFormat, MediaSeason, MediaStatus, Person, RelationType } from "./anilist";
import type { AniZip, AniZipEpisode } from "./anizip";

type Rec = Record<string, unknown>;
export const id = (v: unknown): number | undefined => (typeof v === "number" && Number.isSafeInteger(v) && v > 0 ? v : undefined);
const whole = (v: unknown): number | undefined => (typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : undefined);
const bool = (v: unknown): boolean | undefined => (typeof v === "boolean" ? v : undefined);
const oneOf = <T extends string>(values: readonly T[]) => (v: unknown): T | undefined => (values.includes(v as T) ? (v as T) : undefined);
const rec = (v: unknown): Rec => (isRecord(v) ? v : {});
const edges = <T>(v: unknown, read: (item: unknown) => T | undefined) => listOf(rec(v).edges, read);
const nodes = <T>(v: unknown, read: (item: unknown) => T | undefined) => listOf(rec(v).nodes, read);
const [nStr, nWhole, nId] = [(v: unknown) => str(v) ?? null, (v: unknown) => whole(v) ?? null, (v: unknown) => id(v) ?? null];
const pick = <K extends string, T>(src: Rec, keys: readonly K[], read: (v: unknown) => T) =>
  Object.fromEntries(keys.map((k) => [k, read(src[k])])) as Record<K, T>;

export const relationType = oneOf<RelationType>([
  "ADAPTATION", "PREQUEL", "SEQUEL", "PARENT", "SIDE_STORY", "CHARACTER",
  "SUMMARY", "ALTERNATIVE", "SPIN_OFF", "OTHER", "SOURCE", "COMPILATION", "CONTAINS",
]);
const formatOf = oneOf<MediaFormat>(["TV", "TV_SHORT", "MOVIE", "SPECIAL", "OVA", "ONA", "MUSIC", "MANGA", "NOVEL", "ONE_SHOT"]);
const statusOf = oneOf<MediaStatus>(["FINISHED", "RELEASING", "NOT_YET_RELEASED", "CANCELLED", "HIATUS"]);
const seasonOf = oneOf<MediaSeason>(["WINTER", "SPRING", "SUMMER", "FALL"]);
const mediaTypeOf = oneOf(["ANIME", "MANGA"] as const);
const roleOf = oneOf(["MAIN", "SUPPORTING", "BACKGROUND"] as const);
const rankTypeOf = oneOf(["RATED", "POPULAR"] as const);
const coverTypeOf = oneOf(["Banner", "Poster", "Fanart", "Clearlogo"] as const);
const ROLE_ORDER = { MAIN: 0, SUPPORTING: 1, BACKGROUND: 2 } as const;

const fuzzyDate = (v: unknown): FuzzyDate | undefined => (isRecord(v) ? pick(v, ["year", "month", "day"], nWhole) : undefined);
const readLink = (l: unknown): { site: string; url: string } | undefined => {
  const [site, url] = [str(rec(l).site), str(rec(l).url)];
  return site !== undefined && url !== undefined ? { site, url } : undefined;
};

export function readCard(v: unknown): AnimeCard | undefined {
  if (!isRecord(v)) return undefined;
  const cardId = id(v.id);
  if (cardId === undefined) return undefined;
  const next = rec(v.nextAiringEpisode);
  const [episode, airingAt] = [whole(next.episode), whole(next.airingAt)];
  return {
    id: cardId, idMal: nId(v.idMal), type: mediaTypeOf(v.type), bannerImage: nStr(v.bannerImage),
    title: pick(rec(v.title), ["romaji", "english", "native"], nStr),
    coverImage: pick(rec(v.coverImage), ["extraLarge", "large", "color"], nStr),
    format: formatOf(v.format) ?? null, status: statusOf(v.status) ?? null, season: seasonOf(v.season) ?? null,
    ...pick(v, ["episodes", "duration", "seasonYear", "popularity"], nWhole),
    averageScore: num(v.averageScore) ?? null, genres: strings(v.genres), startDate: fuzzyDate(v.startDate),
    nextAiringEpisode: episode !== undefined && airingAt !== undefined ? { episode, airingAt, timeUntilAiring: num(next.timeUntilAiring) ?? 0 } : null,
    ...("description" in v && { description: nStr(v.description) }),
    ...("externalLinks" in v && { externalLinks: listOf(v.externalLinks, readLink) }),
  };
}

export const readCards = (v: unknown): AnimeCard[] => listOf(v, readCard);

export function readLinked(v: unknown): ChainLink | undefined {
  const card = readCard(v);
  if (!card) return undefined;
  return {
    ...card,
    relations: {
      edges: edges(rec(v).relations, (e) => {
        const [r, node] = [rec(e), rec(rec(e).node)];
        const [relation, nodeId] = [relationType(r.relationType), id(node.id)];
        if (!relation || nodeId === undefined) return undefined;
        const full = isRecord(node.relations) ? readLinked(node) : undefined;
        return { relationType: relation, node: { id: nodeId, type: nStr(node.type), format: formatOf(node.format) ?? null, ...(full && { full }) } };
      }),
    },
  };
}

export function readChained(v: unknown): AnimeCard | undefined {
  const linked = readLinked(v);
  if (!linked) return undefined;
  const { relations, ...card } = linked;
  return { ...card, chain: relations.edges.filter((e) => e.relationType === "PREQUEL" || e.relationType === "SEQUEL").map((e) => e.node.id) };
}

export function readRecommendations(v: unknown): Anime["recommendations"] {
  const r = rec(v);
  const hasNextPage = bool(rec(r.pageInfo).hasNextPage);
  return {
    nodes: nodes(r, (n) => (isRecord(n) ? { rating: num(n.rating) ?? 0, mediaRecommendation: readChained(n.mediaRecommendation) ?? null } : undefined)),
    ...(hasNextPage !== undefined && { hasNextPage }),
  };
}

export function readSlot(v: unknown) {
  const slot = rec(v);
  const media = readCard(slot.media);
  const [slotId, episode, airingAt] = [id(slot.id), whole(slot.episode), whole(slot.airingAt)];
  if (!media || slotId === undefined || episode === undefined || airingAt === undefined) return undefined;
  const m = rec(slot.media);
  return { id: slotId, episode, airingAt, media: { ...media, isAdult: bool(m.isAdult), countryOfOrigin: nStr(m.countryOfOrigin) } };
}

export const readPage = (data: unknown, field: string): { hasNextPage: boolean; items: unknown } => {
  const page = rec(rec(data).Page);
  return { hasNextPage: rec(page.pageInfo).hasNextPage === true, items: page[field] };
};

const person = (v: unknown): Person | undefined => {
  const [p, name] = [rec(v), rec(rec(v).name)];
  const [personId, full] = [id(p.id), str(name.full)];
  return personId !== undefined && full !== undefined ? { id: personId, name: { full, native: nStr(name.native) }, image: isRecord(p.image) ? { large: nStr(p.image.large) } : null } : undefined;
};

const character = (v: unknown): CharacterEdge | undefined => {
  const [e, node] = [rec(v), person(rec(v).node)];
  if (!node) return undefined;
  const voices = (lang: string) => listOf(e.voiceActors, (a) => (str(rec(a).languageV2) === lang ? person(a) : undefined));
  return { role: roleOf(e.role) ?? "BACKGROUND", node, ja: voices("Japanese"), en: voices("English") };
};

const tag = (v: unknown): AnimeTag | undefined => {
  const [t, name] = [rec(v), str(rec(v).name)];
  return name === undefined ? undefined : { name, rank: num(t.rank) ?? 0, description: nStr(t.description), isMediaSpoiler: t.isMediaSpoiler === true, isGeneralSpoiler: t.isGeneralSpoiler === true, category: nStr(t.category) };
};

export function readAnime(v: unknown): Anime | undefined {
  const card = readCard(v);
  if (!card) return undefined;
  const [m, trailer] = [rec(v), rec(rec(v).trailer)];
  return {
    ...card, ...pick(m, ["description", "source", "hashtag", "countryOfOrigin"], nStr),
    synonyms: strings(m.synonyms), endDate: fuzzyDate(m.endDate), meanScore: num(m.meanScore) ?? null, favourites: nWhole(m.favourites), isAdult: bool(m.isAdult),
    trailer: str(trailer.id) && str(trailer.site) ? { id: trailer.id as string, site: trailer.site as string } : null,
    studios: {
      edges: edges(m.studios, (e) => {
        const node = rec(rec(e).node);
        const [studioId, name] = [id(node.id), str(node.name)];
        return studioId !== undefined && name !== undefined ? { isMain: rec(e).isMain === true, node: { id: studioId, name, isAnimationStudio: node.isAnimationStudio === true } } : undefined;
      }),
    },
    tags: listOf(m.tags, tag),
    relations: { edges: edges(m.relations, (e) => { const [relation, node] = [relationType(rec(e).relationType), readCard(rec(e).node)]; return relation && node && { relationType: relation, node }; }) },
    characters: { edges: edges(m.characters, character).sort((a, b) => ROLE_ORDER[a.role] - ROLE_ORDER[b.role]) },
    staff: { edges: edges(m.staff, (e) => { const node = person(rec(e).node); return node && { role: str(rec(e).role) ?? "", node }; }) },
    recommendations: readRecommendations(m.recommendations),
    externalLinks: listOf(m.externalLinks, (l) => { const base = readLink(l); return base && { ...base, ...pick(rec(l), ["type", "color", "icon", "language"], nStr) }; }),
    rankings: listOf(m.rankings, (x) => {
      const r = rec(x);
      const [rank, type] = [whole(r.rank), rankTypeOf(r.type)];
      return rank !== undefined && type ? { rank, type, context: str(r.context) ?? "", allTime: r.allTime === true, season: seasonOf(r.season) ?? null, year: nWhole(r.year) } : undefined;
    }),
    airingSchedule: { nodes: nodes(m.airingSchedule, (n) => { const [ep, at] = [whole(rec(n).episode), whole(rec(n).airingAt)]; return ep !== undefined && at !== undefined ? { episode: ep, airingAt: at } : undefined; }) },
  };
}

const texts = (v: unknown): Record<string, string> => Object.fromEntries(Object.entries(rec(v)).filter((e): e is [string, string] => typeof e[1] === "string"));

const episode = (key: string, v: unknown): AniZipEpisode | undefined =>
  isRecord(v)
    ? {
        episode: str(v.episode) ?? key,
        ...pick(v, ["seasonNumber", "episodeNumber", "absoluteEpisodeNumber"], whole),
        ...pick(v, ["airDate", "airdate", "airDateUtc", "overview", "summary", "image"], str),
        ...pick(v, ["runtime", "length"], num),
        title: isRecord(v.title) ? texts(v.title) : undefined,
        rating: str(v.rating) ?? (num(v.rating) === undefined ? undefined : String(v.rating)),
      }
    : undefined;

export function readAniZip(v: unknown): AniZip | null {
  if (!isRecord(v) || !isRecord(v.mappings)) return null;
  const m = v.mappings;
  const episodes = Object.fromEntries(Object.entries(rec(v.episodes)).flatMap(([k, e]) => { const r = episode(k, e); return r ? [[k, r]] : []; }));
  return {
    titles: isRecord(v.titles) ? texts(v.titles) : undefined, ...pick(v, ["episodeCount", "specialCount"], whole),
    images: listOf(v.images, (i) => { const [coverType, url] = [coverTypeOf(rec(i).coverType), str(rec(i).url)]; return coverType && url !== undefined ? { coverType, url } : undefined; }),
    mappings: { ...pick(m, ["anilist_id", "mal_id", "kitsu_id"], id), ...pick(m, ["thetvdb_id", "anidb_id"], nId), imdb_id: nStr(m.imdb_id), themoviedb_id: str(m.themoviedb_id) ?? nId(m.themoviedb_id), type: str(m.type) },
    episodes,
  };
}

export function readSkipTimes(v: unknown): { kind: string; span: Span }[] {
  const r = rec(v);
  if (r.found !== true) return [];
  return listOf(r.results, (x) => {
    const [kind, interval] = [str(rec(x).skipType), rec(rec(x).interval)];
    const [start, end] = [num(interval.startTime), num(interval.endTime)];
    return kind !== undefined && start !== undefined && end !== undefined && start >= 0 && end > start ? { kind, span: { start, end } } : undefined;
  });
}
