import type { AnimeCard } from "./anilist";
import { FORMAT_LABEL } from "./format";

export type ReadOn = "myanimelist" | "anilist";
export type EntryAction = { kind: "page" } | { kind: "youtube"; ytId: string; badge: string } | { kind: "site"; url: string; badge: string; site: string };
export interface EntryLinks { unknown: boolean; linked: boolean }

const YT_ID = /^[A-Za-z0-9_-]{11}$/;

export function youtubeVideoId(url: string): string | undefined {
  let u: URL;
  try { u = new URL(url); } catch { return undefined; }
  if (u.protocol !== "https:" && u.protocol !== "http:") return undefined;
  const host = u.hostname.replace(/^(www|m)\./, "");
  const [, first, second] = u.pathname.split("/");
  const id =
    host === "youtu.be" ? first :
    host === "youtube.com" || host === "youtube-nocookie.com" ? (first === "watch" ? u.searchParams.get("v") : first === "embed" || first === "shorts" ? second : undefined) :
    undefined;
  return id && YT_ID.test(id) ? id : undefined;
}

export const entryYoutubeId = (card: Pick<AnimeCard, "externalLinks">): string | undefined =>
  card.externalLinks?.filter((l) => l.site === "YouTube").map((l) => youtubeVideoId(l.url)).find(Boolean);

export const entryKind = (card: Pick<AnimeCard, "type" | "format">): string =>
  card.type === "MANGA" ? (card.format === "NOVEL" ? "Light novel" : card.format === "ONE_SHOT" ? "One-shot" : "Manga")
  : card.format === "MUSIC" ? "Music video"
  : card.format ? FORMAT_LABEL[card.format] : "Anime";

export function entrySite(card: Pick<AnimeCard, "id" | "idMal" | "type">, readOn: ReadOn): { url: string; site: string } {
  const kind = card.type === "MANGA" ? "manga" : "anime";
  if (readOn === "myanimelist" && Number.isSafeInteger(card.idMal) && card.idMal! > 0) return { url: `https://myanimelist.net/${kind}/${card.idMal}`, site: "MyAnimeList" };
  return { url: `https://anilist.co/${kind}/${Number.isSafeInteger(card.id) ? card.id : 0}`, site: "AniList" };
}

export const needsEntryLinks = (card: Pick<AnimeCard, "type" | "format" | "externalLinks">) =>
  card.type !== "MANGA" && card.format !== "MUSIC" && entryYoutubeId(card) !== undefined;

export function entryAction(card: AnimeCard, readOn: ReadOn, links?: EntryLinks): EntryAction {
  const badge = entryKind(card);
  const site = () => ({ kind: "site" as const, badge, ...entrySite(card, readOn) });
  if (card.type === "MANGA") return site();
  const ytId = entryYoutubeId(card);
  if (card.format !== "MUSIC" && !(ytId && links?.unknown && !links.linked)) return { kind: "page" };
  return ytId ? { kind: "youtube", ytId, badge } : site();
}
