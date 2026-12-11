import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type ReactNode, type RefObject } from "react";
import { useBackdropTrailer } from "../components/BackdropTrailer";
import { Check, Edit, Episodes, Grid, Hidden, Info, More, Play, PlaylistIcon, Plus, Reset, Sources, Star, Trailer, Volume, VolumeMuted } from "../components/icons";
import { NO_VIDEOS, WINDOW_FIRST, WINDOW_WHOLE, useMetaSeasonState, useWindowRange } from "../components/shared/title/titleModel";
import { Still } from "../components/StillPlaceholder";
import { StreamList } from "../components/StreamList";
import { ProgressBar } from "../components/title/Card";
import { NameList } from "../components/title/NameList";
import { usePlaylistChecklist } from "../components/title/PlaylistChecklist";
import { AgeRatingBadge, FormatBadges, ScoreRow, TitleDetails } from "../components/title/TitleDetails";
import { TitleHeading } from "../components/title/TitleHeading";
import { EmptyState } from "../components/ui/EmptyState";
import { Skeleton } from "../components/ui/Skeleton";
import { animeEntries, entryMeta, pickTitle, stillFor } from "../lib/anime";
import { limitNotice, useBrowseVisible, useTitleVerdict } from "../lib/catalog";
import { airLabel, episodeCode, formatRemaining, formatRuntime, isReleased, shortRuntime } from "../lib/format";
import { useLocale, useT } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { episodeState, hideTitle, renamePlaylist, unhideTitle, useIsHidden, usePlaylists, watchedFraction } from "../lib/library";
import { loadCoordinator, prefetchStreams, TIER, useCollection, useLibrary, useMeta, useProgress, useRatings, useRecommend, useToggleLibrary } from "../lib/net";
import { usePlayTarget, useTitlePlayback } from "../lib/playback";
import { usePrefs } from "../lib/settings";
import type { ContentType, Meta, MetaPreview, RankedStream, Video } from "../lib/types";
import { useArtGate, usePresence } from "../lib/ui";
import { glideScroll, glideTarget } from "./follow";
import { PanelLeaving, useBack, useFocusTrap, usePageActive } from "./shell";
import { playSound } from "./sounds";
import { reveal } from "./spatial";
import { TvAnimeDetails } from "./TvAnimeDetails";
import { TvEpisodeOrders } from "./TvEpisodeOrders";
import { TvExtrasPanel } from "./TvExtras";
import { TvKeyboard } from "./TvKeyboard";
import { TvOverviewMore, TvRatingsPanel, TvTextPanel, useHasEpisodeRatings } from "./TvMore";
import { TvCard, TvRail, TvSkeletonRail } from "./TvRails";
import { Facts, TvBackdrop, titleFacts } from "./TvStage";

type Panel =
  | { kind: "episodes" | "details" | "similar" | "extras" | "playlists" | "ratings" }
  | { kind: "sources"; videoId: string; subtitle: string } | { kind: "text"; heading: string; sub?: string; text: string }
  | { kind: "options"; anchor: HTMLElement | null; items: OptionItem[] } | { kind: "name"; playlistId?: string };
interface OptionItem { label: string; icon: ReactNode; onPick: () => void; disabled?: boolean; }
interface PanelEntry { id: number; panel: Panel; open: boolean; }

let panelSeq = 0;
const episodeLine = (v: Video) => `${episodeCode(v.season, v.episode)} · ${v.title}`;
const TvTitleFacts = ({ item, runtime, videoId }: { item: MetaPreview; runtime?: string; videoId?: string }) => (
  <Facts facts={[...titleFacts(item, [formatRuntime(runtime)]), ...(item.certification ? [<AgeRatingBadge key="rated" certification={item.certification} />] : [])]}>
    <FormatBadges type={item.type} videoId={videoId} />
  </Facts>
);

