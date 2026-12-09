import { useQuery } from "@tanstack/react-query";
import { Fragment, memo, useMemo, useState, type ReactNode } from "react";
import { api } from "../../lib/api";
import { BROWSE_GENRES, genreLabel, personIds, usePersonPhoto } from "../../lib/catalog";
import { formatRuntime } from "../../lib/format";
import { useLocale, useT } from "../../lib/i18n";
import { formatDate, formatNumber } from "../../lib/i18n/format";
import { keys, useRatings, useSettings, useStreams } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import type { ContentType, ExternalRatings, Meta } from "../../lib/types";
import { isFresh, metacriticTone } from "../../lib/ui";
import { BrandIcon } from "../BrandIcon";
import { letterboxdUrl } from "../CardMenu";
import { ArrowUpRight } from "../icons";
import { Img } from "../Img";
import { imdbUrl } from "../RatingRing";
import { Chip } from "../ui/Chip";
import { Tip } from "../ui/Tooltip";
import { NameList } from "./NameList";

export function TitleDetails({ meta, links: showLinks = true }: { meta: Meta; links?: boolean }) {
  const t = useT();
  const { locale } = useLocale();
  const { data: ratings } = useRatings(meta.type, meta.id);
  const { navigate } = useNavigation();
  const d = meta.details ?? {}, isSeries = meta.type === "series", ids = personIds(meta), browseGenres = BROWSE_GENRES[meta.type];
  const formatMoney = (value: number) =>
    formatNumber(value, { style: "currency", currency: "USD", notation: "compact", maximumFractionDigits: 1 }, locale);

  const genresNode = meta.genres?.length
    ? showLinks
      ? meta.genres.map((g, i) => (
          <Fragment key={g}>
            {i > 0 && ", "}
            {browseGenres.includes(g) ? <button type="button" className="name-link" onClick={() => navigate({ name: "discover", type: meta.type, genre: g })}>{genreLabel(g, t)}</button> : genreLabel(g, t)}
          </Fragment>
        ))
      : meta.genres.map((g) => genreLabel(g, t)).join(", ")
    : undefined;

  const seasonsValue = d.seasons
    ? d.episodes
      ? t("detail.seasonsAndEpisodes", {
          seasons: t("detail.seasonsLower", { count: d.seasons }),
          episodes: t("detail.episode.countLower", { count: d.episodes }),
        })
      : t("detail.seasonsLower", { count: d.seasons })
    : undefined;

  const info: [string, ReactNode][] = [
    [t("browse.genres"), genresNode],
    [isSeries ? t("detail.firstAired") : t("detail.released"), d.released ? formatDate(d.released, undefined, locale) : meta.releaseInfo],
    [t("detail.runtime"), formatRuntime(meta.runtime)],
    [t("detail.status"), isSeries ? d.status : undefined],
    [t("detail.seasons"), seasonsValue],
    [t("detail.rated"), meta.certification ?? ratings?.rated ?? undefined],
    [isSeries ? t("detail.createdBy") : t("detail.director"), meta.director?.length ? <NameList names={meta.director} ids={ids} /> : undefined],
    [t("detail.writers"), d.writers?.length ? <NameList names={d.writers} ids={ids} /> : undefined],
    [isSeries ? t("detail.network") : t("detail.studio"), d.studios?.join(", ")],
    [t("detail.country"), d.countries?.join(", ")],
    [t("detail.language"), d.languages?.join(", ")],
    [t("detail.budget"), d.budget ? formatMoney(d.budget) : undefined],
    [t("detail.boxOffice"), d.revenue ? formatMoney(d.revenue) : undefined],
  ];
  const awards = d.awards ?? ratings?.awards ?? undefined;
  const people = meta.people?.length ? meta.people : (meta.cast ?? []).map((name) => ({ name, character: undefined, photo: undefined }));
  const links = titleLinks(meta);

  return (
    <div className="details">
      {d.tagline && <p className="details-tagline">“{d.tagline}”</p>}
      {people.length > 0 && (
        <DetailsSection label={t("detail.cast")}>
          <ul className="people">{people.slice(0, 18).map((p, i) => <Cast key={`${p.name}/${p.character ?? ""}/${i}`} person={p} />)}</ul>
        </DetailsSection>
      )}
      <DetailsColumns facts={info}>
        {(meta.description || awards) && (
          <div className="details-main">
            {meta.description && <DetailsSection as="div" label={t("detail.story")}><p className="details-story">{meta.description}</p></DetailsSection>}
            {awards && <DetailsSection as="div" label={t("detail.awards")}><p className="details-awards">{awards}</p></DetailsSection>}
          </div>
        )}
      </DetailsColumns>
      {showLinks && links.length > 0 && (
        <DetailsLinks label={t("detail.elsewhere")}>
          {links.map((l) => (
            <Chip key={l.label} variant="link" data-site={l.site} onClick={() => void api.openExternal(l.url)}>
              <BrandIcon site={l.site} size={15} />{l.label}<ArrowUpRight className="details-link-out" size={13} aria-hidden />
            </Chip>
          ))}
        </DetailsLinks>
      )}
    </div>
  );
}

