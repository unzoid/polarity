import { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type ReactNode, type RefObject } from "react";
import { NameList } from "../components/title/NameList";
import { Check, Edit, Episodes, Grid, Hidden, Info, More, Play, PlaylistIcon, Plus, Reset, Sources, Star, Trailer, Volume, VolumeMuted } from "../components/icons";
import { useBackdropTrailer } from "../components/BackdropTrailer";
import { AgeRatingBadge, FormatBadges, ScoreRow, TitleDetails } from "../components/title/TitleDetails";
import { episodeState, hideTitle, progressMap, renamePlaylist, seasonsOf, unhideTitle, upNext, useIsHidden, usePlaylists, watchedFraction } from "../lib/library";
import { shelfGroupOf, shelfGroups, useEpisodeOrders } from "../lib/library";
import { TvEpisodeOrders } from "./TvEpisodeOrders";
import { TvExtrasPanel } from "./TvExtras";
import { usePlaylistChecklist } from "../components/title/PlaylistChecklist";
import { TitleHeading } from "../components/title/TitleHeading";
import { ProgressBar } from "../components/title/Card";
import { Still } from "../components/StillPlaceholder";
import { animeEntries, entryMeta, pickTitle, stillFor } from "../lib/anime";
import { StreamList } from "../components/StreamList";
import { airLabel, episodeCode, formatDate, formatRemaining, formatRuntime, isReleased, shortRuntime } from "../lib/format";
import { usePlayTarget, useTitlePlayback } from "../lib/playback";
import { useCollection, useLibrary, useMeta, useProgress, useRatings, useRecommend, useStreams, useToggleLibrary } from "../lib/net";
import { usePrefs } from "../lib/settings";
import { LIMIT_NOTICE, useBrowseVisible, useTitleVerdict } from "../lib/catalog";
import { useArtGate, usePresence } from "../lib/ui";
import type { ContentType, Meta, MetaPreview, RankedStream, Video } from "../lib/types";
import { PanelLeaving, useBack, useFocusTrap, usePageActive } from "./shell";
import { TvSkeletonRail } from "./TvRails";
import { playSound } from "./sounds";
import { reveal } from "./spatial";
import { glideScroll, glideTarget } from "./follow";
import { TvKeyboard } from "./TvKeyboard";
import { Facts, TvBackdrop, titleFacts } from "./TvStage";
import { TvCard, TvRail } from "./TvRails";
import { Skeleton } from "../components/ui/Skeleton";
import { EmptyState } from "../components/ui/EmptyState";
import { TvOverviewMore, TvRatingsPanel, TvTextPanel, useHasEpisodeRatings } from "./TvMore";
import { TvAnimeDetails } from "./TvAnimeDetails";

type Panel =
  | { kind: "episodes" }
  | { kind: "details" }
  | { kind: "similar" }
  | { kind: "extras" }
  | { kind: "sources"; videoId: string; subtitle: string }
  | { kind: "playlists" }
  /** A description in full (TvMore.tsx). */
  | { kind: "text"; heading: string; sub?: string; text: string }
  | { kind: "ratings" }
  /** The lesser actions (more like this, ratings, extras, playlists, hide, the trailer's sound), as a menu beside More Options. */
  | { kind: "options"; anchor: HTMLElement | null; items: OptionItem[] }
  /** Name a playlist: rename `playlistId`, or create one holding the title. */
  | { kind: "name"; playlistId?: string };

interface OptionItem {
  label: string;
  icon: ReactNode;
  onPick: () => void;
  disabled?: boolean;
}

const PANEL_OUT_MS = 160;
let panelSeq = 0;

interface PanelEntry {
  id: number;
  panel: Panel;
  open: boolean;
}

/**
 * A title, TV-style: art across the screen, the logo, facts and synopsis on
 * the left, and a short column of actions. Episodes and sources open as
 * full-screen panels on top; Back closes them one at a time.
 */
