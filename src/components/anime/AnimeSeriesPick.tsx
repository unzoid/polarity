import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { animeLinks, pickAnimeImdb, unpickAnime, type AnimeCard } from "../../lib/anime";
import { useListable } from "../../lib/catalog";
import { useT } from "../../lib/i18n";
import { keys, useSearch } from "../../lib/net";
import { Img } from "../Img";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "../ui/Popover";
import { SearchField } from "../ui/SearchField";

/**
 * Pick the series (or film) an anime plays from by hand (#189): when nothing
 * links it, or the title search linked the wrong one. Searches the catalogs
 * with the entry's name to start with; the pick is stored as the entry's link,
 * so it's the one it plays from from then on, on every device. With a link
 * stored, "Use Polarity's match" takes it back (#335).
 */
export function AnimeSeriesPick({ anime, isMovie, current, mal, kitsu }: { anime: AnimeCard; isMovie: boolean; current?: string; mal?: number; kitsu?: number }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState(anime.title.english || anime.title.romaji || "");
  const { data, isFetching, isError } = useSearch(open ? query : "");
  const qc = useQueryClient();
  const { data: links } = useQuery({ queryKey: keys.animeLinks, queryFn: animeLinks, staleTime: Infinity });
  const stored = links?.some((l) => l.anilist === anime.id);
  const found = useMemo(() => (isMovie ? data?.movies : data?.series)?.filter((m) => m.id.startsWith("tt")), [data, isMovie]);
  // Nothing to play and nothing to show (#337) isn't offered.
  const results = useListable(found) ?? [];

  const pick = (id: string, name: string) => {
    setOpen(false);
    void pickAnimeImdb(qc, { canonical: id, anilist: anime.id, mal, kitsu }, name);
  };
  const automatic = () => {
    setOpen(false);
    void unpickAnime(qc, anime.id);
  };

  const chooseLabel = isMovie ? t("anime.pick.chooseFilm") : t("anime.pick.chooseSeries");
  const triggerLabel = current ? (isMovie ? t("anime.pick.wrongFilm") : t("anime.pick.wrongSeries")) : chooseLabel;

  return (
    <PopoverRoot open={open} onOpenChange={setOpen}>
      <PopoverTrigger className="anime-pick-trigger">{triggerLabel}</PopoverTrigger>
      <PopoverPopup sideOffset={8} align="start" collisionPadding={12} className="playlist-menu anime-pick" aria-label={chooseLabel}>
        <p className="playlist-menu-title">{isMovie ? t("anime.pick.whichFilm") : t("anime.pick.whichSeries")}</p>
        {stored && (
          <button className="playlist-menu-item anime-pick-automatic" onClick={automatic}>
            {t("anime.pick.useMatch")}
          </button>
        )}
        <SearchField value={query} onChange={setQuery} label={isMovie ? t("anime.pick.searchFilmAria") : t("anime.pick.searchSeriesAria")} look="mini" autoFocus />
        <div className="playlist-menu-list anime-pick-list" aria-busy={isFetching || undefined}>
          {results.map((m) => (
            <button key={m.id} className="playlist-menu-item anime-pick-item" aria-current={m.id === current || undefined} onClick={() => pick(m.id, m.name)}>
              {m.poster || m.background ? (
                <Img src={m.poster ?? m.background} fallbacks={[m.background]} alt="" className="anime-pick-poster" />
              ) : (
                <span className="anime-pick-poster" />
              )}
              <span className="anime-pick-name">{m.name}</span>
              {m.releaseInfo && <span className="anime-pick-year tabular">{m.releaseInfo}</span>}
            </button>
          ))}
          {!isFetching && query.trim() && !results.length && (
            <p className="anime-pick-note t-caption">{isError ? t("anime.pick.searchError") : (isMovie ? t("anime.pick.noFilmFound") : t("anime.pick.noSeriesFound"))}</p>
          )}
        </div>
      </PopoverPopup>
    </PopoverRoot>
  );
}