function TvDialogShell({ className, label, heading, sub, children }: { className?: string; label: string; heading: string; sub: string; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  return (
    <div className={className ? `tv-panel tv-sources ${className}` : "tv-panel tv-sources"} ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label={label}>
      <header className="tv-sources-head"><h2 className="tv-heading">{heading}</h2><p className="tv-sources-sub">{sub}</p></header>
      {children}
    </div>
  );
}

/** A title, TV-style: art across the screen, logo/facts/actions on the left, full-screen panels stacked on top. */
export function TvDetail({ type, id, preview, entry, season, episode }: { type: ContentType; id: string; preview?: MetaPreview; entry?: number; season?: number; episode?: string }) {
  const t = useT();
  const { data: loaded, isError } = useMeta(type, id), { animeSeparateEntries, animeTitles } = usePrefs();
  const meta = useMemo(() => {
    const record = loaded && entry !== undefined && animeSeparateEntries ? animeEntries.entry(id, entry) : undefined;
    return record && loaded ? entryMeta(loaded, record, pickTitle(record.title, animeTitles) || loaded.name) : loaded;
  }, [loaded, entry, animeSeparateEntries, animeTitles, id]);
  const verdict = useTitleVerdict(loaded ?? preview, !!loaded || isError);
  const shown: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;
  const target = usePlayTarget(shown ?? { id, type, name: "" }, verdict === "show" ? meta : undefined);
  const hidden = useIsHidden(id), active = usePageActive(), [panels, setPanels] = useState<PanelEntry[]>([]);
  const closeLast = (ps: PanelEntry[]) => { const last = ps.findLastIndex((e) => e.open); return last < 0 ? ps : ps.map((e, i) => (i === last ? { ...e, open: false } : e)); };
  const push = (panel: Panel) => setPanels((ps) => [...ps, { id: ++panelSeq, panel, open: true }]);
  const pop = () => setPanels(closeLast);
  const swap = (panel: Panel) => setPanels((ps) => [...closeLast(ps), { id: ++panelSeq, panel, open: true }]);
  const openCount = panels.reduce((n, e) => n + (e.open ? 1 : 0), 0), topOpenId = panels.findLast((e) => e.open)?.id;
  useBack(active && openCount > 0, pop);

  const trailer = useBackdropTrailer(id, { active: active && openCount === 0 && verdict === "show" });
  const gate = useArtGate(shown?.background);
  const playback = useTitlePlayback((req) => push({ kind: "sources", videoId: req.videoId, subtitle: req.subtitle ?? "" }), () => setPanels((ps) => ps.filter((e) => e.panel.kind !== "sources")));
  const play = (videoId: string, subtitle: string, opts: { stream?: RankedStream; resumable?: boolean } = {}) => playback({ type, metaId: id, videoId, subtitle, resumable: opts.resumable }, opts.stream);

  if (verdict === "hide") return <div className="tv-note"><EmptyState variant="tv">{limitNotice(t)}</EmptyState></div>;
  if (!shown) return isError ? <div className="tv-note"><EmptyState variant="tv">{t("detail.loadFailed")}</EmptyState></div> : <div className="tv-detail" />;

  return (
    <div className="tv-detail" data-trailer={trailer.visible}>
      <TvBackdrop src={shown.background} className="tv-detail-art">{trailer.node}</TvBackdrop>
      <div className="tv-detail-body" {...gate}>
        <TitleHeading name={shown.name} logo={shown.logo} logos={shown.logos} backdrop={shown.background} look="tv-detail" pending={!meta && !isError} />
        <TvTitleFacts item={shown} runtime={meta?.runtime} videoId={target.videoId} />
        {shown.description && <p className="tv-detail-description">{shown.description}</p>}
        {(meta?.cast?.length || meta?.director?.length) ? (
          <dl className="tv-credits">
            {meta.cast?.length ? <div><dt>{t("detail.starring")}</dt><dd><NameList names={meta.cast.slice(0, 3)} /></dd></div> : null}
            {meta.director?.length ? <div><dt>{meta.type === "series" ? t("detail.createdBy") : t("detail.director")}</dt><dd><NameList names={meta.director.slice(0, 2)} /></dd></div> : null}
          </dl>
        ) : null}
        {hidden && <p className="tv-detail-hidden">{t("detail.hiddenNote")}</p>}
        {type === "movie" || meta ? <Actions item={shown} meta={meta} target={target} trailer={trailer} play={play} push={push} pop={pop} swap={swap} /> : <div className="tv-actions" aria-hidden><Skeleton as="span" className="tv-pill tv-pill-skeleton" /></div>}
      </div>

      {panels.map((e) => {
        const p = e.panel;
        const body =
          p.kind === "episodes" && meta ? <EpisodesPanel meta={meta} initialSeason={season} episode={episode} onPlay={(v, r) => play(v.id, episodeLine(v), { resumable: r })} onSources={(v) => push({ kind: "sources", videoId: v.id, subtitle: episodeLine(v) })} onMore={(v) => push({ kind: "text", heading: v.title || t("media.episodeNumber", { episode: v.episode }), sub: `${meta.name} · ${episodeCode(v.season, v.episode)}`, text: v.overview ?? "" })} />
          : p.kind === "text" ? <TvTextPanel heading={p.heading} sub={p.sub} text={p.text} />
          : p.kind === "ratings" && meta ? <TvRatingsPanel title={meta.name} videos={meta.videos} onOpen={(v) => push({ kind: "sources", videoId: v.id, subtitle: episodeLine(v) })} />
          : p.kind === "options" ? <OptionsMenu item={shown} anchor={p.anchor} items={p.items} />
          : p.kind === "details" && meta ? <DetailsPanel meta={meta} />
          : p.kind === "similar" && meta ? <SimilarPanel meta={meta} />
          : p.kind === "extras" && meta ? <TvExtrasPanel meta={meta} />
          : p.kind === "playlists" ? <PlaylistsPanel item={shown} onRename={(playlistId) => push({ kind: "name", playlistId })} onNew={() => push({ kind: "name" })} />
          : p.kind === "name" ? <NamePanel item={shown} playlistId={p.playlistId} active={active && e.open && e.id === topOpenId} onDone={pop} />
          : p.kind === "sources" ? <TvDialogShell label={t("player.sources")} heading={t("detail.chooseASource")} sub={p.subtitle}><div className="tv-scroll tv-sources-list" data-nav-scroll="center"><StreamList type={type} metaId={id} videoId={p.videoId} onPick={(s) => play(p.videoId, p.subtitle, { stream: s })} tv /></div></TvDialogShell>
          : null;
        return body && <PresentPanel key={e.id} open={e.open} onGone={() => setPanels((ps) => ps.filter((x) => x.id !== e.id))}>{body}</PresentPanel>;
      })}
    </div>
  );
}

function PresentPanel({ open, onGone, children }: { open: boolean; onGone: () => void; children: ReactNode }) {
  const { shown, leaving } = usePresence(open ? true : null, 160), goneRef = useRef(onGone);
  goneRef.current = onGone;
  useEffect(() => { if (!open && !shown) goneRef.current(); }, [open, shown]);
  return shown ? <PanelLeaving.Provider value={leaving}><div className="tv-panel-slot" data-leaving={leaving || undefined} inert={leaving || undefined}>{children}</div></PanelLeaving.Provider> : null;
}

function Actions({ item, meta, target, trailer, play, push, pop, swap }: {
  item: MetaPreview; meta?: Meta; target: ReturnType<typeof usePlayTarget>; trailer: { visible: boolean; muted: boolean; toggleMute: () => void };
  play: (videoId: string, subtitle: string, opts?: { resumable?: boolean }) => void; push: (p: Panel) => void; pop: () => void; swap: (p: Panel) => void;
}) {
  const t = useT();
  const { next, videoId, resumeAt, label } = target, inLibrary = useLibrary().data?.some((l) => l.id === item.id);
  const { isPending: progressPending } = useProgress(item.id);
  const toggle = useToggleLibrary(), inPlaylist = usePlaylistChecklist(item).inAny, hidden = useIsHidden(item.id);
  const subtitle = item.type === "series" && next?.video ? episodeLine(next.video) : item.name;
  useEffect(() => {
    if (!videoId || progressPending || loadCoordinator.shouldShed(TIER.bestEffort)) return;
    void prefetchStreams(item.type, videoId).catch(() => {});
  }, [item.type, videoId, progressPending]);
  const ratings = useHasEpisodeRatings(meta?.videos ?? NO_VIDEOS), moreRef = useRef<HTMLButtonElement>(null);
  const then = (fn: () => void) => () => { pop(); fn(); };
  const options: OptionItem[] = [
    ...(meta ? [{ label: t("detail.moreLikeThis"), icon: <Grid size={24} />, onPick: () => swap({ kind: "similar" }) }] : []),
    ...(item.type === "series" && ratings ? [{ label: t("detail.ratings.title"), icon: <Star size={24} />, onPick: () => swap({ kind: "ratings" }) }] : []),
    ...(meta?.extras?.length ? [{ label: t("detail.trailersAndExtras"), icon: <Trailer size={24} />, onPick: () => swap({ kind: "extras" }) }] : []),
    { label: inPlaylist ? t("browse.menu.editPlaylists") : t("browse.menu.addToPlaylist"), icon: inPlaylist ? <Check size={24} /> : <PlaylistIcon size={24} />, onPick: () => swap({ kind: "playlists" }) },
    ...(trailer.visible ? [{ label: trailer.muted ? t("detail.turnTrailerSoundOn") : t("detail.turnTrailerSoundOff"), icon: trailer.muted ? <Volume size={24} /> : <VolumeMuted size={24} />, onPick: then(trailer.toggleMute) }] : []),
    { label: hidden ? t("browse.menu.unhideTitle") : t("browse.menu.hideTitle"), icon: <Hidden size={24} />, onPick: then(() => (hidden ? unhideTitle(item.id) : hideTitle(item))) },
  ];
  return (
    <div className="tv-actions" data-nav-memory>
      <ActionPill icon={resumeAt ? <Reset size={26} /> : <Play size={26} />} label={label} isDefault disabled={!videoId} onClick={() => videoId && play(videoId, subtitle, { resumable: !!resumeAt })} />
      {item.type === "series" && <ActionPill icon={<Episodes size={26} />} label={t("detail.episodes")} onClick={() => push({ kind: "episodes" })} />}
      <ActionPill icon={<Sources size={26} />} label={t("detail.chooseSourceTitle")} disabled={!videoId} onClick={() => videoId && push({ kind: "sources", videoId, subtitle })} />
      <ActionPill icon={inLibrary ? <Check size={26} /> : <Plus size={26} />} label={inLibrary ? t("detail.inLibrary") : t("detail.addToLibrary")} onClick={() => toggle.mutate(item)} />
      {meta && <ActionPill icon={<Info size={26} />} label={t("detail.details")} onClick={() => push({ kind: "details" })} />}
      <ActionPill ref={moreRef} icon={<More size={26} />} label={t("detail.moreOptionsTitle")} onClick={() => push({ kind: "options", anchor: moreRef.current, items: options })} />
    </div>
  );
}

const ActionPill = ({ icon, label, onClick, disabled, isDefault, ref }: { icon: ReactNode; label: string; onClick: () => void; disabled?: boolean; isDefault?: boolean; ref?: RefObject<HTMLButtonElement | null> }) => (
  <button ref={ref} className="tv-pill" onClick={onClick} disabled={disabled} data-nav-default={isDefault || undefined}>{icon}{label}</button>
);

function OptionsMenu({ item, anchor, items }: { item: MetaPreview; anchor: HTMLElement | null; items: OptionItem[] }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null), leaving = useContext(PanelLeaving), [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  useFocusTrap(ref);
  useLayoutEffect(() => {
    const menu = ref.current, layer = menu?.parentElement;
    if (!menu || !layer) return;
    const box = layer.getBoundingClientRect(), at = anchor?.getBoundingClientRect(), edge = 24;
    setPlace({ left: Math.min(at ? at.right - box.left + 24 : edge, box.width - menu.offsetWidth - edge), top: Math.max(edge, Math.min(at ? at.top - box.top - 8 : edge, box.height - menu.offsetHeight - edge)) });
  }, [anchor]);
  let first = true;
  return (
    <div className="tv-card-menu-layer tv-options-layer" data-dim data-leaving={leaving || undefined}>
      <div ref={ref} className="tv-card-menu tv-options-menu" data-nav-scope role="menu" aria-label={t("browse.menu.optionsForTitle", { title: item.name })} style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}>
        <div className="tv-card-menu-head"><strong>{item.name}</strong></div>
        <div className="tv-card-menu-group">
          {items.map((it) => { const isDefault = first && !it.disabled; if (isDefault) first = false; return <button key={it.label} className="tv-card-menu-item" role="menuitem" disabled={it.disabled} data-nav-default={isDefault || undefined} onClick={it.onPick}><span>{it.label}</span>{it.icon}</button>; })}
        </div>
      </div>
    </div>
  );
}