export const DetailsSection = ({ label, as: Tag = "section", className, children }: { label: string; as?: "section" | "div"; className?: string; children: ReactNode }) => (
  <Tag className={Tag === "section" ? ["details-section", className].filter(Boolean).join(" ") : className}><h3 className="details-label">{label}</h3>{children}</Tag>
);
export const DetailsColumns = ({ facts, children }: { facts: [string, ReactNode][]; children?: ReactNode }) => (
  <section className="details-section details-columns">{children}<FactList facts={facts} /></section>
);
export const FactList = ({ facts }: { facts: [string, ReactNode][] }) => (
  <dl className="details-facts">
    {facts.filter(([, v]) => v != null && v !== "" && v !== false).map(([k, v]) => <div key={k}><dt className="details-label">{k}</dt><dd>{v}</dd></div>)}
  </dl>
);
export const DetailsLinks = ({ label, children }: { label: string; children: ReactNode }) => (
  <DetailsSection label={label}><div className="details-links">{children}</div></DetailsSection>
);

const Cast = memo(function Cast({ person: p }: { person: { name: string; character?: string; photo?: string; tmdbId?: number } }) {
  const { data: found } = usePersonPhoto(p.name, !p.photo), [failedPhoto, setFailedPhoto] = useState<string>(), { navigate } = useNavigation();
  const rawPhoto = p.photo ?? found ?? undefined, photo = rawPhoto && failedPhoto !== rawPhoto ? rawPhoto : undefined;
  const face = (
    <>
      <span className="person-photo">{photo ? <Img src={photo} alt="" onFail={() => setFailedPhoto(rawPhoto)} /> : <span aria-hidden>{p.name.split(" ").map((x) => x[0]).slice(0, 2).join("")}</span>}</span>
      <span className="person-name">{p.name}</span>
      {p.character && <span className="person-role">{p.character}</span>}
    </>
  );
  return <li className="person">{p.tmdbId != null ? <button className="person-open" onClick={() => navigate({ name: "person", id: p.tmdbId!, title: p.name })}>{face}</button> : face}</li>;
});

function titleLinks(meta: Meta) {
  const imdb = imdbUrl(meta.id), tmdb = meta.details?.tmdbId;
  return [
    imdb && { site: "imdb", label: "IMDb", url: imdb },
    imdb && meta.type === "movie" && { site: "letterboxd", label: "Letterboxd", url: letterboxdUrl(meta.id) },
    meta.id.startsWith("tt") && { site: "trakt", label: "Trakt", url: `https://app.trakt.tv/${meta.type === "series" ? "shows" : "movies"}/${meta.id}` },
    tmdb && { site: "tmdb", label: "TMDB", url: `https://www.themoviedb.org/${meta.type === "series" ? "tv" : "movie"}/${tmdb}` },
    { site: "rt", label: "Rotten Tomatoes", url: `https://www.rottentomatoes.com/search?search=${encodeURIComponent(meta.name)}` },
  ].filter((x): x is { site: string; label: string; url: string } => !!x);
}

