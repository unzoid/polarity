import { useQueries } from "@tanstack/react-query";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  aniZipQuery, distinctLabels, episodeMatcher, partDownloads, PENDING_EPISODE,
  regularEpisodes, rememberStill, useAnimeTitle, type Anime, type FranchiseTabs,
} from "../../lib/anime";
import { useLocale, useT } from "../../lib/i18n";
import { episodeEntry } from "../../lib/library";
import { setPrefs, useEpisodeLayout } from "../../lib/settings";
import type { Video } from "../../lib/types";
import { useFormFactor } from "../../lib/ui";
import { BatchDownload } from "../BatchDownload";
import { cardMenu } from "../CardMenu";
import { Dropdown } from "../Dropdown";
import { Check, LayoutList, LayoutRow } from "../icons";
import { Segmented } from "../Segmented";
import { animeComesOutText } from "../shared/browseAnime";
import { ANIME_EPISODE_PAGE, useAnimeEpisodesCore } from "../shared/title/titleModel";
import { EpisodeShelf } from "../title/EpisodeShelf";
import { SeasonPicker } from "../title/SeasonPicker";
import { SourcePicker, useSourcePicker } from "../title/SourcePicker";
import { Button } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { EmptyState } from "../ui/EmptyState";
import { ExpandingSearch } from "../ui/ExpandingSearch";
import { AnimeSeriesPick } from "./AnimeSeriesPick";
import { useAnimePlayback } from "./useAnimePlayback";

export interface Franchise extends FranchiseTabs { select: (id: number) => void; }

const LIST_CAP = 12, RANGE_TABS = 4, SEARCH_FROM = 40;

/** An anime entry's episodes shelf/list with season tabs, range pages, filler toggle, and search. */
export function AnimeEpisodes({ anime, franchise, onSheet, episode }: { anime: Anime; franchise?: Franchise; onSheet?: (open: boolean) => void; episode?: string }) {
  const t = useT();
  const { locale } = useLocale();
  const pb = useAnimePlayback(anime), phone = useFormFactor().form === "phone";
  const pick = franchise && <PartPick anime={anime} pb={pb} />;
  const [layout, setLayout] = useEpisodeLayout(), sources = useSourcePicker(onSheet);
  useFranchiseStills(franchise ? franchise.seasons.map((s) => s.card.id) : [anime.id], pb.metaId, pb.meta?.videos);

  const core = useAnimeEpisodesCore(anime, pb, episode, sources.choose);
  const downloads = useMemo(() => partDownloads(core.list), [core.list]);
  const pageList = core.pages > 1 ? core.list.slice(core.currentPage * ANIME_EPISODE_PAGE, core.currentPage * ANIME_EPISODE_PAGE + ANIME_EPISODE_PAGE) : core.list;
  const [query, setQuery] = useState(""), [expanded, setExpanded] = useState(false);
  const q = query.trim().toLowerCase();
  const found = q ? core.list.filter((v) => String(v.episode) === q || v.title?.toLowerCase().includes(q)) : undefined;
  const capped = layout === "list" && !expanded && !found && pageList.length > LIST_CAP;
  const from = capped ? Math.max(0, Math.min(pageList.length - LIST_CAP, pageList.findIndex((v) => v.id === pb.next.ep?.video?.id) - 1)) : 0;
  const visible = found ?? (capped ? pageList.slice(from, from + LIST_CAP) : pageList);
  useEffect(() => setExpanded(false), [core.currentPage, q]);

  if (!core.list.length) {
    const coming = animeComesOutText(anime, t, locale);
    const empty = <EmptyState className="anime-no-episodes">{coming ?? (pb.loading || pb.metaLoading ? t("anime.episodes.loading") : t("anime.episodes.noneYet"))}</EmptyState>;
    return franchise ? <section className="seasons"><SeasonTabs franchise={franchise} />{pick}{empty}</section> : empty;
  }

  const picker = found ? (
    <h2 className="t-title2 anime-episode-count">{t("anime.episodes.matchCount", { count: found.length })}</h2>
  ) : core.pages > RANGE_TABS ? (
    <Dropdown label={t("detail.episodes")} value={String(core.currentPage)} onChange={(v) => core.setPage(Number(v))} options={core.rangeOptions.map((o) => ({ value: String(o.id), label: o.label }))} />
  ) : core.pages > 1 ? (
    <div className="anime-ranges" role="radiogroup" aria-label={t("detail.episodes")}>
      {Array.from({ length: core.pages }, (_, i) => (
        <button key={i} role="radio" className="anime-range tabular" aria-checked={i === core.currentPage} onClick={() => core.setPage(i)}>
          {core.list[i * ANIME_EPISODE_PAGE]?.episode}–{core.list[Math.min(core.list.length, (i + 1) * ANIME_EPISODE_PAGE) - 1]?.episode}
        </button>
      ))}
    </div>
  ) : franchise ? null : <h2 className="t-title2 anime-episode-count">{t("detail.episodes")}</h2>;

  const download = pb.meta && <BatchDownload item={pb.meta} videos={downloads} part={anime.id} />;
  const downloadBySeason = phone && !!franchise;
  return (
    <section className="seasons">
      {franchise && <SeasonTabs franchise={franchise}>{downloadBySeason && download}</SeasonTabs>}
      <div className="seasons-bar anime-seasons-bar">
        <div className="seasons-picker">{picker}</div>
        <div className="anime-episodes-tools">
          {core.hasFiller && (
            <Chip className="anime-filler-chip toggle-chip" pressed={core.prefs.animeSkipFiller} onClick={() => setPrefs({ animeSkipFiller: !core.prefs.animeSkipFiller })} title={core.prefs.animeSkipFiller ? t("anime.episodes.fillerHiddenTip") : t("anime.episodes.hideFillerTip")}>
              <span className="toggle-chip-check" aria-hidden><span><Check size={16} /></span></span>{t("anime.episodes.skipFiller")}
            </Chip>
          )}
          {!downloadBySeason && download}
          {core.list.length > SEARCH_FROM && <ExpandingSearch value={query} onChange={setQuery} label={t("anime.episodes.findAria")} placeholder={t("anime.episodes.findPlaceholder")} />}
          <Segmented label={t("anime.episodes.layoutAria")} value={layout} onChange={setLayout} options={[{ id: "row", label: t("anime.episodes.layoutRow"), icon: <LayoutRow size={18} /> }, { id: "list", label: t("anime.episodes.layoutList"), icon: <LayoutList size={18} /> }]} />
        </div>
      </div>
      {pick}
      <EpisodeShelf
        item={pb.meta} layout={layout} episodes={visible} progress={pb.byVideo}
        runtime={anime.duration ? t("media.runtimeMinutes", { minutes: anime.duration }) : undefined}
        stillFallback={anime.bannerImage ?? anime.coverImage.extraLarge ?? undefined} upNextId={core.upNextId}
        onPlay={(v) => { const req = core.request(v); if (req) sources.play(req); }}
        onSources={(v) => { const req = core.request(v); if (req) sources.choose(req); }}
        menu={pb.meta ? (v) => (v.id.startsWith(PENDING_EPISODE) ? { onContextMenu: () => {} } : cardMenu(pb.meta!, episodeEntry(pb.meta!, v, pb.byVideo.get(v.id)), { episode: true })) : undefined}
      />
      {found && !found.length && <EmptyState>{t("anime.episodes.noMatch", { query: query.trim() })}</EmptyState>}
      {capped && <Button variant="glass" className="anime-show-all" onClick={() => setExpanded(true)}>{t("anime.episodes.showAll", { count: pageList.length })}</Button>}
      <SourcePicker picker={sources} />
    </section>
  );
}

