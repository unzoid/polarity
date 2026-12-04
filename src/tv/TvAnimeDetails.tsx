import { AnimeRichDetails } from "../components/shared/title/TitleSurfaceParts";
import { useAnimeShowInfo } from "../lib/anime";

/** Anime rankings, characters, facts, and tags inside TV's Details panel. */
export function TvAnimeDetails({ id, name }: { id: string; name: string }) {
  const { data: info } = useAnimeShowInfo(id);
  const anime = !!info?.isAnime && !!(info.anilistId || info.malId);
  return <AnimeRichDetails variant="tv" anilistId={info?.anilistId} malId={info?.malId} titleName={name} enabled={anime} />;
}