export function PlaylistsPanel({ item, onRename, onNew }: { item: MetaPreview; onRename: (playlistId: string) => void; onNew: () => void }) {
  const t = useT();
  const { rows, toggle, full } = usePlaylistChecklist(item);
  return (
    <TvDialogShell className="tv-playlists" label={t("detail.tv.addToPlaylist")} heading={t("browse.menu.addToPlaylist")} sub={item.name}>
      <div className="tv-scroll tv-sources-list tv-playlist-list" data-nav-scroll="center" data-nav-memory>
        {rows.map((row, i) => (
          <div key={row.id} className="tv-playlist-line">
            <button className="tv-playlist-row" role="menuitemcheckbox" aria-checked={row.has} data-nav-default={i === 0 || undefined} onClick={() => toggle(row)}>
              <span className="tv-playlist-check">{row.has && <Check size={16} />}</span><span className="tv-playlist-name">{row.name}</span>
              <span className="tv-playlist-count tabular">{t("library.itemCount", { count: row.count })}</span>
            </button>
            <button className="tv-playlist-rename" aria-label={t("detail.tv.renameTarget", { name: row.name })} onClick={() => onRename(row.id)}><Edit size={22} /></button>
          </div>
        ))}
        {!full && <button className="tv-playlist-row tv-playlist-new" data-nav-default={rows.length === 0 || undefined} onClick={onNew}><span className="tv-playlist-check"><Plus size={16} /></span><span className="tv-playlist-name">{t("detail.tv.newPlaylist")}</span></button>}
      </div>
    </TvDialogShell>
  );
}

