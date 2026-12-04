import { useQueries } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  type Anime,
  aniZipQuery,
  comesOut,
  distinctLabels,
  episodeMatcher,
  type FranchiseTabs,
  partDownloads,
  PENDING_EPISODE,
  playContext,
  regularEpisodes,
  rememberStill,
  shelfEpisodes,
  useAnimeTitle,
  useEpisodeFlags,
} from "../../lib/anime";
import { episodeEntry } from "../../lib/library";
import { setPrefs, useEpisodeLayout, usePref } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";
import type { PlayRequest } from "../../lib/playback";
import type { Video } from "../../lib/types";
import { BatchDownload } from "../BatchDownload";
import { cardMenu } from "../CardMenu";
import { Dropdown } from "../Dropdown";
import { Check, LayoutList, LayoutRow } from "../icons";
import { Segmented } from "../Segmented";
import { EpisodeShelf } from "../title/EpisodeShelf";
import { SeasonPicker } from "../title/SeasonPicker";
import { SourcePicker, useSourcePicker } from "../title/SourcePicker";
import { Button } from "../ui/Button";
import { EmptyState } from "../ui/EmptyState";
import { ExpandingSearch } from "../ui/ExpandingSearch";
import { Chip } from "../ui/Chip";
import { AnimeSeriesPick } from "./AnimeSeriesPick";
import { useAnimePlayback } from "./useAnimePlayback";

/** The franchise's seasons, which one is showing (lib/anime/relatedRows.ts), and how to show another. */
export interface Franchise extends FranchiseTabs {
  select: (id: number) => void;
}

const PAGE = 100;
/** Episodes the list layout shows before "Show all". */
const LIST_CAP = 12;
/** More pages than this: a dropdown instead of a row of tabs that runs off the bar. */
const RANGE_TABS = 4;
/** Shows longer than this get a search. */
const SEARCH_FROM = 40;

/**
 * An entry's episodes: the season tabs, the range pages or a search for long
 * shows, the filler switch and layout choice, then the shelf or list.
 */