type ScoreKey = keyof NonNullable<ExternalRatings["links"]>;
type ScoreEntry = { key: ScoreKey; site: string; icon: ReactNode; value: string; tone?: string };

export function ScoreRow({ ratings: r }: { ratings?: ExternalRatings }) {
  const t = useT();
  const { data: settings } = useSettings();
  if (!r) return null;
  const p = settings?.ratingsProviders, links = r.links ?? {};
  const specs: [ScoreKey, number | null | undefined, (n: number) => Omit<ScoreEntry, "key">][] = [
    ["imdb", r.imdb, (n) => ({ site: "IMDb", icon: <BrandIcon site="imdb" />, value: n.toFixed(1) })],
    ["tmdb", r.tmdb, (n) => ({ site: "TMDB", icon: <BrandIcon site="tmdb" />, value: String(n) })],
    ["trakt", r.trakt, (n) => ({ site: "Trakt", icon: <BrandIcon site="trakt" />, value: String(n) })],
    ["letterboxd", r.letterboxd, (n) => ({ site: "Letterboxd", icon: <LetterboxdDots />, value: n.toFixed(1) })],
    ["rottenTomatoes", r.rottenTomatoes, (n) => { const f = isFresh(n); return { site: f ? t("detail.scoreFresh") : t("detail.scoreRotten"), icon: f ? <Tomato /> : <Splat />, value: `${n}%`, tone: f ? "fresh" : "rotten" }; }],
    ["audience", r.audience, (n) => { const f = isFresh(n); return { site: t("detail.scoreAudience"), icon: <Popcorn spilled={!f} />, value: `${n}%`, tone: f ? "fresh" : "rotten" }; }],
    ["metacritic", r.metacritic, (n) => ({ site: "Metacritic", icon: <BrandIcon site="metacritic" />, value: String(n), tone: metacriticTone(n) })],
    ["mal", r.mal, (n) => ({ site: "MyAnimeList", icon: <BrandIcon site="myanimelist" />, value: n.toFixed(1) })],
  ];
  const scores: ScoreEntry[] = specs.flatMap(([key, val, make]) => (val != null && (p?.[key] ?? true) ? [{ key, ...make(val) }] : []));
  if (!scores.length) return null;
  return (
    <ul className="score-row t-callout tabular" aria-label={t("detail.scores")}>
      {scores.map((s) => {
        const href = links[s.key], body = <><span className="score-row-icon">{s.icon}</span><span className="score-row-value">{s.value}</span></>;
        return (
          <li key={s.key} className="score-row-item" data-site={s.key} data-tone={s.tone}>
            {href ? (
              <Tip content={t("detail.scoreOpenTip", { site: s.site })} side="top"><button className="score-row-link" onClick={(e) => { e.stopPropagation(); void api.openExternal(href); }} aria-label={t("detail.scoreOpenSite", { site: s.site, value: s.value })}>{body}</button></Tip>
            ) : <Tip content={s.site} side="top"><span aria-label={t("detail.scoreValueAria", { site: s.site, value: s.value })}>{body}</span></Tip>}
          </li>
        );
      })}
    </ul>
  );
}