export function NamePanel({ item, playlistId, active, onDone }: { item: MetaPreview; playlistId?: string; active: boolean; onDone: () => void }) {
  const t = useT();
  const playlists = usePlaylists(), { create } = usePlaylistChecklist(item), editing = playlistId ? playlists.find((p) => p.id === playlistId) : undefined;
  const [text, setText] = useState(editing?.name ?? "");
  const save = () => { const name = text.trim(); if (editing) { if (name && name !== editing.name) renamePlaylist(editing.id, name); } else create(name); onDone(); };
  return (
    <TvDialogShell className="tv-name" label={editing ? t("detail.tv.renamePlaylist") : t("library.newPlaylist")} heading={editing ? t("detail.tv.renamePlaylistTitle") : t("detail.tv.newPlaylist")} sub={editing ? editing.name : t("detail.tv.startsWith", { title: item.name })}>
      <div className="tv-osk tv-name-osk">
        <TvKeyboard text={text} onChange={setText} onSubmit={save} placeholder={t("detail.tv.playlistNamePlaceholder")} active={active} caps />
        <button className="tv-pill tv-name-save" onClick={save}><Check size={20} />{editing ? t("common.save") : t("detail.tv.createPlaylist")}</button>
      </div>
    </TvDialogShell>
  );
}

