import type { CSSProperties } from "react";
import { cleanDescription, useAnimeTitle, type Anime } from "../../lib/anime";
import { api } from "../../lib/api";
import { useLocale, useT } from "../../lib/i18n";
import { setPrefs, usePref } from "../../lib/settings";
import { formatFuzzyDate } from "../shared/browseAnime";
import { buildAnimeFactRows, formatRankingText } from "../shared/title/titleModel";
import { DetailsColumns, DetailsLinks, DetailsSection } from "../title/TitleDetails";
import { Badge, Chip } from "../ui/Chip";

/** An anime's details from AniList: rankings, story, tags, facts, and official/external links. */
export function AnimeDetails({ anime }: { anime: Anime }) {
  const t = useT();
  const { locale } = useLocale();
  const animeSpoilerTags = usePref("animeSpoilerTags");
  const title = useAnimeTitle();
  const paragraphs = cleanDescription(anime.description);
  const studios = anime.studios.edges.filter((e) => e.node.isAnimationStudio).map((e) => e.node.name);
  const producers = anime.studios.edges.filter((e) => !e.node.isAnimationStudio).map((e) => e.node.name).slice(0, 4);
  const spoilers = anime.tags.filter((tag) => tag.isMediaSpoiler || tag.isGeneralSpoiler).length;
  const tags = anime.tags.filter((tag) => animeSpoilerTags || !(tag.isMediaSpoiler || tag.isGeneralSpoiler));
  const streaming = anime.externalLinks.filter((l) => l.type === "STREAMING");
  const rankings = anime.rankings.filter((r) => r.rank <= 100).slice(0, 4);
  const aka = [anime.title.romaji, anime.title.english, anime.title.native, ...(anime.synonyms ?? [])].filter((s) => s && s !== title(anime.title)).slice(0, 4).join(" · ");
  const facts = buildAnimeFactRows(
    { ...anime, aired: [formatFuzzyDate(anime.startDate, locale), anime.status === "RELEASING" ? t("anime.details.present") : formatFuzzyDate(anime.endDate, locale)], studios, producers, aka },
    true,
    t,
    locale,
  );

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
            <DetailsSection as="div" label={t("anime.details.story")}>{paragraphs.map((p, i) => <p key={i} className="details-story">{p}</p>)}</DetailsSection>
            {tags.length > 0 && (
              <DetailsSection label={t("anime.details.tags")}>
                <div className="anime-tags">
                  {tags.map((tag) => <Badge key={tag.name} variant="tag" data-spoiler={tag.isMediaSpoiler || tag.isGeneralSpoiler} title={tag.description ?? undefined}>{tag.name} <span className="tabular">{tag.rank}%</span></Badge>)}
                  {spoilers > 0 && (
                    <button className="settings-link anime-spoilers" onClick={() => setPrefs({ animeSpoilerTags: !animeSpoilerTags })}>
                      {animeSpoilerTags ? t("anime.details.hideSpoilers") : t("anime.details.showSpoilers", { count: spoilers })}
                    </button>
                  )}
                </div>
              </DetailsSection>
            )}
            {streaming.length > 0 && (
              <DetailsLinks label={t("anime.details.watchOfficially")}>
                {streaming.map((l) => (
                  <Chip key={l.url} variant="link" style={{ "--site": l.color ?? "#ffffff" } as CSSProperties} onClick={() => void api.openExternal(l.url)}>
                    {l.icon && <img src={l.icon} alt="" className="anime-link-icon" />}{l.site}
                    {l.language && l.language !== "English" ? <span className="muted"> · {l.language}</span> : null}
                  </Chip>
                ))}
              </DetailsLinks>
            )}
            <DetailsLinks label={t("anime.details.elsewhere")}>
              <Chip variant="link" style={{ "--site": "#02a9ff" } as CSSProperties} onClick={() => void api.openExternal(`https://anilist.co/anime/${anime.id}`)}>AniList</Chip>
              {anime.idMal && <Chip variant="link" style={{ "--site": "#2e51a2" } as CSSProperties} onClick={() => void api.openExternal(`https://myanimelist.net/anime/${anime.idMal}`)}>MyAnimeList</Chip>}
            </DetailsLinks>
          </div>
        </DetailsColumns>
      </div>
    </section>
  );
}