export function TvDetail({ type, id, preview, entry }: { type: ContentType; id: string; preview?: MetaPreview; entry?: number }) {
  const { data: loaded, isError } = useMeta(type, id);
  // Seasons as separate shows (#22): one AniList entry's page, its name and episodes, when it was lined up here.
  const { animeSeparateEntries, animeTitles } = usePrefs();
  const meta = useMemo(() => {
    const record = loaded && entry !== undefined && animeSeparateEntries ? animeEntries.entry(id, entry) : undefined;
    return record && loaded ? entryMeta(loaded, record, pickTitle(record.title, animeTitles) || loaded.name) : loaded;
  }, [loaded, entry, animeSeparateEntries, animeTitles, id]);
  // Over the profile's viewing limit: nothing of the title shows; with a limit, nothing until its rating is known.
  const verdict = useTitleVerdict(loaded ?? preview, !!loaded || isError);
  const shown: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;
  const target = usePlayTarget(shown ?? { id, type, name: "" }, verdict === "show" ? meta : undefined);
  const hidden = useIsHidden(id);
  const active = usePageActive();
  const [panels, setPanels] = useState<PanelEntry[]>([]);
  const push = (panel: Panel) => setPanels((ps) => [...ps, { id: ++panelSeq, panel, open: true }]);
  const pop = () =>
    setPanels((ps) => {
      const last = ps.findLastIndex((e) => e.open);
      return last < 0 ? ps : ps.map((e, i) => (i === last ? { ...e, open: false } : e));
    });
  /** Close the top panel and open `panel` in its place (a pick in More Options). */
  const swap = (panel: Panel) =>
    setPanels((ps) => {
      const last = ps.findLastIndex((e) => e.open);
      const closed = last < 0 ? ps : ps.map((e, i) => (i === last ? { ...e, open: false } : e));
      return [...closed, { id: ++panelSeq, panel, open: true }];
    });
  const removePanel = (panelId: number) => setPanels((ps) => ps.filter((e) => e.id !== panelId));
  const openCount = panels.reduce((n, e) => n + (e.open ? 1 : 0), 0);
  const topOpenId = panels.findLast((e) => e.open)?.id;
  useBack(active && openCount > 0, pop);

  // The trailer behind the art, while nothing's open over the page.
  const trailer = useBackdropTrailer(id, { active: active && openCount === 0 && verdict === "show" });
  // The logo or name waits for the backdrop (#173).
  const gate = useArtGate(shown?.background);

  /** Play now, or (auto-pick off, nothing to resume) choose a source first. */
  const playback = useTitlePlayback(
    (req) => push({ kind: "sources", videoId: req.videoId, subtitle: req.subtitle ?? "" }),
    // Coming back from the player returns to the episode list, not a source picker.
    () => setPanels((ps) => ps.filter((e) => e.panel.kind !== "sources")),
  );
  const play = (videoId: string, subtitle: string, opts: { stream?: RankedStream; resumable?: boolean } = {}) =>
    playback({ type, metaId: id, videoId, subtitle, resumable: opts.resumable }, opts.stream);

  if (verdict === "hide") {
    return (
      <div className="tv-note">
        <EmptyState variant="tv">{LIMIT_NOTICE}</EmptyState>
      </div>
    );
  }
  if (!shown) {
    return isError ? (
      <div className="tv-note">
        <EmptyState variant="tv">Couldn't load this title.</EmptyState>
      </div>
    ) : (
      <div className="tv-detail" />
    );
  }

  return (
    <div className="tv-detail" data-trailer={trailer.visible}>
      <TvBackdrop src={shown.background} className="tv-detail-art">
        {trailer.node}
      </TvBackdrop>
      <div className="tv-detail-body" {...gate}>
        <TitleHeading name={shown.name} logo={shown.logo} logos={shown.logos} backdrop={shown.background} look="tv-detail" pending={!meta && !isError} />
        <Facts
          facts={[
            ...titleFacts(shown, [formatRuntime(meta?.runtime)]),
            ...(shown.certification ? [<AgeRatingBadge key="rated" certification={shown.certification} />] : []),
          ]}
        >
          <FormatBadges type={type} videoId={target.videoId} />
        </Facts>
        {/* Clamped; Details has it in full. */}
        {shown.description && <p className="tv-detail-description">{shown.description}</p>}
        <Credits meta={meta} />
        {hidden && <p className="tv-detail-hidden">Hidden from Home, Movies, Series and recommendations.</p>}
        {/* A series' Play depends on watch history: wait for it, or focus would land on the wrong button. */}
        {type === "movie" || meta ? (
          <Actions item={shown} meta={meta} target={target} trailer={trailer} play={play} push={push} pop={pop} swap={swap} />
        ) : (
          <div className="tv-actions" aria-hidden>
            <Skeleton as="span" className="tv-pill tv-pill-skeleton" />
          </div>
        )}
      </div>

      {panels.map((entry) => {
        const p = entry.panel;
        const body =
          p.kind === "episodes" && meta ? (
            <EpisodesPanel
              meta={meta}
              onPlay={(v, resumable) => play(v.id, episodeLine(v), { resumable })}
              onSources={(v) => push({ kind: "sources", videoId: v.id, subtitle: episodeLine(v) })}
              onMore={(v) => push({ kind: "text", heading: v.title || `Episode ${v.episode}`, sub: `${meta.name} · ${episodeCode(v.season, v.episode)}`, text: v.overview ?? "" })}
            />
          ) : p.kind === "text" ? (
            <TvTextPanel heading={p.heading} sub={p.sub} text={p.text} />
          ) : p.kind === "ratings" && meta ? (
            <TvRatingsPanel title={meta.name} videos={meta.videos} onOpen={(v) => push({ kind: "sources", videoId: v.id, subtitle: episodeLine(v) })} />
          ) : p.kind === "options" ? (
            <OptionsMenu item={shown} anchor={p.anchor} items={p.items} />
          ) : p.kind === "details" && meta ? (
            <DetailsPanel meta={meta} />
          ) : p.kind === "similar" && meta ? (
            <SimilarPanel meta={meta} />
          ) : p.kind === "extras" && meta ? (
            <TvExtrasPanel meta={meta} />
          ) : p.kind === "playlists" ? (
            <PlaylistsPanel
              item={shown}
              onRename={(playlistId) => push({ kind: "name", playlistId })}
              onNew={() => push({ kind: "name" })}
            />
          ) : p.kind === "name" ? (
            <NamePanel item={shown} playlistId={p.playlistId} active={active && entry.open && entry.id === topOpenId} onDone={pop} />
          ) : p.kind === "sources" ? (
            <SourcesPanel
              type={type}
              videoId={p.videoId}
              subtitle={p.subtitle}
              onPick={(s) => play(p.videoId, p.subtitle, { stream: s })}
            />
          ) : null;
        return body && <PresentPanel key={entry.id} open={entry.open} onGone={() => removePanel(entry.id)}>{body}</PresentPanel>;
      })}
    </div>
  );
}

