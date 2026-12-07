import { useQueryClient } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef } from "react";
import {
  type AnimeCard as Media,
  aniZipQuery,
  cardFacts,
  countdown,
  entryAction,
  type EntryAction,
  prefetchAnime,
  FORMAT_LABEL,
  reprioritiseAniList,
  rowPriority,
  isMature,
  landscapeArt,
  posterArt,
  untilAiring,
  useAnimePageArt,
  useAnimeScore,
  useAnimeTitle,
  useLinkedImdb,
} from "../../lib/anime";
import { usePref } from "../../lib/settings";
import { useMatureContent } from "../../lib/catalog";
import { useNavigation } from "../../lib/router";
import { claimCardMenuToken, isCardMenuTokenCurrent, menuPoint, openCardMenu } from "../CardMenu";
import { api } from "../../lib/api";
import { useCardIntent, useViewportPlace } from "../../lib/ui";
import { ArtTitle, Card } from "../title/Card";
import { Star, Warning } from "../icons";
import { openTrailer } from "../Trailer";

/**
 * Settings → Browsing → Mature content, "blur": the art behind dark frosted
 * glass with a warning and "18+". A warning, not a no-entry sign: the card
 * still opens.
 */
function MatureCover() {
  return (
    <span className="card-mature" title="Mature content" aria-label="Mature content">
      <Warning size={24} />
      <span className="card-mature-label">18+</span>
    </span>
  );
}

/** How long the pointer or focus rests on a card before its page is fetched. */
const INTENT_DELAY = 150;

/** Click and right-click for an anime: its page, and the shared title menu. */
export function useAnimeHandlers() {
  const { navigate } = useNavigation();
  const qc = useQueryClient();
  const aliveRef = useRef(true);
  useEffect(() => {
    aliveRef.current = true;
    return () => { aliveRef.current = false; };
  }, []);
  return (item: Media) => ({
    onClick: () => navigate({ name: "anime-detail", id: item.id, preview: item }),
    // The menu works on the id the show plays from (what the library, playlists and watch history key on):
    // the IMDb title ani.zip links it to, else its Kitsu id, as the anime page does. With neither (an
    // upcoming show, often), or no answer from ani.zip, it still opens, with only "Go to Show".
    onContextMenu: (e: React.MouseEvent<HTMLElement>) => {
      e.preventDefault();
      const token = claimCardMenuToken();
      const at = menuPoint(e);
      const page = () => navigate({ name: "anime-detail", id: item.id, preview: item });
      void qc
        .fetchQuery({ ...aniZipQuery(item.id), staleTime: 30 * 60_000 })
        .catch(() => null)
        .then((zip) => {
          if (!aliveRef.current || !isCardMenuTokenCurrent(token)) return;
          const kitsu = zip?.mappings?.kitsu_id;
          const id = zip?.mappings?.imdb_id ?? (kitsu ? `kitsu:${kitsu}` : undefined);
          const name = item.title.english ?? item.title.romaji ?? item.title.native ?? "";
          const poster = item.coverImage.extraLarge ?? item.coverImage.large ?? undefined;
          const type = item.format === "MOVIE" ? "movie" : "series";
          openCardMenu({ id: id ?? `anilist:${item.id}`, type, name, poster }, at, page, { linked: !!id });
        });
    },
  });
}

/** Opens an anime's page, warming its data once the pointer rests on the card. */
export function useOpenAnime(item: Media) {
  const qc = useQueryClient();
  const intent = useCardIntent(
    () => void prefetchAnime(qc, item.id),
    INTENT_DELAY,
  );
  return { ...useAnimeHandlers()(item), ...intent };
}

/**
 * An anime's poster: the cover with its own key colour behind it while it
 * loads and, as Settings → Anime has them, the AniList score and when the next
 * episode lands. `label` replaces the caption's facts (a relation type,
 * "Episode 5 · 18:30"). `action` is what a click does instead of opening its
 * page (lib/anime/franchiseEntry.ts); a manga or novel always opens on the
 * site Settings → Anime picks.
 */
