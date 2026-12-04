import "../styles/anime.css";
import "../styles/detail.css";
import "../styles/title/episode-ratings.css";
import { memo, startTransition, useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import { AnimeCharacters } from "../components/anime/AnimeCharacters";
import { AnimeDetails } from "../components/anime/AnimeDetails";
import { AnimeEpisodes, SeasonTabs, type Franchise } from "../components/anime/AnimeEpisodes";
import { AnimeHero } from "../components/anime/AnimeHero";
import { AnimeListPanels } from "../components/anime/AnimeListPanel";
import { AnimeRelated } from "../components/anime/AnimeRelated";
import { FilmCard } from "../components/anime/FilmCard";
import { preloadPlayerNow } from "../components/PlayerLayer";
import { ClassicDetailLoading, ClassicDetailShell, useClassicDetail } from "../components/shared/title/ClassicDetailShell";
import { useAnimeFranchise } from "../components/shared/title/titleModel";
import { EmptyState } from "../components/ui/EmptyState";
import { useAniZip, useLinkedImdbs, type Anime, type AnimeCard as Card, type HeroImdb } from "../lib/anime";
import { LIMIT_NOTICE } from "../lib/catalog";
import { prefetchMeta } from "../lib/net";
import { useFormFactor, whenIdle } from "../lib/ui";

/** Classic anime page: AniList franchise tabs, ani.zip episodes, hero, list panels, cast, details, and related rows. */
export function AnimeDetail({ id, preview, episode }: { id: number; preview?: Card; episode?: string }) {
  const f = useAnimeFranchise(id, preview, useFormFactor().form === "phone");

  // Defer below-the-fold franchise body and backdrop trailer by 1 rAF + startTransition so hero paints on frame 0.
  const [bodyReady, setBodyReady] = useState(false);
  useEffect(() => {
    setBodyReady(false);
    let cancelled = false;
    const raf = requestAnimationFrame(() => {
      if (!cancelled) startTransition(() => setBodyReady(true));
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
    };
  }, [id]);

  // Start ani.zip + stored IMDb link lookup on frame 0 in parallel with useAnime(id) to break the serial waterfall.
  const earlyIds = useMemo(() => [id], [id]);
  const earlyLinked = useLinkedImdbs(earlyIds);
  const { data: earlyZip } = useAniZip(id, true);
  const earlyImdb = earlyLinked(id) ?? earlyZip?.mappings.imdb_id ?? undefined;
  const earlyType = (f.shown?.format ?? preview?.format) === "MOVIE" ? "movie" : "series";
  useEffect(() => {
    if (earlyImdb?.startsWith("tt")) void prefetchMeta(earlyType, earlyImdb);
  }, [earlyType, earlyImdb]);

  const [heroImdb, setHeroImdb] = useState<HeroImdb>();
  const heroId = f.source.hero;
  const onImdb = useCallback((imdbId: string | null | undefined) => setHeroImdb(heroId === undefined ? undefined : { of: heroId, id: imdbId }), [heroId]);
  const imdb = heroId !== undefined && heroImdb?.of === heroId ? heroImdb.id : undefined;
  const trailerId = f.found ? (f.firstKnown ? f.franchiseImdb : undefined) : f.firstEntry ? imdb : undefined;
  const shell = useClassicDetail(bodyReady && trailerId?.startsWith("tt") ? trailerId : undefined, bodyReady && f.verdict === "show", !!f.anime || f.isError);
  useEffect(() => (shell.onTop ? whenIdle(preloadPlayerNow, 1200) : undefined), [shell.onTop]);

  const art = useMemo(() => (f.rawArt ? { ...f.rawArt, background: f.artBg } : undefined), [f.rawArt, f.artBg]);
  const coverFallbacksKey = f.coverFallbacks.join("\0");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const coverFallbacks = useMemo(() => f.coverFallbacks, [coverFallbacksKey]);
  const franchise = useMemo<Franchise | undefined>(
    () => (f.seasons ? { seasons: f.seasons, active: f.activeId, select: f.setActiveId, loading: f.seasonsLoading, order: f.found && f.walk?.order } : undefined),
    [f.seasons, f.activeId, f.setActiveId, f.seasonsLoading, f.found, f.walk?.order],
  );

  if (f.verdict === "hide") return <EmptyState>{LIMIT_NOTICE}</EmptyState>;
  if (f.isError && !f.shown) return <EmptyState>Couldn't load this anime from AniList. Try again in a minute.</EmptyState>;
  if (!f.shown || !art || f.verdict === "wait") return <ClassicDetailLoading shell={shell} className="detail anime-detail" />;

  const grouped = !!(f.franchiseParts && f.base);
  const heroCard = grouped ? f.base!.card : f.shown;

  return (
    <ClassicDetailShell
      shell={shell} className="detail anime-detail" dataAttrs={{ "data-anime": id }}
      extraStyle={{ "--cover": f.shown.coverImage.color ?? undefined } as CSSProperties}
      background={art.background} blurFallbacks={coverFallbacks}
      hero={
        <AnimeHero
          item={heroCard} facts={grouped ? undefined : f.base?.card} anime={grouped ? f.baseAnime : f.anime}
          logo={art.logo} logos={art.logos} logoPending={art.pending} background={art.background} fallbacks={coverFallbacks}
          name={f.title(heroCard.title)} onImdb={onImdb} onSheet={shell.onSheet} trailer={shell.trailer}
          franchise={grouped ? f.franchiseParts : undefined} pickInTabs={grouped ? undefined : !!franchise}
        />
      }
    >
      {bodyReady && f.loaded && <Body anime={f.loaded} franchise={franchise} switching={!f.anime} onSheet={shell.onSheet} episode={episode} />}
    </ClassicDetailShell>
  );
}

const Body = memo(function Body({ anime, franchise, switching, onSheet, episode }: { anime: Anime; franchise?: Franchise; switching: boolean; onSheet?: (open: boolean) => void; episode?: string }) {
  const isMovie = anime.format === "MOVIE";
  const hasRelated = anime.relations.edges.length > 0 || anime.recommendations.nodes.some((n) => !!n.mediaRecommendation);
  return (
    <div className="anime-body" data-switching={switching || undefined}>
      {!isMovie && <AnimeEpisodes key={anime.id} anime={anime} franchise={franchise} onSheet={onSheet} episode={episode} />}
      {isMovie && franchise && <section className="seasons"><SeasonTabs franchise={franchise} /><FilmCard key={anime.id} anime={anime} /></section>}
      <AnimeListPanels key={`list-${anime.id}`} anime={anime} />
      {(anime.characters.edges.length > 0 || anime.staff.edges.length > 0) && <AnimeCharacters anime={anime} />}
      <h2 className="t-title2 anime-section-title">Details</h2>
      <AnimeDetails anime={anime} />
      {hasRelated && <AnimeRelated anime={anime} franchise={franchise} />}
    </div>
  );
});