function PresentPanel({ open, onGone, children }: { open: boolean; onGone: () => void; children: ReactNode }) {
  const { shown, leaving } = usePresence(open ? true : null, PANEL_OUT_MS);
  const goneRef = useRef(onGone);
  goneRef.current = onGone;
  useEffect(() => {
    if (!open && !shown) goneRef.current();
  }, [open, shown]);
  if (!shown) return null;
  return (
    <PanelLeaving.Provider value={leaving}>
      <div className="tv-panel-slot" data-leaving={leaving || undefined} inert={leaving || undefined}>
        {children}
      </div>
    </PanelLeaving.Provider>
  );
}

const NO_VIDEOS: Video[] = [];
const episodeLine = (v: Video) => `${episodeCode(v.season, v.episode)} · ${v.title}`;

function Actions({
  item,
  meta,
  target,
  trailer,
  play,
  push,
  pop,
  swap,
}: {
  item: MetaPreview;
  meta?: Meta;
  target: ReturnType<typeof usePlayTarget>;
  trailer: { visible: boolean; muted: boolean; toggleMute: () => void };
  play: (videoId: string, subtitle: string, opts?: { resumable?: boolean }) => void;
  push: (p: Panel) => void;
  pop: () => void;
  swap: (p: Panel) => void;
}) {
  const { next, videoId, resumeAt, label } = target;
  const { data: library } = useLibrary();
  const toggle = useToggleLibrary();
  const inLibrary = library?.some((l) => l.id === item.id);
  const inPlaylist = usePlaylistChecklist(item).inAny;
  const hidden = useIsHidden(item.id);
  const subtitle = item.type === "series" && next?.video ? episodeLine(next.video) : item.name;
  // Warm the sources for Play while the page is read.
  useStreams(item.type, videoId);
  const ratings = useHasEpisodeRatings(meta?.videos ?? NO_VIDEOS);
  const moreRef = useRef<HTMLButtonElement>(null);

  // What a title page needs every time stays a row of its own; the rest waits one press away, in More Options.
  const then = (fn: () => void) => () => {
    pop();
    fn();
  };
  const options: OptionItem[] = [
    ...(meta ? [{ label: "More Like This", icon: <Grid size={24} />, onPick: () => swap({ kind: "similar" }) }] : []),
    ...(item.type === "series" && ratings ? [{ label: "Episode Ratings", icon: <Star size={24} />, onPick: () => swap({ kind: "ratings" }) }] : []),
    ...(meta?.extras?.length ? [{ label: "Trailers & Extras", icon: <Trailer size={24} />, onPick: () => swap({ kind: "extras" }) }] : []),
    {
      label: inPlaylist ? "Edit Playlists" : "Add to Playlist",
      icon: inPlaylist ? <Check size={24} /> : <PlaylistIcon size={24} />,
      onPick: () => swap({ kind: "playlists" }),
    },
    ...(trailer.visible
      ? [
          {
            label: trailer.muted ? "Turn Trailer Sound On" : "Turn Trailer Sound Off",
            icon: trailer.muted ? <Volume size={24} /> : <VolumeMuted size={24} />,
            onPick: then(trailer.toggleMute),
          },
        ]
      : []),
    {
      label: hidden ? "Unhide This Title" : "Hide This Title",
      icon: <Hidden size={24} />,
      onPick: then(() => (hidden ? unhideTitle(item.id) : hideTitle(item))),
    },
  ];

  return (
    <div className="tv-actions" data-nav-memory>
      <ActionPill
        icon={resumeAt ? <Reset size={26} /> : <Play size={26} />}
        label={label}
        isDefault
        disabled={!videoId}
        onClick={() => videoId && play(videoId, subtitle, { resumable: !!resumeAt })}
      />
      {item.type === "series" && <ActionPill icon={<Episodes size={26} />} label="Episodes" onClick={() => push({ kind: "episodes" })} />}
      <ActionPill
        icon={<Sources size={26} />}
        label="Choose Source"
        disabled={!videoId}
        onClick={() => videoId && push({ kind: "sources", videoId, subtitle })}
      />
      <ActionPill
        icon={inLibrary ? <Check size={26} /> : <Plus size={26} />}
        label={inLibrary ? "In Library" : "Add to Library"}
        onClick={() => toggle.mutate(item)}
      />
      {meta && <ActionPill icon={<Info size={26} />} label="Details" onClick={() => push({ kind: "details" })} />}
      <ActionPill ref={moreRef} icon={<More size={26} />} label="More Options" onClick={() => push({ kind: "options", anchor: moreRef.current, items: options })} />
    </div>
  );
}