export const AnimeCard = memo(function AnimeCard({
  item,
  label,
  action: given,
}: {
  item: Media;
  label?: string;
  action?: EntryAction;
}) {
  const title = useAnimeTitle()(item.title);
  const open = useOpenAnime(item);
  const showCountdown = usePref("animeCardCountdown");
  const showScores = usePref("animeCardScores");
  const readOn = usePref("animeReadOn");
  const separate = usePref("animeSeparateEntries");
  const matureContent = useMatureContent();
  const next = showCountdown ? item.nextAiringEpisode : undefined;
  const score = useAnimeScore()(showScores ? item.averageScore : undefined);
  // A manga or novel in a franchise has no page here: it opens on the chosen site (AniList when MyAnimeList
  // doesn't list it), badged so it doesn't pass for a show; so does an entry Polarity can't play (#192).
  const isAnime = item.type !== "MANGA";
  const action: EntryAction = given ?? (isAnime ? { kind: "page" } : entryAction(item, readOn));
  // The linked IMDb title's poster first, so every season of a show looks alike (#27), unless seasons are
  // separate shows (#194): then the entry's own cover. Nothing until the links answer.
  const imdb = useLinkedImdb(isAnime ? item.id : 0);
  const cover = item.coverImage.extraLarge ?? item.coverImage.large;
  const [art, ...artFallbacks] = useMemo(
    () => (!isAnime ? (cover ? [cover] : []) : imdb === undefined ? [] : posterArt({ imdb, cover, separate })),
    [isAnime, cover, imdb, separate],
  );
  const coverColor = item.coverImage.color ?? undefined;
  const cardStyle = useMemo(
    () => (coverColor ? ({ "--cover": coverColor } as React.CSSProperties) : undefined),
    [coverColor],
  );
  if (matureContent === "hide" && isMature(item)) return null;
  const click =
    action.kind === "site"
      ? { onClick: () => void api.openExternal(action.url), hint: `Open on ${action.site}` }
      : action.kind === "youtube"
        ? { onClick: () => openTrailer({ name: title, ytId: action.ytId, ytFirst: true, ytFrom: "AniList" }), hint: "Play on YouTube" }
        : open;

  return (
    <Card
      shape="poster"
      className="anime-card"
      frameClass="anime-card-frame"
      art={art}
      artFallbacks={artFallbacks}
      title={title}
      // On air: when the next episode lands, in place of the usual facts.
      detail={
        label ??
        (next
          ? [item.format && FORMAT_LABEL[item.format], `Ep ${next.episode} in ${countdown(untilAiring(next.airingAt))}`].filter(Boolean).join(" · ")
          : cardFacts(item))
      }
      {...click}
      style={cardStyle}
    >
      {matureContent === "blur" && isMature(item) && <MatureCover />}
      {action.kind !== "page" && <span className="card-kind-badge">{action.badge}</span>}
      {score && (
        <span className="card-score card-score-art anime-card-score tabular" title="AniList score">
          <Star size={11} />
          {score}
        </span>
      )}
    </Card>
  );
});

/**
 * The widescreen card, for the shelves the Anime tab draws that way: the backdrop and logo of the page it opens
 * (#336), the franchise's with seasons grouped, else the entry's own page's, with the name where there's no logo.
 */
export const AnimeLandscapeCard = memo(function AnimeLandscapeCard({ item, label }: { item: Media; label?: string }) {
  const title = useAnimeTitle()(item.title);
  const open = useOpenAnime(item);
  const separate = usePref("animeSeparateEntries");
  const matureContent = useMatureContent();
  // Worked out once the card comes near the screen (a page's worth of AniList requests per card), the ones on
  // screen first; nothing until it's known, so the picture doesn't change once drawn.
  const [ref, near, place] = useViewportPlace<HTMLElement>(reprioritiseAniList);
  const priority = useCallback(() => rowPriority(place.current), [place]);
  const page = useAnimePageArt(item, near, priority);
  // Where AniList couldn't be asked: the card's own wide art (re-test N5, #194), once the links answer.
  const imdb = useLinkedImdb(page === null ? item.id : 0);
  const [art, ...artFallbacks] = useMemo(() => {
    const own = [item.bannerImage, item.coverImage.extraLarge];
    return page === null
      ? imdb === undefined
        ? []
        : landscapeArt({ imdb, bannerImage: item.bannerImage, cover: item.coverImage.extraLarge, separate })
      : page
        ? [page.background, ...own].filter((u, i, all): u is string => !!u && all.indexOf(u) === i)
        : [];
  }, [page, imdb, item.bannerImage, item.coverImage.extraLarge, separate]);
  const coverColor = item.coverImage.color ?? undefined;
  const cardStyle = useMemo(
    () => (coverColor ? ({ "--cover": coverColor } as React.CSSProperties) : undefined),
    [coverColor],
  );
  if (matureContent === "hide" && isMature(item)) return null;
  return (
    <Card
      ref={ref}
      shape="landscape"
      className="anime-card"
      frameClass="anime-card-frame"
      art={art}
      artFallbacks={artFallbacks}
      title={title}
      detail={label ?? cardFacts(item)}
      {...open}
      style={cardStyle}
    >
      {page !== undefined && <ArtTitle name={title} logo={page?.logo} logos={page?.logos} decorative />}
      {matureContent === "blur" && isMature(item) && <MatureCover />}
    </Card>
  );
});