function EpisodesPanel({ meta, initialSeason, episode, onPlay, onSources, onMore }: { meta: Meta; initialSeason?: number; episode?: string; onPlay: (v: Video, resumable: boolean) => void; onSources: (v: Video) => void; onMore: (v: Video) => void }) {
  const t = useT();
  const { locale } = useLocale();
  const ref = useRef<HTMLDivElement>(null), list = useRef<HTMLDivElement>(null), seasonList = useRef<HTMLDivElement>(null), seasonTimer = useRef<number>(undefined);
  useFocusTrap(ref);
  const { orders, view, groups, next, current: season, setSeason, episodes, map } = useMetaSeasonState(meta, { initialSeason, episode });
  const entryId = ((episode ? episodes.find((v) => v.id === episode) : undefined) ?? episodes.find((v) => v.id === next.video?.id) ?? episodes.find(isReleased))?.id;
  const drawn = useEpisodeWindow(list, `${meta.id}|${view?.id ?? ""}|${season}`, episodes.length, Math.max(0, episodes.findIndex((v) => v.id === entryId)));

  useEffect(() => { const el = entryId ? list.current?.querySelector<HTMLElement>(`[data-video="${CSS.escape(entryId)}"]`) : null; if (el) reveal(el, false); else list.current?.scrollTo({ top: 0 }); }, [view?.id, season, entryId, drawn.pitch]);
  useEffect(() => { const el = seasonList.current?.querySelector<HTMLElement>("[aria-current]"); if (el) reveal(el, false); return () => window.clearTimeout(seasonTimer.current); }, []);
  const focusSeason = (id: number) => { window.clearTimeout(seasonTimer.current); if (document.documentElement.hasAttribute("data-nav-held")) seasonTimer.current = window.setTimeout(() => setSeason(id), 180); else setSeason(id); };

  return (
    <div className="tv-panel tv-episodes" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label={t("detail.episodes")}>
      <aside className="tv-episodes-side">
        <TitleHeading name={meta.name} logo={meta.logo} logos={meta.logos} look="tv-panel" />
        <TvEpisodeOrders orders={orders} />
        <div className="tv-seasons" ref={seasonList} data-nav-scroll="center" data-nav-memory data-nav-prefer-entry>
          {groups.map((g) => (
            <button key={g.id} className="tv-season" aria-current={g.id === season || undefined} data-nav-entry={g.id === season || undefined} onFocus={() => focusSeason(g.id)} onClick={() => { window.clearTimeout(seasonTimer.current); setSeason(g.id); }}>
              <span>{g.label}</span><span className="tv-season-count">{t("detail.episode.countLower", { count: g.videos.length })}</span>
            </button>
          ))}
        </div>
      </aside>
      <div className="tv-scroll tv-episodes-list" ref={list} data-nav-scroll="center" data-nav-memory onFocus={drawn.focused}>
        {drawn.from > 0 && <div className="tv-episode-gap" data-gap="before" style={{ height: drawn.space(drawn.from) }} aria-hidden />}
        {episodes.slice(drawn.from, drawn.to).map((v, n) => {
          const i = drawn.from + n, p = map.get(v.id), isEntry = v.id === entryId, epNum = view?.number.get(v.id) ?? v.episode;
          const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
          const status = !released ? airLabel(v) : inProgress && p ? formatRemaining(p.position, p.duration) : [shortRuntime(meta.runtime), formatDate(v.released, undefined, locale)].filter(Boolean).join(" · ");
          return (
            <div key={v.id} className="tv-episode" data-nav-row data-slot={i} data-video={v.id} data-unwatched={!watched}>
              <button className="tv-episode-main" disabled={!openable} data-nav-entry={isEntry || undefined} data-nav-default={isEntry || undefined} onClick={() => onPlay(v, !!p)}>
                <span className="tv-episode-still"><Still src={stillFor(v.id) ?? v.thumbnail} />{inProgress && <ProgressBar fraction={fraction} />}{watched && <span className="tv-episode-watched" aria-label={t("detail.episode.watched")}><Check size={18} /></span>}</span>
                <span className="tv-episode-text">
                  <span className="tv-episode-kicker">{v.id === next.video?.id && next.kind !== "start" ? t("detail.episode.upNext", { episode: epNum }) : t("media.episodeNumber", { episode: epNum })}</span>
                  <span className="tv-episode-title">{v.title}</span>
                  {v.overview && <span className="tv-episode-overview">{v.overview}</span>}
                  <span className="tv-episode-status">{status}</span>
                </span>
              </button>
              <TvOverviewMore episode={v.episode} text={v.overview} onMore={() => onMore(v)} />
              {openable && <button className="tv-episode-sources" onClick={() => onSources(v)} aria-label={t("detail.episode.sourcesFor", { episode: epNum })}><Sources size={26} /></button>}
            </div>
          );
        })}
        {drawn.to < episodes.length && <div className="tv-episode-gap" data-gap="after" style={{ height: drawn.space(episodes.length - drawn.to) }} aria-hidden />}
      </div>
    </div>
  );
}