export const PartPick = ({ anime, pb }: { anime: Anime; pb: Pick<ReturnType<typeof useAnimePlayback>, "pickable" | "isMovie" | "metaId" | "malId" | "kitsu"> }) =>
  pb.pickable ? <p className="anime-unavailable anime-part-pick t-caption"><AnimeSeriesPick anime={anime} isMovie={pb.isMovie} current={pb.metaId} mal={pb.malId} kitsu={pb.kitsu} /></p> : null;

export function SeasonTabs({ franchise: { seasons, active, select, loading }, children }: { franchise: Franchise; children?: ReactNode }) {
  const t = useT();
  const title = useAnimeTitle();
  const labels = distinctLabels(seasons.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]), seasons.map((s) => s.label));
  return (
    <div className="seasons-tabs">
      <SeasonPicker value={active} onChange={select} options={seasons.map((s, i) => ({ id: s.card.id, label: labels[i] }))} />
      {children}
      {loading && <span className="seasons-loading t-callout" role="status">{t("anime.episodes.loadingSeasons")}</span>}
    </div>
  );
}

function useFranchiseStills(ids: number[], metaId: string | undefined, videos: Video[] | undefined) {
  const imdb = metaId?.startsWith("tt") ? metaId : undefined;
  const zips = useQueries({ queries: ids.map((id) => ({ ...aniZipQuery(id), enabled: !!imdb })) });
  const loaded = zips.map((z) => z.dataUpdatedAt).join();
  useEffect(() => {
    if (!imdb || !videos?.length) return;
    for (const { data: zip } of zips) {
      if (!zip) continue;
      const match = episodeMatcher(zip, videos, imdb);
      for (const e of regularEpisodes(zip)) { const v = e.image ? match(e) : undefined; if (v) rememberStill(v.id, e.image!); }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loaded, imdb, videos]);
}