export function AnimeEpisodes({
  anime,
  franchise,
  onSheet,
  episode,
}: {
  anime: Anime;
  franchise?: Franchise;
  onSheet?: (open: boolean) => void;
  episode?: string;
}) {
  const pb = useAnimePlayback(anime);
  const animeHideRecaps = usePref("animeHideRecaps");
  const animeSkipFiller = usePref("animeSkipFiller");
  const phone = useFormFactor().form === "phone";
  // A grouped page's series pick is the selected part's, under its tabs (#327).
  const pick = franchise && <PartPick anime={anime} pb={pb} />;
  const { data: flags } = useEpisodeFlags(pb.malId, [anime.title.english, anime.title.romaji]);
  const [layout, setLayout] = useEpisodeLayout();
  const sources = useSourcePicker(onSheet);
  useFranchiseStills(franchise ? franchise.seasons.map((s) => s.card.id) : [anime.id], pb.metaId, pb.meta?.videos);

  const hasFiller = !!flags && [...flags.values()].some((f) => f.filler);
  // What the shelf can show: episodes you can play, and the ones still to air.
  const list = useMemo(() => shelfEpisodes(pb.episodes, flags, animeHideRecaps), [pb.episodes, flags, animeHideRecaps]);
  const downloads = useMemo(() => partDownloads(list), [list]);

  useEffect(() => {
    if (flags && pb.metaId)
      playContext.filler(
        pb.metaId,
        pb.episodes.flatMap((e) => (e.video ? [e.video.id] : [])),
        pb.episodes.flatMap((e) => (e.video && flags.get(e.number)?.filler ? [e.video.id] : [])),
      );
  }, [flags, pb.episodes, pb.metaId]);

  // Long-running shows: pages of 100, opening on the one you're up to.
  const pages = Math.ceil(list.length / PAGE);
  const [page, setPage] = useState<number | null>(null);
  const upNextId = pb.next.kind !== "start" ? pb.next.ep?.video?.id : undefined;
  const upTo = Math.max(
    0,
    list.findIndex((v) => v.id === (pb.next.ep?.video?.id ?? "")),
  );
  const current = Math.min(pages - 1, page ?? Math.floor(upTo / PAGE));
  const pageList = pages > 1 ? list.slice(current * PAGE, current * PAGE + PAGE) : list;

  // A list of hundreds pushes the rest of the page out of reach: the list
  // layout shows a stretch from where you're up to, the rest one click away,
  // and long shows get a search by number or title.
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState(false);
  const q = query.trim().toLowerCase();
  const searchable = list.length > SEARCH_FROM;
  const found = q ? list.filter((v) => String(v.episode) === q || v.title?.toLowerCase().includes(q)) : undefined;
  const capped = layout === "list" && !expanded && !found && pageList.length > LIST_CAP;
  const from = capped ? Math.max(0, Math.min(pageList.length - LIST_CAP, pageList.findIndex((v) => v.id === pb.next.ep?.video?.id) - 1)) : 0;
  const visible = found ?? (capped ? pageList.slice(from, from + LIST_CAP) : pageList);
  // Paging or searching starts collapsed again.
  useEffect(() => setExpanded(false), [current, q]);

  // Nothing to play yet for a scheduled episode, nor before the entry is linked to an IMDb or Kitsu id.
  const request = (v: Video): PlayRequest | undefined =>
    v.id.startsWith(PENDING_EPISODE) || !pb.metaId
      ? undefined
      : {
          type: "series",
          metaId: pb.metaId,
          videoId: v.id,
          resumable: pb.byVideo.has(v.id),
          subtitle: `Episode ${v.episode}${v.title ? ` · ${v.title}` : ""}`,
        };

  const offered = useRef(false);
  useEffect(() => {
    if (!episode || offered.current || !pb.metaId) return;
    const linked = list.find((v) => v.id === episode);
    const req = linked ? request(linked) : undefined;
    if (!req) return;
    offered.current = true;
    sources.choose(req);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [episode, list, pb.metaId]);

  if (!list.length) {
    const coming = comesOut(anime);
    const empty = <EmptyState className="anime-no-episodes">{coming ? `${coming}.` : pb.loading || pb.metaLoading ? "Loading episodes…" : "No episodes to play yet."}</EmptyState>;
    // A season that hasn't started yet still sits among the others.
    return franchise ? (
      <section className="seasons">
        <SeasonTabs franchise={franchise} />
        {pick}
        {empty}
      </section>
    ) : (
      empty
    );
  }

  // Ranges, a match count, or the "Episodes" heading: what sits left of the tools.
  const picker = found ? (
    <h2 className="t-title2 anime-episode-count">
      {found.length} {found.length === 1 ? "match" : "matches"}
    </h2>
  ) : pages > RANGE_TABS ? (
    <Dropdown
      label="Episodes"
      value={String(current)}
      onChange={(v) => setPage(Number(v))}
      options={Array.from({ length: pages }, (_, i) => ({
        value: String(i),
        label: `Episodes ${list[i * PAGE]?.episode}–${list[Math.min(list.length, (i + 1) * PAGE) - 1]?.episode}`,
      }))}
    />
  ) : pages > 1 ? (
    <div className="anime-ranges" role="radiogroup" aria-label="Episodes">
      {Array.from({ length: pages }, (_, i) => (
        <button key={i} role="radio" className="anime-range tabular" aria-checked={i === current} onClick={() => setPage(i)}>
          {list[i * PAGE]?.episode}–{list[Math.min(list.length, (i + 1) * PAGE) - 1]?.episode}
        </button>
      ))}
    </div>
  ) : franchise ? null : (
    <h2 className="t-title2 anime-episode-count">Episodes</h2>
  );
  // Downloads keyed like progress: under the id the anime plays from, as each episode's own.
  const download = pb.meta && <BatchDownload item={pb.meta} videos={downloads} part={anime.id} />;
  // A phone's season dropdown has room beside it: Download Season goes there, by the season it downloads.
  const downloadBySeason = phone && !!franchise;
  const tools = (
    <div className="anime-episodes-tools">
      {hasFiller && (
        <Chip
          className="anime-filler-chip toggle-chip"
          pressed={animeSkipFiller}
          onClick={() => setPrefs({ animeSkipFiller: !animeSkipFiller })}
          title={animeSkipFiller ? "Filler episodes are hidden" : "Hide filler episodes"}
        >
          {/* ToggleChip's motion: the fill grows in, the check slides open in front of the label. */}
          <span className="toggle-chip-check" aria-hidden>
            <span>
              <Check size={16} />
            </span>
          </span>
          Skip Filler
        </Chip>
      )}
      {!downloadBySeason && download}
      {/* Beside the layout switch: it opens leftwards over the pills before it, never off the page's edge. */}
      {searchable && (
        <ExpandingSearch value={query} onChange={setQuery} label="Find an episode by number or title" placeholder="Episode number or title" />
      )}
      <Segmented
        label="Episode layout"
        value={layout}
        onChange={setLayout}
        options={[
          { id: "row", label: "Row", icon: <LayoutRow size={18} /> },
          { id: "list", label: "List", icon: <LayoutList size={18} /> },
        ]}
      />
    </div>
  );

  return (
    <section className="seasons">
      {/* The tabs on a row of their own and the toolbar under them, whatever the season holds, so switching
          tabs leaves the toolbar where it is (#426); the series pick under the toolbar, for the same reason. */}
      {franchise && <SeasonTabs franchise={franchise}>{downloadBySeason && download}</SeasonTabs>}
      <div className="seasons-bar anime-seasons-bar">
        <div className="seasons-picker">{picker}</div>
        {tools}
      </div>
      {pick}
      <EpisodeShelf
        // Downloads keyed like progress: under the id the anime plays from (test report 1, item 18).
        item={pb.meta}
        layout={layout}
        episodes={visible}
        progress={pb.byVideo}
        runtime={anime.duration ? `${anime.duration} min` : undefined}
        // No still anywhere (web shorts, often): the entry's banner, dimmed, rather than an empty card (#192).
        stillFallback={anime.bannerImage ?? anime.coverImage.extraLarge ?? undefined}
        upNextId={upNextId}
        onPlay={(v) => {
          const req = request(v);
          if (req) sources.play(req);
        }}
        onSources={(v) => {
          const req = request(v);
          if (req) sources.choose(req);
        }}
        menu={
          pb.meta
            ? (v) =>
                v.id.startsWith(PENDING_EPISODE)
                  ? { onContextMenu: () => {} }
                  : cardMenu(pb.meta!, episodeEntry(pb.meta!, v, pb.byVideo.get(v.id)), { episode: true })
            : undefined
        }
      />
      {found && !found.length && <EmptyState>No episode matches “{query.trim()}”.</EmptyState>}
      {capped && (
        <Button variant="glass" className="anime-show-all" onClick={() => setExpanded(true)}>
          Show all {pageList.length} episodes
        </Button>
      )}
      <SourcePicker picker={sources} />
    </section>
  );
}

/**
 * "Wrong series?" or "Choose the series" for the selected part of a grouped page (#327), under its season
 * tabs: a franchise's parts can play from different series, so it isn't in the page's top, which is the
 * whole franchise's. Nothing while the part's link is being found, or when it came from the id lists.
 */
export function PartPick({ anime, pb }: { anime: Anime; pb: Pick<ReturnType<typeof useAnimePlayback>, "pickable" | "isMovie" | "metaId" | "malId" | "kitsu"> }) {
  if (!pb.pickable) return null;
  return (
    <p className="anime-unavailable anime-part-pick t-caption">
      <AnimeSeriesPick anime={anime} isMovie={pb.isMovie} current={pb.metaId} mal={pb.malId} kitsu={pb.kitsu} />
    </p>
  );
}

/**
 * The franchise's seasons (and films) as tabs, like a show's, on a row of
 * their own so long names (Paleblade's arcs) all show. Switching swaps the
 * page's season in place.
 */
export function SeasonTabs({ franchise: { seasons, active, select, loading }, children }: { franchise: Franchise; children?: ReactNode }) {
  const title = useAnimeTitle();
  const labels = distinctLabels(
    seasons.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]),
    seasons.map((s) => s.label),
  );
  return (
    <div className="seasons-tabs">
      <SeasonPicker value={active} onChange={select} options={seasons.map((s, i) => ({ id: s.card.id, label: labels[i] }))} />
      {children}
      {loading && (
        <span className="seasons-loading t-callout" role="status">
          Loading seasons…
        </span>
      )}
    </div>
  );
}

/**
 * Stills for every season's episodes, for the player's episode list
 * (lib/anime/stills.ts): the metadata addon's are missing past season one
 * for most anime. Entries ani.zip links to this same IMDb show match as their
 * episodes do; the others (a part IMDb lists as a show of its own, like
 * Hundred-Night Ash War next to Paleblade) are lined up by air date, since by
 * number Paleblade's first episode would take Hundred-Night Ash War's still.
 */
function useFranchiseStills(ids: number[], metaId: string | undefined, videos: Video[] | undefined) {
  const imdb = metaId?.startsWith("tt") ? metaId : undefined;
  const zips = useQueries({ queries: ids.map((id) => ({ ...aniZipQuery(id), enabled: !!imdb })) });
  const loaded = zips.map((z) => z.dataUpdatedAt).join();
  useEffect(() => {
    if (!imdb || !videos?.length) return;
    for (const { data: zip } of zips) {
      if (!zip) continue;
      const match = episodeMatcher(zip, videos, imdb);
      for (const e of regularEpisodes(zip)) {
        const v = e.image ? match(e) : undefined;
        if (v) rememberStill(v.id, e.image!);
      }
    }
    // `loaded` stands in for `zips`, a new array every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, imdb, videos]);
}