/**
 * More Options: a short menu beside its button, in TV's one menu look (the card menu's). A pick that opens
 * something (Sources, Episode Ratings, a playlist) takes the menu's place, so Back goes to the title page.
 */
function OptionsMenu({ item, anchor, items }: { item: MetaPreview; anchor: HTMLElement | null; items: OptionItem[] }) {
  const ref = useRef<HTMLDivElement>(null);
  const leaving = useContext(PanelLeaving);
  useFocusTrap(ref);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const menu = ref.current;
    const layer = menu?.parentElement;
    if (!menu || !layer) return;
    const box = layer.getBoundingClientRect();
    const at = anchor?.getBoundingClientRect();
    const edge = 24;
    const left = at ? at.right - box.left + 24 : edge;
    // Level with the button, or as near as the screen's foot allows.
    const top = at ? at.top - box.top - 8 : edge;
    setPlace({
      left: Math.min(left, box.width - menu.offsetWidth - edge),
      top: Math.max(edge, Math.min(top, box.height - menu.offsetHeight - edge)),
    });
  }, [anchor]);
  let first = true;
  return (
    <div className="tv-card-menu-layer tv-options-layer" data-dim data-leaving={leaving || undefined}>
      <div
        ref={ref}
        className="tv-card-menu tv-options-menu"
        data-nav-scope
        role="menu"
        aria-label={`${item.name} options`}
        style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}
      >
        <div className="tv-card-menu-head">
          <strong>{item.name}</strong>
        </div>
        <div className="tv-card-menu-group">
          {items.map((it) => {
            const isDefault = first && !it.disabled;
            if (isDefault) first = false;
            return (
              <button
                key={it.label}
                className="tv-card-menu-item"
                role="menuitem"
                disabled={it.disabled}
                data-nav-default={isDefault || undefined}
                onClick={it.onPick}
              >
                <span>{it.label}</span>
                {it.icon}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}

/**
 * Tick the playlists a title belongs in. Right of each row is Rename; New
 * Playlist asks for a name on the on-screen keyboard and puts the title in.
 */
export function PlaylistsPanel({
  item,
  onRename,
  onNew,
}: {
  item: MetaPreview;
  onRename: (playlistId: string) => void;
  onNew: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const { rows, toggle, full } = usePlaylistChecklist(item);
  return (
    <div className="tv-panel tv-sources tv-playlists" ref={ref} data-nav-scope role="dialog" aria-label="Add to playlist">
      <header className="tv-sources-head">
        <h2 className="tv-heading">Add to Playlist</h2>
        <p className="tv-sources-sub">{item.name}</p>
      </header>
      <div className="tv-scroll tv-sources-list tv-playlist-list" data-nav-scroll="center" data-nav-memory>
        {rows.map((row, i) => (
          <div key={row.id} className="tv-playlist-line">
            <button
              className="tv-playlist-row"
              role="menuitemcheckbox"
              aria-checked={row.has}
              data-nav-default={i === 0 || undefined}
              onClick={() => toggle(row)}
            >
              <span className="tv-playlist-check">{row.has && <Check size={16} />}</span>
              <span className="tv-playlist-name">{row.name}</span>
              <span className="tv-playlist-count tabular">
                {row.count} {row.count === 1 ? "title" : "titles"}
              </span>
            </button>
            <button className="tv-playlist-rename" aria-label={`Rename ${row.name}`} onClick={() => onRename(row.id)}>
              <Edit size={22} />
            </button>
          </div>
        ))}
        {!full && (
          <button
            className="tv-playlist-row tv-playlist-new"
            data-nav-default={rows.length === 0 || undefined}
            onClick={onNew}
          >
            <span className="tv-playlist-check">
              <Plus size={16} />
            </span>
            <span className="tv-playlist-name">New Playlist</span>
          </button>
        )}
      </div>
    </div>
  );
}

/**
 * Name a playlist on the on-screen keyboard: rename one, or (no
 * `playlistId`) start a new one with this title in it. Back cancels.
 */
export function NamePanel({
  item,
  playlistId,
  active,
  onDone,
}: {
  item: MetaPreview;
  playlistId?: string;
  active: boolean;
  onDone: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const playlists = usePlaylists();
  const { create } = usePlaylistChecklist(item);
  const editing = playlistId ? playlists.find((p) => p.id === playlistId) : undefined;
  const [text, setText] = useState(editing?.name ?? "");

  const save = () => {
    const name = text.trim();
    if (editing) {
      if (name && name !== editing.name) renamePlaylist(editing.id, name);
    } else {
      create(name);
    }
    onDone();
  };

  return (
    <div className="tv-panel tv-sources tv-name" ref={ref} data-nav-scope role="dialog" aria-label={editing ? "Rename playlist" : "New playlist"}>
      <header className="tv-sources-head">
        <h2 className="tv-heading">{editing ? "Rename Playlist" : "New Playlist"}</h2>
        <p className="tv-sources-sub">{editing ? editing.name : `Starts with ${item.name}`}</p>
      </header>
      <div className="tv-osk tv-name-osk">
        <TvKeyboard text={text} onChange={setText} onSubmit={save} placeholder="Playlist name" active={active} caps />
        <button className="tv-pill tv-name-save" onClick={save}>
          <Check size={20} />
          {editing ? "Save" : "Create Playlist"}
        </button>
      </div>
    </div>
  );
}

function ActionPill({
  icon,
  label,
  onClick,
  disabled,
  isDefault,
  ref,
}: {
  icon: ReactNode;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  isDefault?: boolean;
  ref?: RefObject<HTMLButtonElement | null>;
}) {
  return (
    <button ref={ref} className="tv-pill" onClick={onClick} disabled={disabled} data-nav-default={isDefault || undefined}>
      {icon}
      {label}
    </button>
  );
}

/** Plain text above Play so Up from the action row never catches on inline actor links; Cast in Details opens people. */
function Credits({ meta }: { meta?: Meta }) {
  if (!meta?.cast?.length && !meta?.director?.length) return null;
  return (
    <dl className="tv-credits">
      {meta.cast?.length ? (
        <div>
          <dt>Starring</dt>
          <dd><NameList names={meta.cast.slice(0, 3)} /></dd>
        </div>
      ) : null}
      {meta.director?.length ? (
        <div>
          <dt>{meta.type === "series" ? "Created by" : "Director"}</dt>
          <dd><NameList names={meta.director.slice(0, 2)} /></dd>
        </div>
      ) : null}
    </dl>
  );
}

/**
 * Seasons down the left, that season's episodes down the right, opening on
 * the episode you're up to. Moving through the seasons switches the list.
 */
function EpisodesPanel({
  meta,
  onPlay,
  onSources,
  onMore,
}: {
  meta: Meta;
  onPlay: (v: Video, resumable: boolean) => void;
  onSources: (v: Video) => void;
  /** The episode's synopsis in full, when the row cuts it off. */
  onMore: (v: Video) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const seasonList = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const { data: progress } = useProgress(meta.id);
  const orders = useEpisodeOrders(meta);
  const view = orders.view;
  const seasons = useMemo(() => seasonsOf(meta), [meta]);
  // The seasons, or the chosen episode order's groups (lib/library/episodeOrder.ts).
  const groups = useMemo(() => shelfGroups(meta.videos, seasons, view), [meta.videos, seasons, view]);
  const next = useMemo(() => upNext(meta, progress ?? [], view), [meta, progress, view]);
  const [season, setSeason] = useState((next.video && shelfGroupOf(next.video, view)) ?? seasons[0]);
  // Another order lists other groups: open on the one up next is in.
  const shownOrder = useRef(view?.id);
  useEffect(() => {
    if (shownOrder.current === view?.id) return;
    shownOrder.current = view?.id;
    setSeason((next.video && shelfGroupOf(next.video, view)) ?? groups[0]?.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view]);
  const episodes = groups.find((g) => g.id === season)?.videos ?? [];
  const map = useMemo(() => progressMap(progress), [progress]);
  const entryId = (episodes.find((v) => v.id === next.video?.id) ?? episodes.find(isReleased))?.id;
  // A long season draws only the episodes on and near the screen (#436).
  const drawn = useEpisodeWindow(list, `${meta.id}|${season}`, episodes.length, Math.max(0, episodes.findIndex((v) => v.id === entryId)));

  // A new season starts at its entry episode, not wherever the last one was scrolled to; again once a long season's
  // gaps have their height (#436).
  useEffect(() => {
    const el = entryId ? list.current?.querySelector<HTMLElement>(`[data-video="${CSS.escape(entryId)}"]`) : null;
    if (el) reveal(el, false);
    else list.current?.scrollTo({ top: 0 });
  }, [season, entryId, drawn.pitch]);

  // Opening on season 14 of 20 (focus on its episode) still shows that season in the list.
  useEffect(() => {
    const el = seasonList.current?.querySelector<HTMLElement>("[aria-current]");
    if (el) reveal(el, false);
    // Only on open: once you're moving through seasons, focus keeps them in view.
  }, []);

  // A held D-pad glides past seasons without rebuilding every season's episode list along the way.
  const seasonTimer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(seasonTimer.current), []);
  const focusSeason = (id: number) => {
    window.clearTimeout(seasonTimer.current);
    if (document.documentElement.hasAttribute("data-nav-held")) {
      seasonTimer.current = window.setTimeout(() => setSeason(id), 180);
    } else {
      setSeason(id);
    }
  };

  return (
    <div className="tv-panel tv-episodes" ref={ref} data-nav-scope role="dialog" aria-label="Episodes">
      <aside className="tv-episodes-side">
        <TitleHeading name={meta.name} logo={meta.logo} logos={meta.logos} look="tv-panel" />
        <TvEpisodeOrders orders={orders} />
        <div className="tv-seasons" ref={seasonList} data-nav-scroll="center" data-nav-memory data-nav-prefer-entry>
          {groups.map((g) => (
            <button
              key={g.id}
              className="tv-season"
              aria-current={g.id === season || undefined}
              data-nav-entry={g.id === season || undefined}
              onFocus={() => focusSeason(g.id)}
              onClick={() => {
                window.clearTimeout(seasonTimer.current);
                setSeason(g.id);
              }}
            >
              <span>{g.label}</span>
              <span className="tv-season-count">{g.videos.length} episodes</span>
            </button>
          ))}
        </div>
      </aside>
      <div className="tv-scroll tv-episodes-list" ref={list} data-nav-scroll="center" data-nav-memory onFocus={drawn.focused}>
        {drawn.from > 0 && <div className="tv-episode-gap" data-gap="before" style={{ height: drawn.space(drawn.from) }} aria-hidden />}
        {episodes.slice(drawn.from, drawn.to).map((v, n) => {
          const i = drawn.from + n;
          const p = map.get(v.id);
          const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
          const isEntry = v.id === entryId;
          const status = !released
            ? airLabel(v)
            : inProgress && p
              ? formatRemaining(p.position, p.duration)
              : [shortRuntime(meta.runtime), formatDate(v.released)].filter(Boolean).join(" · ");
          return (
            <div key={v.id} className="tv-episode" data-nav-row data-slot={i} data-video={v.id} data-unwatched={!watched}>
              <button
                className="tv-episode-main"
                disabled={!openable}
                data-nav-entry={isEntry || undefined}
                data-nav-default={isEntry || undefined}
                // A started episode keeps the file it was playing.
                onClick={() => onPlay(v, !!p)}
              >
                <span className="tv-episode-still">
                  <Still src={stillFor(v.id) ?? v.thumbnail} />
                  {inProgress && <ProgressBar fraction={fraction} />}
                  {watched && (
                    <span className="tv-episode-watched" aria-label="Watched">
                      <Check size={18} />
                    </span>
                  )}
                </span>
                <span className="tv-episode-text">
                  <span className="tv-episode-kicker">
                    {v.id === next.video?.id && next.kind !== "start"
                      ? `Up Next · Episode ${view?.number.get(v.id) ?? v.episode}`
                      : `Episode ${view?.number.get(v.id) ?? v.episode}`}
                  </span>
                  <span className="tv-episode-title">{v.title}</span>
                  {v.overview && <span className="tv-episode-overview">{v.overview}</span>}
                  <span className="tv-episode-status">{status}</span>
                </span>
              </button>
              <TvOverviewMore episode={v.episode} text={v.overview} onMore={() => onMore(v)} />
              {openable && (
                <button className="tv-episode-sources" onClick={() => onSources(v)} aria-label={`Sources for episode ${view?.number.get(v.id) ?? v.episode}`}>
                  <Sources size={26} />
                </button>
              )}
            </div>
          );
        })}
        {drawn.to < episodes.length && <div className="tv-episode-gap" data-gap="after" style={{ height: drawn.space(episodes.length - drawn.to) }} aria-hidden />}
      </div>
    </div>
  );
}

/** Seasons up to this long draw every episode. */
const WHOLE = 40;
/** Episodes drawn at first, from a little before the one the list opens at. */
const FIRST = 24;
/** Episodes drawn on past one that comes near or gets focus, so the remote always has a next one. */
const AHEAD = 12;

/**
 * Which of a long season's episodes TV's list draws (from, to), as desktop's season row does (#397, #436): a stretch
 * around the one it opens at, growing as the gap before or after it comes within a screen of view (a held remote's
 * scroll, a wheel) and as focus nears either end. It never shrinks while the same season shows. Each gap is as tall as
 * the episodes it stands for (`space`), so the list keeps its length and the scrollbar its place.
 */
function useEpisodeWindow(list: RefObject<HTMLDivElement | null>, key: string, count: number, anchor: number) {
  const first = (): [number, number] => {
    if (count <= WHOLE) return [0, count];
    const from = Math.max(0, Math.min(anchor - 8, count - FIRST));
    return [from, from + FIRST];
  };
  const [state, setState] = useState(() => ({ key, range: first() }));
  const range = state.key === key ? state.range : first();
  if (state.key !== key) setState({ key, range });
  const [from, to] = range;
  const grow = (i: number) =>
    setState((s) => {
      const [a, b] = s.key === key ? s.range : range;
      const next: [number, number] = [Math.min(a, Math.max(0, i - AHEAD)), Math.max(b, Math.min(count, i + AHEAD + 1))];
      return next[0] === a && next[1] === b && s.key === key ? s : { key, range: next };
    });
  // From one row's top to the next's (the row and the list's gap), measured once two are drawn.
  const [pitch, setPitch] = useState<{ row: number; gap: number }>();
  useLayoutEffect(() => {
    if (pitch || to - from >= count) return;
    const [a, b] = list.current?.querySelectorAll<HTMLElement>(".tv-episode") ?? [];
    if (a && b) setPitch({ row: b.offsetTop - a.offsetTop, gap: b.offsetTop - a.offsetTop - a.offsetHeight });
  }, [pitch, from, to, count, list]);
  const space = (n: number) => (pitch ? n * pitch.row - pitch.gap : 0);

  useEffect(() => {
    const root = list.current;
    if (!root || !pitch || (from === 0 && to >= count)) return;
    // The episode at the near edge of the screen, from where the scroll stands.
    const at = (y: number) => Math.floor((y - (root.firstElementChild as HTMLElement).offsetTop) / pitch.row);
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (!e.isIntersecting) continue;
          const before = (e.target as HTMLElement).dataset.gap === "before";
          grow(Math.max(0, Math.min(count - 1, at(before ? root.scrollTop : root.scrollTop + root.clientHeight))));
        }
      },
      { root, rootMargin: "100% 0px" },
    );
    // Watched afresh after each change, so a gap still in view grows the stretch again.
    for (const gap of root.querySelectorAll(".tv-episode-gap")) io.observe(gap);
    return () => io.disconnect();
    // `grow` is new each render; what it reads is in these.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list, key, from, to, count, pitch]);

  const focused = (e: FocusEvent) => {
    const at = Number((e.target as HTMLElement).closest<HTMLElement>("[data-slot]")?.dataset.slot ?? -1);
    if (at >= 0 && (at < from + 3 || at >= to - 3)) grow(at);
  };
  return { from, to, pitch: pitch?.row, space, focused };
}

/**
 * Cast, scores and the facts, full screen; an anime's own details (rankings, characters, its facts, tags) under them.
 * Focus starts on the first of the cast, who open their pages; with nobody to open, on the text itself. Up and down
 * read on through what's below the cast, which has nothing to press.
 */
function DetailsPanel({ meta }: { meta: Meta }) {
  const ref = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const { data: ratings } = useRatings(meta.type, meta.id);
  const readOnlyRatings = useMemo(() => (ratings ? { ...ratings, links: undefined } : undefined), [ratings]);
  const hasCast = !!meta.cast?.length;
  // The first face takes focus (TitleDetails draws the cast, so it's marked here).
  useLayoutEffect(() => {
    body.current?.querySelector<HTMLElement>(".person-open")?.setAttribute("data-nav-default", "");
  }, [meta]);
  return (
    <div className="tv-panel tv-sources tv-details" ref={ref} data-nav-scope role="dialog" aria-label="Details">
      <header className="tv-sources-head">
        <h2 className="tv-heading">{meta.name}</h2>
        <p className="tv-sources-sub">Details</p>
      </header>
      <div
        ref={body}
        className="tv-scroll tv-sources-list tv-details-body"
        data-nav-scroll="center"
        tabIndex={hasCast ? undefined : 0}
        data-nav-default={hasCast ? undefined : true}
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
        <div className="tv-details-lead">
          <Facts
            facts={[
              ...titleFacts(meta, [formatRuntime(meta.runtime)]),
              ...(meta.certification ? [<AgeRatingBadge key="rated" certification={meta.certification} />] : []),
            ]}
          >
            <FormatBadges type={meta.type} videoId={meta.type === "movie" ? meta.id : undefined} />
          </Facts>
          <ScoreRow ratings={readOnlyRatings} />
        </div>
        <TitleDetails meta={meta} links={false} />
        <TvAnimeDetails id={meta.id} name={meta.name} />
      </div>
    </div>
  );
}

function SourcesPanel({
  type,
  videoId,
  subtitle,
  onPick,
}: {
  type: ContentType;
  videoId: string;
  subtitle: string;
  onPick: (s: RankedStream) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  return (
    <div className="tv-panel tv-sources" ref={ref} data-nav-scope role="dialog" aria-label="Sources">
      <header className="tv-sources-head">
        <h2 className="tv-heading">Choose a Source</h2>
        <p className="tv-sources-sub">{subtitle}</p>
      </header>
      <div className="tv-scroll tv-sources-list" data-nav-scroll="center">
        <StreamList type={type} videoId={videoId} onPick={onPick} tv />
      </div>
    </div>
  );
}

/** Collection & More Like This rails in TV mode so title pages never dead-end. */
function SimilarPanel({ meta }: { meta: Meta }) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const collection = useCollection(meta.details?.collection?.id);
  const recommended = useRecommend(meta.type, meta.id);
  const more = useBrowseVisible(recommended.data)?.filter((m) => m.id !== meta.id) ?? [];
  const colItems = collection.data && collection.data.length >= 2 ? collection.data : [];
  const loading = recommended.isPending || (meta.details?.collection != null && collection.isPending);

  return (
    <div className="tv-panel tv-sources tv-similar" ref={ref} data-nav-scope role="dialog" aria-label="More Like This">
      <header className="tv-sources-head">
        <h2 className="tv-heading">{meta.name}</h2>
        <p className="tv-sources-sub">More Like This</p>
      </header>
      <div className="tv-scroll tv-sources-list tv-similar-list" data-nav-scroll="start">
        {loading && !colItems.length && !more.length && <TvSkeletonRail shape="poster" />}
        {colItems.length > 0 && meta.details?.collection && (
          <TvRail title={meta.details.collection.name}>
            {colItems.map((item) => (
              <TvCard key={item.id} item={item} shape="poster" />
            ))}
          </TvRail>
        )}
        {more.length > 0 && (
          // Named only beside the collection's rail: alone, the panel's heading says it already.
          <TvRail title={colItems.length > 0 ? "More Like This" : undefined}>
            {more.map((item) => (
              <TvCard key={item.id} item={item} shape="poster" />
            ))}
          </TvRail>
        )}
        {!loading && !colItems.length && !more.length && (
          <EmptyState variant="tv">No related titles to show yet.</EmptyState>
        )}
      </div>
    </div>
  );
}