function useEpisodeWindow(list: RefObject<HTMLDivElement | null>, key: string, count: number, anchor: number) {
  const { from, to, grow } = useWindowRange(key, count, () => {
    if (count <= WINDOW_WHOLE) return [0, count];
    const start = Math.max(0, Math.min(anchor - 8, count - WINDOW_FIRST));
    return [start, start + WINDOW_FIRST];
  });
  const [pitch, setPitch] = useState<{ row: number; gap: number }>();
  useLayoutEffect(() => {
    if (pitch || to - from >= count) return;
    const [a, b] = list.current?.querySelectorAll<HTMLElement>(".tv-episode") ?? [];
    if (a && b) setPitch({ row: b.offsetTop - a.offsetTop, gap: b.offsetTop - a.offsetTop - a.offsetHeight });
  }, [pitch, from, to, count, list]);
  useEffect(() => {
    const root = list.current;
    if (!root || !pitch || (from === 0 && to >= count)) return;
    const at = (y: number) => Math.floor((y - (root.firstElementChild as HTMLElement).offsetTop) / pitch.row);
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) if (e.isIntersecting) grow(Math.max(0, Math.min(count - 1, at((e.target as HTMLElement).dataset.gap === "before" ? root.scrollTop : root.scrollTop + root.clientHeight))));
    }, { root, rootMargin: "100% 0px" });
    for (const gap of root.querySelectorAll(".tv-episode-gap")) io.observe(gap);
    return () => io.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list, key, from, to, count, pitch]);
  const focused = (e: FocusEvent) => { const at = Number((e.target as HTMLElement).closest<HTMLElement>("[data-slot]")?.dataset.slot ?? -1); if (at >= 0 && (at < from + 3 || at >= to - 3)) grow(at); };
  return { from, to, pitch: pitch?.row, space: (n: number) => (pitch ? n * pitch.row - pitch.gap : 0), focused };
}