const LetterboxdDots = () => <svg viewBox="0 0 24 24" aria-hidden><circle cx="4.5" cy="12" r="4.4" fill="#ff8000" /><circle cx="12" cy="12" r="4.4" fill="#00e054" /><circle cx="19.5" cy="12" r="4.4" fill="#40bcf4" /></svg>;
const Popcorn = ({ spilled }: { spilled: boolean }) => (
  <svg viewBox="0 0 16 16" aria-hidden>
    <g transform={spilled ? "rotate(-35 8 9)" : undefined}>
      <circle cx="4.6" cy="5.6" r="2.1" fill={spilled ? "#0ac855" : "#ffd65c"} /><circle cx="8" cy="4.3" r="2.5" fill={spilled ? "#0ac855" : "#ffe9a3"} /><circle cx="11.4" cy="5.6" r="2.1" fill={spilled ? "#0ac855" : "#ffd65c"} />
      <path d="M2.8 6.6h10.4l-1.4 8.4H4.2z" fill="#fff" /><path d="M5 6.6h1.7l.4 8.4H5.6zM9.3 6.6H11l-.6 8.4H8.9z" fill={spilled ? "#0ac855" : "#fa320a"} />
    </g>
  </svg>
);
const Tomato = () => <svg viewBox="0 0 16 16" aria-hidden><circle cx="8" cy="9" r="6.25" fill="#fa320a" /><path d="M8 3.6c-.9-1.3-2.4-1.6-3.4-1.1 1 .3 1.6.9 1.9 1.6-1.2-.2-2.2.2-2.8 1 1.3-.2 2.4.1 3.1.8.3-.6.7-.9 1.2-1 .5.1.9.4 1.2 1 .7-.7 1.8-1 3.1-.8-.6-.8-1.6-1.2-2.8-1 .4-.8 1-1.3 1.9-1.6-1-.5-2.5-.2-3.4 1.1Z" fill="#00912d" /></svg>;
const Splat = () => <svg viewBox="0 0 16 16" aria-hidden><path d="M8.2 1.5c.7 1.6.4 2.6 1.3 2.8 1 .2 1.6-1.4 3-1.2-.5 1.4-1.6 2-1 2.8.7.8 2.2-.2 3.1.6-1.3.8-2.4.6-2.3 1.6 0 1 1.7 1.3 1.7 2.6-1.4-.3-2-1.4-2.9-.8-.8.6.2 2.2-.6 3.2-.9-1.2-.6-2.5-1.6-2.6-1 0-1.2 1.6-2.6 2 .2-1.5 1.3-2.1.7-2.9-.6-.8-2.2.2-3.4-.5 1.2-.8 2.5-.8 2.5-1.7 0-.9-1.6-1-2.3-2.3 1.5 0 2.2.9 3 .4.8-.6.1-2 .4-3.5 1 .9 1 2.2 1.9 2.1.8-.1.6-1.5 1.8-3.7Z" fill="#0ac855" /></svg>;

export function AgeRatingBadge({ certification }: { certification?: string }) {
  const t = useT();
  return certification ? <Tip content={t("detail.ageRating")} side="top"><span className="format-badge" role="img" aria-label={t("detail.ratedCertification", { certification })}>{certification}</span></Tip> : null;
}

export const FormatBadges = memo(function FormatBadges({ type, videoId }: { type: ContentType; videoId?: string }) {
  const { data: streams } = useStreams(type, videoId);
  const { data: subs } = useQuery({ queryKey: keys.subtitles(type, videoId), queryFn: () => api.subtitles(type, videoId!), enabled: !!videoId, staleTime: 60 * 60_000 });
  const hasSubs = !!subs?.length;
  const badges = useMemo(() => {
    let has4k = false, hasDv = false, hasHdr = false, hasAtmos = false;
    const list = streams?.streams;
    if (list) {
      for (let i = 0; i < list.length; i++) {
        const q = list[i].quality;
        if (q.lowQualitySource) continue;
        if (!has4k && (q.resolution ?? 0) >= 2160) has4k = true;
        if (!hasDv && q.dolbyVision) hasDv = true;
        if (!hasHdr && q.hdr) hasHdr = true;
        if (!hasAtmos && q.tags?.some((t) => t.toLowerCase() === "atmos")) hasAtmos = true;
        if (has4k && hasDv && hasAtmos) break;
      }
    }
    const out: string[] = [];
    if (has4k) out.push("4K");
    if (hasDv) out.push("Dolby Vision");
    else if (hasHdr) out.push("HDR");
    if (hasAtmos) out.push("Dolby Atmos");
    if (hasSubs) out.push("CC");
    return out;
  }, [streams?.streams, hasSubs]);
  return badges.length ? <span className="format-badges">{badges.map((b) => <span key={b} className="format-badge" data-long={b.length > 3 || undefined}>{b}</span>)}</span> : null;
});
