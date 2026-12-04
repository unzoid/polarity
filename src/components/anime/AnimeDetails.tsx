import type { CSSProperties } from "react";
import { cleanDescription, fuzzyDate, useAnimeTitle, type Anime } from "../../lib/anime";
import { api } from "../../lib/api";
import { setPrefs, usePref } from "../../lib/settings";
import { buildAnimeFactRows, formatRankingText } from "../shared/title/titleModel";
import { DetailsColumns, DetailsLinks, DetailsSection } from "../title/TitleDetails";
import { Badge, Chip } from "../ui/Chip";

/** An anime's details from AniList: rankings, story, tags, facts, and official/external links. */
export function AnimeDetails({ anime }: { anime: Anime }) {
  const animeSpoilerTags = usePref("animeSpoilerTags");
  const title = useAnimeTitle();
  const paragraphs = cleanDescription(anime.description);
  const studios = anime.studios.edges.filter((e) => e.node.isAnimationStudio).map((e) => e.node.name);
  const producers = anime.studios.edges.filter((e) => !e.node.isAnimationStudio).map((e) => e.node.name).slice(0, 4);
  const spoilers = anime.tags.filter((t) => t.isMediaSpoiler || t.isGeneralSpoiler).length;
  const tags = anime.tags.filter((t) => animeSpoilerTags || !(t.isMediaSpoiler || t.isGeneralSpoiler));
  const streaming = anime.externalLinks.filter((l) => l.type === "STREAMING");
  const rankings = anime.rankings.filter((r) => r.rank <= 100).slice(0, 4);
  const aka = [anime.title.romaji, anime.title.english, anime.title.native, ...(anime.synonyms ?? [])].filter((t) => t && t !== title(anime.title)).slice(0, 4).join(" · ");
  const facts = buildAnimeFactRows({ ...anime, aired: [fuzzyDate(anime.startDate), anime.status === "RELEASING" ? "now" : fuzzyDate(anime.endDate)], studios, producers, aka });

  return (
    <section className="about anime-about">
      <div className="details">
        {rankings.length > 0 && (
          <div className="anime-rankings">
            {rankings.map((r) => <Badge key={`${r.type}/${r.context}/${r.year}/${r.season}`} variant="rank" className="tabular"><strong>#{r.rank}</strong> {formatRankingText(r)}</Badge>)}
          </div>
        )}
        <DetailsColumns facts={facts}>
          <div className="anime-about-main">
            <DetailsSection as="div" label="Story">{paragraphs.map((p, i) => <p key={i} className="details-story">{p}</p>)}</DetailsSection>
            {tags.length > 0 && (
              <DetailsSection label="Tags">
                <div className="anime-tags">
                  {tags.map((t) => <Badge key={t.name} variant="tag" data-spoiler={t.isMediaSpoiler || t.isGeneralSpoiler} title={t.description ?? undefined}>{t.name} <span className="tabular">{t.rank}%</span></Badge>)}
                  {spoilers > 0 && (
                    <button className="settings-link anime-spoilers" onClick={() => setPrefs({ animeSpoilerTags: !animeSpoilerTags })}>
                      {animeSpoilerTags ? "Hide spoiler tags" : `Show ${spoilers} spoiler tag${spoilers === 1 ? "" : "s"}`}
                    </button>
                  )}
                </div>
              </DetailsSection>
            )}
            {streaming.length > 0 && (
              <DetailsLinks label="Watch Officially">
                {streaming.map((l) => (
                  <Chip key={l.url} variant="link" style={{ "--site": l.color ?? "#ffffff" } as CSSProperties} onClick={() => void api.openExternal(l.url)}>
                    {l.icon && <img src={l.icon} alt="" className="anime-link-icon" />}{l.site}
                    {l.language && l.language !== "English" ? <span className="muted"> · {l.language}</span> : null}
                  </Chip>
                ))}
              </DetailsLinks>
            )}
            <DetailsLinks label="Elsewhere">
              <Chip variant="link" style={{ "--site": "#02a9ff" } as CSSProperties} onClick={() => void api.openExternal(`https://anilist.co/anime/${anime.id}`)}>AniList</Chip>
              {anime.idMal && <Chip variant="link" style={{ "--site": "#2e51a2" } as CSSProperties} onClick={() => void api.openExternal(`https://myanimelist.net/anime/${anime.idMal}`)}>MyAnimeList</Chip>}
            </DetailsLinks>
          </div>
        </DetailsColumns>
      </div>
    </section>
  );
}
