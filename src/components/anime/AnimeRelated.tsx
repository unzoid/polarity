import { useQueries, useQuery } from "@tanstack/react-query";
import type { CSSProperties } from "react";
import { animeLinks, aniZipQuery, entryAction, knowsNothing, needsEntryLinks, relatedRows, type Anime, type EntryAction, type RelatedCard } from "../../lib/anime";
import { useT } from "../../lib/i18n";
import { keys } from "../../lib/net";
import { usePref } from "../../lib/settings";
import { Row } from "../Row";
import { useAnimeRecommendations } from "../shared/title/titleModel";
import { AnimeCard } from "./AnimeCard";
import type { Franchise } from "./AnimeEpisodes";

/** Watch Order, Also in This Franchise, and AniList recommendations rows. */
export function AnimeRelated({ anime, franchise }: { anime: Anime; franchise?: Franchise }) {
  const t = useT();
  const { watchOrder, also } = relatedRows(anime, franchise);
  const actions = useEntryActions(also);
  const animeHideUnplayable = usePref("animeHideUnplayable");
  const rest = animeHideUnplayable ? also.filter((c) => actions.get(c.card.id)?.kind === "page") : also;
  const card = (c: RelatedCard) => <AnimeCard key={`${c.card.id}/${c.label}`} item={c.card} label={actions.get(c.card.id)?.kind === "youtube" ? `${c.label} · YouTube` : c.label} action={actions.get(c.card.id)} />;
  const watchOrderRow = watchOrder.length > 0 && <Row title={t("anime.related.watchOrder")}>{watchOrder.map(card)}</Row>;
  const franchiseRow = rest.length > 0 && <Row title={t("anime.franchise")}>{rest.map(card)}</Row>;
  const { recs } = useAnimeRecommendations(anime, franchise?.seasons.map((s) => s.card));

  return (
    <div className="rows anime-related">
      {watchOrderRow && franchiseRow ? (
        <div className="anime-franchise-grid">
          <div className="anime-franchise-col" style={{ "--cards": Math.min(2, watchOrder.length) } as CSSProperties}>{watchOrderRow}</div>
          <div className="anime-franchise-col" style={{ "--cards": Math.min(2, rest.length) } as CSSProperties}>{franchiseRow}</div>
        </div>
      ) : <>{watchOrderRow}{franchiseRow}</>}
      {recs.length > 0 && <Row title={t("anime.related.ifYouLiked")}>{recs.map((m) => <AnimeCard key={m.id} item={m} />)}</Row>}
    </div>
  );
}

function useEntryActions(cards: RelatedCard[]): Map<number, EntryAction> {
  const animeReadOn = usePref("animeReadOn");
  const asked = cards.filter((c) => needsEntryLinks(c.card));
  const zips = useQueries({ queries: asked.map((c) => aniZipQuery(c.card.id)) });
  const { data: links } = useQuery({ queryKey: keys.animeLinks, queryFn: animeLinks, staleTime: Infinity });
  const zip = new Map(asked.map((c, i) => [c.card.id, zips[i]]));
  return new Map(cards.map((c) => {
    const z = zip.get(c.card.id);
    const known = z?.isSuccess && links !== undefined;
    return [c.card.id, entryAction(c.card, animeReadOn, known ? { unknown: knowsNothing(z.data), linked: links.some((l) => l.anilist === c.card.id) } : undefined)];
  }));
}
