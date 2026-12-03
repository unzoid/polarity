import type { CSSProperties } from "react";
import { Img } from "../components/Img";
import { FORMAT_LABEL, SEASON_LABEL, SOURCE_LABEL, STATUS_LABEL, useAnimeDetails, useAnimeShowInfo, type MediaFormat, type MediaSeason, type MediaStatus } from "../lib/anime";
import { usePrefs } from "../lib/settings";
import type { AnimeRichDetails } from "../lib/types";

/** Characters shown: a screen and a half of them, read from the sofa; the rest are on desktop's Details. */
const CHARACTERS = 12;
const TAGS = 16;

/**
 * An anime's own details under its Details panel, as desktop's Details tab has them (desk/TitleView.tsx
 * AnimeDetailsTab): where it ranks, its characters and their voices, the facts AniList keeps (format, studio,
 * source, season…) and its tags. Nothing to press, so it never takes focus: the panel's arrows read on through it.
 * Nothing at all for a title that isn't anime.
 */
export function TvAnimeDetails({ id, name }: { id: string; name: string }) {
  const { data: info } = useAnimeShowInfo(id);
  const anime = !!info?.isAnime && !!(info.anilistId || info.malId);
  const { data, isPending } = useAnimeDetails(info?.anilistId, info?.malId, anime);
  const { animeVoices, animeSpoilerTags } = usePrefs();
  if (!anime) return null;
  if (isPending) return <div className="tv-ad tv-ad-pending" aria-hidden />;
  if (!data?.anilistId) return null;

  const facts = animeFacts(data, name);
  const characters = (data.characters ?? []).slice(0, CHARACTERS);
  const tags = (data.tags ?? []).filter((t) => animeSpoilerTags || !t.spoiler).slice(0, TAGS);
  const rankings = data.rankings ?? [];

  return (
    <div className="tv-ad">
      {rankings.length > 0 && (
        <div className="tv-ad-ranks">
          {rankings.slice(0, 4).map((r) => {
            const ctx = r.context ? r.context[0].toUpperCase() + r.context.slice(1) : "";
            const when = !r.allTime && r.year ? ` ${r.season ? `${SEASON_LABEL[r.season as MediaSeason] ?? r.season} ` : ""}${r.year}` : "";
            return (
              <span key={`${r.rank}/${r.context}/${r.year}/${r.season}`} className="tv-ad-rank tabular">
                <strong>#{r.rank}</strong> {ctx}
                {when}
              </span>
            );
          })}
        </div>
      )}

      {characters.length > 0 && (
        <section className="tv-ad-section">
          <h3 className="details-label">Characters &amp; Voice Actors</h3>
          <ul className="tv-ad-cast">
            {characters.map((c) => {
              const english = animeVoices === "english";
              const va = english ? (c.voiceEn ?? c.voiceJa) : (c.voiceJa ?? c.voiceEn);
              return (
                <li key={c.id} className="tv-ad-pair">
                  <Face src={c.image} />
                  <span className="tv-ad-text">
                    <strong>{c.name}</strong>
                    <span>{va ? `${va.name}${english && c.voiceEn ? " · English" : ""}` : c.role}</span>
                  </span>
                  {va && <Face src={va.image} />}
                </li>
              );
            })}
          </ul>
        </section>
      )}

      {facts.length > 0 && (
        <section className="tv-ad-section">
          <h3 className="details-label">Information</h3>
          <dl className="tv-ad-facts">
            {facts.map(([k, v]) => (
              <div key={k}>
                <dt className="details-label">{k}</dt>
                <dd>{v}</dd>
              </div>
            ))}
          </dl>
        </section>
      )}

      {tags.length > 0 && (
        <section className="tv-ad-section">
          <h3 className="details-label">Tags</h3>
          <ul className="tv-ad-tags">
            {tags.map((t) => (
              <li key={t.name} className="tv-ad-tag" style={{ "--rank": `${t.rank ?? 0}%` } as CSSProperties}>
                {t.name}
                {t.rank ? <span className="tabular">{t.rank}%</span> : null}
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

function Face({ src }: { src?: string }) {
  return src ? <Img src={src} alt="" className="tv-ad-photo" loading="lazy" /> : <span className="tv-ad-photo" aria-hidden />;
}

function animeFacts(data: AnimeRichDetails, name: string): [string, string][] {
  const aired = [shortDate(data.startDate), data.status === "RELEASING" ? "now" : shortDate(data.endDate)].filter(Boolean);
  const season = data.season && data.seasonYear ? `${SEASON_LABEL[data.season as MediaSeason] ?? data.season} ${data.seasonYear}` : undefined;
  const aka = (data.synonyms ?? [])
    .filter((s) => s.toLowerCase() !== name.toLowerCase())
    .slice(0, 3)
    .join(" · ");
  const facts: [string, string | undefined][] = [
    ["Format", data.format ? (FORMAT_LABEL[data.format as MediaFormat] ?? data.format) : undefined],
    ["Episodes", data.episodes ? String(data.episodes) : undefined],
    ["Episode length", data.duration ? `${data.duration} min` : undefined],
    ["Status", data.status ? (STATUS_LABEL[data.status as MediaStatus] ?? data.status) : undefined],
    ["Aired", aired.length ? aired.join(" to ") : undefined],
    ["Season", season],
    ["Studio", data.studios?.length ? data.studios.join(", ") : undefined],
    ["Source", data.source ? (SOURCE_LABEL[data.source] ?? data.source) : undefined],
    ["Average score", data.averageScore ? `${data.averageScore}%` : undefined],
    ["Also known as", aka || undefined],
  ];
  return facts.filter((f): f is [string, string] => !!f[1]);
}

function shortDate(iso?: string): string | undefined {
  if (!iso) return undefined;
  const parts = iso.split("-").map(Number);
  if (!parts[0]) return undefined;
  if (parts.length === 1) return String(parts[0]);
  const d = new Date(Date.UTC(parts[0], (parts[1] || 1) - 1, parts[2] || 1));
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString(undefined, parts.length === 3 ? { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" } : { month: "short", year: "numeric", timeZone: "UTC" });
}
