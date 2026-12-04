import { useQuery } from "@tanstack/react-query";
import { call } from "../platform/bridge";
import { keys } from "../net/queryKeys";

export interface EpisodeFlags { filler: boolean; recap: boolean }
interface FlagLists { filler: number[]; recap: number[]; source?: "jikan" | "animefillerlist" }

export const slug = (t: string) =>
  t.replace(/\p{M}/gu, "").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

const flagSources = new WeakMap<Map<number, EpisodeFlags>, "jikan" | "animefillerlist">();
export const episodeFlagsSource = (flags: Map<number, EpisodeFlags> | undefined) => (flags ? flagSources.get(flags) : undefined);

export function flagMap({ filler, recap, source }: FlagLists): Map<number, EpisodeFlags> {
  const out = new Map<number, EpisodeFlags>();
  const at = (n: number) => out.get(n) ?? out.set(n, { filler: false, recap: false }).get(n)!;
  for (const n of filler) at(n).filler = true;
  for (const n of recap) at(n).recap = true;
  if (source) flagSources.set(out, source);
  return out;
}

export function useEpisodeFlags(malId: number | null | undefined, titles: (string | null | undefined)[] = [], enabled = true) {
  const slugs = [...new Set(titles.filter((t): t is string => !!t).map(slug).filter(Boolean))];
  return useQuery({
    queryKey: keys.anime.episodeFlags(malId),
    queryFn: async () => flagMap(await call<FlagLists>("anime_episode_flags", { malId: malId!, slugs }).catch(() => ({ filler: [], recap: [] }))),
    enabled: !!malId && enabled,
    staleTime: 60 * 60_000,
    retry: false,
  });
}