function DetailsPanel({ meta }: { meta: Meta }) {
  const t = useT();
  const body = useRef<HTMLDivElement>(null), { data: ratings } = useRatings(meta.type, meta.id), hasPeopleLinks = !!meta.people?.some((p) => p.tmdbId != null);
  const readOnlyRatings = useMemo(() => (ratings ? { ...ratings, links: undefined } : undefined), [ratings]);
  useLayoutEffect(() => { body.current?.querySelector<HTMLElement>(".person-open")?.setAttribute("data-nav-default", ""); }, [meta]);
  return (
    <TvDialogShell className="tv-details" label={t("detail.details")} heading={meta.name} sub={t("detail.details")}>
      <div
        ref={body} className="tv-scroll tv-sources-list tv-details-body" data-nav-scroll="center" tabIndex={hasPeopleLinks ? undefined : 0} data-nav-default={hasPeopleLinks ? undefined : true}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          const el = e.currentTarget;
          const down = e.key === "ArrowDown";
          // Check cheap scroll bounds before querying .people & forcing getBoundingClientRect().
          if (down ? el.scrollTop + el.clientHeight >= el.scrollHeight - 4 : el.scrollTop <= 0) return;
          // Back up to the cast once it's in view again: from there, the arrows move along it.
          if (!down && e.target !== el) {
            const people = el.querySelector<HTMLElement>(".people");
            if (!people || people.getBoundingClientRect().top >= el.getBoundingClientRect().top) return;
          }
          e.preventDefault();
          glideScroll(el, "y", (glideTarget(el, "y") ?? el.scrollTop) + (down ? 1 : -1) * el.clientHeight * 0.4);
          playSound("move");
        }}
      >
        <div className="tv-details-lead"><TvTitleFacts item={meta} runtime={meta.runtime} videoId={meta.type === "movie" ? meta.id : undefined} /><ScoreRow ratings={readOnlyRatings} /></div>
        <TitleDetails meta={meta} links={false} /><TvAnimeDetails id={meta.id} name={meta.name} />
      </div>
    </TvDialogShell>
  );
}

function SimilarPanel({ meta }: { meta: Meta }) {
  const t = useT();
  const collection = useCollection(meta.details?.collection?.id), recommended = useRecommend(meta.type, meta.id);
  const more = useBrowseVisible(recommended.data)?.filter((m) => m.id !== meta.id) ?? [];
  const colItems = collection.data && collection.data.length >= 2 ? collection.data : [];
  const loading = recommended.isPending || (meta.details?.collection != null && collection.isPending);
  return (
    <TvDialogShell className="tv-similar" label={t("detail.moreLikeThis")} heading={meta.name} sub={t("detail.moreLikeThis")}>
      <div className="tv-scroll tv-sources-list tv-similar-list" data-nav-scroll="start">
        {loading && !colItems.length && !more.length && <TvSkeletonRail shape="poster" />}
        {colItems.length > 0 && meta.details?.collection && <TvRail title={meta.details.collection.name}>{colItems.map((item) => <TvCard key={item.id} item={item} shape="poster" />)}</TvRail>}
        {more.length > 0 && <TvRail title={colItems.length > 0 ? t("detail.moreLikeThis") : undefined}>{more.map((item) => <TvCard key={item.id} item={item} shape="poster" />)}</TvRail>}
        {!loading && !colItems.length && !more.length && <EmptyState variant="tv">{t("detail.noRelatedTitles")}</EmptyState>}
      </div>
    </TvDialogShell>
  );
}
