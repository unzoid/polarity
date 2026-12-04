import type { SkipSegments, Span } from "../types";
import { parseVideoId } from "../library/identity";
import { cachedAniZip, regularEpisodes } from "./anizip";
import { animeLinks } from "./links";
import { playContext } from "./playContext";
import { readSkipTimes } from "./responses";

async function resolve(videoId: string): Promise<{ malId: number; episode: number } | null> {
  const known = playContext.episode(videoId);
  if (known?.mal) return { malId: known.mal, episode: known.episode };
  const v = parseVideoId(videoId);
  if (v?.episode === undefined) return null;
  if (v.title.kind === "kitsu") {
    const link = (await animeLinks()).find((l) => l.kitsu === Number(v.title.value) && l.mal);
    return link ? { malId: link.mal!, episode: v.episode } : null;
  }
  if (v.title.kind !== "imdb") return null;
  const zip = await cachedAniZip({ imdb_id: v.title.value }).catch(() => null);
  const malId = zip?.mappings.mal_id;
  const ep = malId ? regularEpisodes(zip).find((x) => x.seasonNumber === (v.season ?? 1) && x.episodeNumber === v.episode) : undefined;
  return ep ? { malId: malId!, episode: Number(ep.episode) } : null;
}

const SKIP_QUERY = ["op", "ed", "recap", "mixed-op", "mixed-ed"].map((t) => `types=${t}`).join("&");

export async function aniSkipSegments(videoId: string): Promise<Partial<SkipSegments>> {
  const target = await resolve(videoId);
  if (!target) return {};
  const res = await fetch(`https://api.aniskip.com/v2/skip-times/${target.malId}/${target.episode}?${SKIP_QUERY}&episodeLength=0`).catch(() => null);
  if (!res?.ok) return {};
  const found = readSkipTimes(await res.json().catch(() => null));
  const span = (kinds: string[]): Span | undefined => found.find((x) => kinds.includes(x.kind))?.span;
  const [intro, outro, recap] = [span(["op", "mixed-op"]), span(["ed", "mixed-ed"]), span(["recap"])];
  return { ...(intro && { intro }), ...(outro && { outro }), ...(recap && { recap }) };
}
