import { Tabs, TabsIndicator, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { createContext, memo, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { useBackdropTrailer } from "../../BackdropTrailer";
import { useBatchDownload } from "../../BatchDownload";
import { BrandIcon } from "../../BrandIcon";
import { cardMenu } from "../../CardMenu";
import { DownloadButton } from "../../DownloadButton";
import { EdgeBlur } from "../../EdgeBlur";
import { Img } from "../../Img";
import { PlaylistTray } from "../../library/PlaylistTray";
import { preloadPlayerNow } from "../../PlayerLayer";
import { TitleLogo } from "../../TitleLogo";
import { useEpisodeRatings } from "../../title/EpisodeRatings";
import { playExtra } from "../../title/ExtrasShelf";
import { useLibraryToggle } from "../../title/LibraryButton";
import { PlaylistChecklist, usePlaylistChecklist } from "../../title/PlaylistChecklist";
import { preloadSourcesOverlay, SourcePicker, useSourcePicker, type SourcePickerState } from "../../title/SourcePicker";
import { AgeRatingBadge } from "../../title/TitleDetails";
import { openTrailer, useTrailerOpen } from "../../Trailer";
import { EmptyState } from "../../ui/EmptyState";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "../../ui/Popover";
import { createTooltipController, Tip, Tooltip, TooltipArrow, TooltipContent, TooltipTrigger } from "../../ui/Tooltip";
import { cleanDescription, useAnimeDetails, type Anime, type AnimeCard, type EpisodeFlags } from "../../../lib/anime";
import { api } from "../../../lib/api";
import { extraKind, extraStills, genreLabel, useBrowseVisible, useListable } from "../../../lib/catalog";
import { formatRemaining, formatRuntime } from "../../../lib/format";
import { useLocale, useT } from "../../../lib/i18n";
import { episodeEntry, seasonsOf } from "../../../lib/library";
import { loadCoordinator, prefetchStreams, TIER, useCollection, useRecommend } from "../../../lib/net";
import { trailerFor } from "../../../lib/playback";
import { useNavigation } from "../../../lib/router";
import { setPrefs, useEpisodeLayout, usePrefs } from "../../../lib/settings";
import type { ContentType, EpisodeLayout, Extra, Meta, MetaPreview, Progress, Video } from "../../../lib/types";
import { cardArtUrl, sizedArt, useCardIntent } from "../../../lib/ui";
import { useHorizontalWindow, useVerticalWindow } from "../../../lib/ui/windowing";
import { EpisodeGrid, EpisodeLayoutSwitch } from "../../../desk/EpisodeGrid";
import { AnimatedSwap, EpisodeSearch } from "../../../desk/EpisodeTools";
import { reduced } from "../../../desk/motion";
import { DeskRatingsOverlay } from "../../../desk/RatingsOverlay";
import { Poster as DeskPoster, ProgressLine } from "../../../desk/Rows";
import { SeasonChooser, type SeasonOption } from "../../../desk/SeasonChooser";
import { IconBack, IconCheck, IconChevronRight, IconClose, IconMuted, IconPlay, IconPlayRing, IconPlus, IconSound, IconSources } from "../../../phone/icons";
import { Poster as PhonePoster } from "../../../phone/Rows";
import { useSheetSettled } from "../../../phone/sheetSettled";
import { NO_VIDEOS, buildAnimeRichFacts, dateLine, episodeTiming, formatRankingText, useAnimeRecommendations, useSheetCount, type EpisodeFlagGetter } from "./titleModel";

export type SurfaceMode = "desk" | "phone";
const SurfaceModeCtx = createContext<SurfaceMode>("desk");
const useMode = (mode?: SurfaceMode) => {
  const ctx = useContext(SurfaceModeCtx);
  return mode ?? ctx;
};

export function useSurfaceShell(trailerId: string | undefined, active: boolean) {
  const [sheets, onSheet] = useSheetCount();
  const trailerOpen = useTrailerOpen();
  const trailer = useBackdropTrailer(trailerId, { active, paused: sheets > 0 || !!trailerOpen });
  return { onSheet, trailer, picker: useSourcePicker(onSheet) };
}

export const SeasonDownloadGlyph = () => <svg width="27" height="27" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden><path d="M12 3.5v10.5M7.5 9.5l4.5 4.5 4.5-4.5M4 17.5h16M6.5 20.5h11" /></svg>;
const RATINGS_GRID_RECTS = [[1, 1, 1], [6, 1, 0.55], [11, 1, 1], [1, 6, 0.55], [6, 6, 1], [11, 6, 0.3], [1, 11, 1], [6, 11, 0.3], [11, 11, 0.55]] as const;
export const IconRatingsGrid = ({ size = 15 }: { size?: number }) => <svg width={size} height={size} viewBox="0 0 16 16" aria-hidden>{RATINGS_GRID_RECTS.map(([x, y, o], i) => <rect key={i} x={x} y={y} width="4" height="4" rx="1" fill="currentColor" opacity={o === 1 ? undefined : o} />)}</svg>;
export const PhoneChevron = () => <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden><path d="M2.5 5l4.5 4.5L11.5 5" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" /></svg>;
export const MediaButtons = ({ onClose, onBack }: { onClose: () => void; onBack?: () => void }) => {
  const t = useT();
  return (
    <div className="ps-media-buttons scheme-dark">
      {onBack && <button type="button" className="ps-round" aria-label={t("common.back")} onClick={onBack}><IconBack size={24} stroke={2.2} /></button>}
      <span className="ps-flex" />
      <button type="button" className="ps-round" aria-label={t("common.close")} onClick={onClose}><IconClose size={26} stroke={1.8} /></button>
    </div>
  );
};
export const CompactPlay = ({ label, disabled, onPlay, onPreload }: { label: string; disabled?: boolean; onPlay: () => void; onPreload?: () => void }) => (
  <button type="button" className="dk-t-btn dk-t-btn-white dk-t-play-sm" disabled={disabled} onPointerEnter={onPreload} onPointerDown={onPreload} onClick={onPlay}><IconPlay size={16} />{label}</button>
);
export const NextUp = ({ kicker, line, overview, children }: { kicker: string; line?: string; overview?: string; children?: ReactNode }) =>
  !line && !overview && !children ? null : <div className="dk-t-next"><p className="dk-t-next-kicker">{kicker}</p>{line && <p className="dk-t-next-line">{line}</p>}{children}{overview && <p className="dk-t-next-text">{overview}</p>}</div>;

export function PinnedBar({ anchor, name, children }: { anchor: RefObject<HTMLElement | null>; name: string; children: ReactNode }) {
  const [shown, setShown] = useState(false), bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = anchor.current, root = el?.closest<HTMLElement>(".dk-dlg-content");
    if (!el || !root) return;
    const h = bar.current?.firstElementChild?.getBoundingClientRect().height || 64;
    const io = new IntersectionObserver(([e]) => setShown(!e.isIntersecting && e.boundingClientRect.top < (e.rootBounds?.top ?? 0) + h), { root, rootMargin: `${-Math.round(h)}px 0px 0px 0px` });
    io.observe(el);
    return () => io.disconnect();
  }, [anchor]);
  return <div className="dk-t-pin" ref={bar} data-shown={shown || undefined} inert={!shown || undefined} aria-hidden={!shown || undefined}><div className="dk-t-pin-bar"><span className="dk-t-pin-name">{name}</span>{children}</div></div>;
}

export function useCardStrip(strip: RefObject<HTMLElement | null>) {
  const metrics = useCallback(() => {
    const s = strip.current, card = s?.querySelector<HTMLElement>(".dk-ep-card");
    if (!s || !card) return undefined;
    const cs = getComputedStyle(s), gap = parseFloat(cs.columnGap) || 0;
    return { s, gap, size: card.getBoundingClientRect().width + gap, pad: parseFloat(cs.paddingLeft) || 0 };
  }, [strip]);
  const alignTo = useCallback((el: HTMLElement) => { const m = metrics(); if (m) m.s.scrollLeft = Math.max(0, el.offsetLeft - m.pad); }, [metrics]);
  const page = useCallback((dir: 1 | -1) => {
    const m = metrics();
    if (!m) return;
    const max = Math.max(0, m.s.scrollWidth - m.s.clientWidth), per = Math.max(1, Math.floor((m.s.clientWidth - m.pad * 2 + m.gap) / m.size));
    m.s.scrollTo({ left: Math.min(max, Math.max(0, (Math.round(m.s.scrollLeft / m.size) + dir * per) * m.size)), behavior: reduced() ? "auto" : "smooth" });
  }, [metrics]);
  return { alignTo, page };
}

export const SurfaceNote = ({ mode, text, onClose, onBack }: { mode: SurfaceMode; text: string; onClose?: () => void; onBack?: () => void }) =>
  mode === "desk" ? <p className="dk-t-note">{text}</p> : <div className="ps-body"><MediaButtons onClose={onClose!} onBack={onBack} /><EmptyState>{text}</EmptyState></div>;

export function SurfaceSkeleton({ mode, art, lines = 5, onClose, onBack }: { mode: SurfaceMode; art?: string; lines?: number; onClose?: () => void; onBack?: () => void }) {
  const desk = mode === "desk", sk = desk ? "dk-sk" : "ps-sk";
  const info = (
    <div className={desk ? "dk-t-info" : "ps-info"}>
      <span className={`${sk} ${sk}-title`} /><span className={`${sk} ${sk}-line`} /><span className={`${sk} ${sk}-btn`} />
      {!desk && <span className={`${sk} ${sk}-btn`} />}
      {Array.from({ length: Math.max(1, lines - (desk ? 4 : 5)) }, (_, i) => <span key={i} className={`${sk} ${sk}-text`} />)}
      <span className={`${sk} ${sk}-text ${sk}-short`} />
    </div>
  );
  return (
    <div className={desk ? "dk-t" : "ps-body"} aria-busy>
      <div className={desk ? "dk-t-media scheme-dark" : "ps-media scheme-dark"}>
        {art && <Img className={desk ? "dk-t-art" : "ps-media-art"} src={art} alt="" loading="eager" />}
        {desk ? <EdgeBlur className="dk-t-media-blur" edge="bottom" layers={5} step={1.2} curve={1.65} /> : <MediaButtons onClose={onClose!} onBack={onBack} />}
      </div>
      {desk ? info : <div className="ps-scroll">{info}</div>}
    </div>
  );
}

const PhoneProgress = ({ fraction, className = "ph-progress" }: { fraction: number; className?: string }) =>
  fraction > 0 ? <span className={className} aria-hidden><i style={{ width: `${Math.round(Math.min(1, fraction) * 100)}%` }} /></span> : null;

export interface TitleSurfaceShellProps<T extends string> {
  mode: SurfaceMode; name: string; subtitle?: string; art?: string; artFallbacks?: string[]; logoSrc?: string; logos?: string[];
  trailer: { node: ReactNode; state: string; muted: boolean; replay: () => void; toggleMute: () => void };
  facts: ReactNode; scores?: ReactNode; airing?: ReactNode; playLabel: string; canPlay: boolean; playWait?: boolean; onPlay: () => void; onPlayIntent?: () => void;
  downloadBtn?: ReactNode; actions: ReactNode; synopsis?: string; phoneSynopsis?: string;
  resume?: { fraction: number; remaining: string; line?: string; overview?: string }; upNext?: { line?: string; overview?: string };
  credits: ReactNode; tabs: { id: T; label: string }[]; shownTab: T; tabDir: number; onPickTab: (tab: T) => void; tabBody: ReactNode;
  picker: SourcePickerState; onClose?: () => void; onBack?: () => void;
}

/** Shared outer shell for all 4 title views (Desk Show, Phone Show, Desk Anime, Phone Anime). */
export function TitleSurfaceShell<T extends string>(p: TitleSurfaceShellProps<T>) {
  const t = useT();
  const desk = p.mode === "desk", [logoFailed, setLogoFailed] = useState(false), actionRow = useRef<HTMLDivElement>(null), settled = useSheetSettled();
  useEffect(() => setLogoFailed(false), [p.logoSrc]);
  const logoShown = desk && !!p.logoSrc && !logoFailed;

  const warmPlay = useCallback(() => {
    preloadPlayerNow();
    p.onPlayIntent?.();
  }, [p.onPlayIntent]);
  const playBtn = (
    <button type="button" className={desk ? "dk-t-btn dk-t-btn-white" : "ps-btn ps-btn-white"} disabled={!p.canPlay} data-wait={desk && p.playWait ? true : undefined} onPointerEnter={desk ? warmPlay : undefined} onPointerDown={warmPlay} onClick={p.onPlay}>
      <IconPlay size={desk ? 24 : 27} />{p.playLabel}
    </button>
  );
  const media = (
    <div className={desk ? "dk-t-media scheme-dark" : "ps-media scheme-dark"}>
      {p.art && <Img className={desk ? "dk-t-art" : "ps-media-art"} src={p.art} fallbacks={p.artFallbacks} alt="" loading="eager" fetchPriority="high" />}
      {p.trailer.node}
      {desk ? <EdgeBlur className="dk-t-media-blur" edge="bottom" layers={5} step={1.2} curve={1.65} /> : <MediaButtons onClose={p.onClose!} onBack={p.onBack} />}
      {logoShown && <TitleLogo key={p.logoSrc} className="dk-t-logo" src={p.logoSrc!} logos={p.logos} backdrop={p.art} alt="" loading="eager" draggable={false} onFail={() => setLogoFailed(true)} />}
      <SurfaceTrailerMute mode={p.mode} state={p.trailer.state} muted={p.trailer.muted} onReplay={p.trailer.replay} onToggleMute={p.trailer.toggleMute} />
    </div>
  );
  const info = (
    <div className={desk ? "dk-t-info" : "ps-info"}>
      <h1 className={desk ? (logoShown ? "dk-sr" : "dk-t-name") : "ps-title"}>{p.name}</h1>
      {p.subtitle && <p className={desk ? "dk-t-subname" : "ps-subtitle"}>{p.subtitle}</p>}
      {p.facts}{p.scores}{p.airing}
      {desk ? (
        <>
          <div className="dk-t-action-row" ref={actionRow}><div className="dk-t-buttons">{playBtn}{p.downloadBtn}</div>{p.actions}</div>
          <div className="dk-t-meta-grid">
            <div className="dk-t-meta-main">
              <SurfaceSynopsis mode="desk" text={p.synopsis} />
              {(p.resume || p.upNext) && (
                <NextUp kicker={p.resume ? t("detail.continueWatching") : t("player.upNext")} line={(p.resume ?? p.upNext)?.line} overview={(p.resume ?? p.upNext)?.overview}>
                  {p.resume && <div className="dk-t-resume-bar"><ProgressLine fraction={p.resume.fraction} /><span>{p.resume.remaining}</span></div>}
                </NextUp>
              )}
            </div>
            <div className="dk-t-meta-side">{p.credits}</div>
          </div>
        </>
      ) : (
        <>
          {playBtn}{p.downloadBtn}
          {p.resume && <div className="ps-resume">{p.resume.line && <p className="ps-resume-title">{p.resume.line}</p>}<div className="ps-resume-bar"><PhoneProgress fraction={p.resume.fraction} className="ph-progress ps-progress" /><span>{p.resume.remaining}</span></div></div>}
          {!p.resume && p.upNext?.line && <p className="ps-resume-title ps-up-next">{p.upNext.line}</p>}
          <SurfaceSynopsis mode="phone" text={p.phoneSynopsis ?? p.synopsis} />
          {p.credits}
        </>
      )}
    </div>
  );
  const tabsNode = desk ? (
    <Tabs className="dk-t-tabs" value={p.shownTab} onValueChange={(v) => v && p.onPickTab(v as T)}>
      <TabsList className="dk-t-tablist" aria-label={t("detail.aboutTitle")}><TabsIndicator className="dk-t-tab-mark" />{p.tabs.map((tab) => <TabsTab key={tab.id} value={tab.id} className="dk-t-tab">{tab.label}</TabsTab>)}</TabsList>
      <TabsPanel value={p.shownTab} className="dk-t-panel"><AnimatedSwap activeKey={p.shownTab} dir={p.tabDir}>{p.tabBody}</AnimatedSwap></TabsPanel>
    </Tabs>
  ) : (
    <>
      <nav className="ps-tabs" role="tablist">{p.tabs.map((tab) => <button key={tab.id} type="button" role="tab" aria-selected={tab.id === p.shownTab} onClick={() => p.onPickTab(tab.id)}>{tab.label}</button>)}</nav>
      <div className="ps-tab-body">{settled && p.tabBody}</div>
    </>
  );

  return (
    <SurfaceModeCtx.Provider value={p.mode}>
      <div className={desk ? "dk-t" : "ps-body"}>
        {desk && <PinnedBar anchor={actionRow} name={p.name}><CompactPlay label={p.playLabel} disabled={!p.canPlay} onPlay={p.onPlay} onPreload={warmPlay} /></PinnedBar>}
        {media}
        {desk ? <>{info}{tabsNode}</> : <div className="ps-scroll">{info}{p.actions}{tabsNode}</div>}
        <SourcePicker picker={p.picker} />
      </div>
    </SurfaceModeCtx.Provider>
  );
}

export function SurfaceAction({ mode: m, label, onClick, pressed, disabled, wait, title, intent, children }: { mode?: SurfaceMode; label: ReactNode; onClick: () => void; pressed?: boolean; disabled?: boolean; wait?: boolean; title?: string; intent?: ReturnType<typeof useCardIntent>; children: ReactNode }) {
  const mode = useMode(m), cls = mode === "desk" ? "dk-t-action" : "ps-action";
  const btn = <button type="button" className={cls} aria-pressed={pressed} disabled={disabled} data-wait={(mode === "desk" && wait) || undefined} {...(!disabled ? intent : undefined)} onClick={onClick}><span className={`${cls}-glyph`}>{children}</span><span className={`${cls}-label`}>{label}</span></button>;
  return mode === "desk" ? <Tip content={title} multiline side="top" disabled={disabled}>{btn}</Tip> : btn;
}

export function SurfaceListAction({ mode: m, item }: { mode?: SurfaceMode; item: MetaPreview }) {
  const t = useT();
  const mode = useMode(m), [open, setOpen] = useState(false);
  const { inLibrary } = useLibraryToggle(item), { inAny } = usePlaylistChecklist(item), saved = !!inLibrary || inAny;
  const glyph = saved ? <IconCheck size={28} stroke={1.6} /> : <IconPlus size={28} stroke={1.5} />, label = saved ? t("detail.added") : t("detail.addToList");
  return mode === "desk" ? (
    <PopoverRoot>
      <PopoverTrigger className="dk-t-action" aria-pressed={saved}><span className="dk-t-action-glyph">{glyph}</span><span className="dk-t-action-label">{label}</span></PopoverTrigger>
      <PopoverPopup sideOffset={8} align="center" collisionPadding={12} className="playlist-menu"><p className="playlist-menu-title">{t("detail.addToList")}</p><PlaylistChecklist item={item} look="popover" withLibrary /></PopoverPopup>
    </PopoverRoot>
  ) : <><SurfaceAction mode="phone" label={label} pressed={saved} onClick={() => setOpen(true)}>{glyph}</SurfaceAction><PlaylistTray item={item} open={open} onClose={() => setOpen(false)} /></>;
}

export function SurfaceSynopsis({ mode: m, text }: { mode?: SurfaceMode; text?: string }) {
  const [open, setOpen] = useState(false), mode = useMode(m);
  return text ? <p className={mode === "desk" ? "dk-t-synopsis" : "ps-synopsis"} data-open={open || undefined} onClick={() => setOpen(true)}>{text}</p> : null;
}

export function SurfaceTrailerMute({ mode: m, state, muted, onReplay, onToggleMute }: { mode?: SurfaceMode; state: string; muted: boolean; onReplay: () => void; onToggleMute: () => void }) {
  const t = useT();
  const desk = useMode(m) === "desk";
  if (state === "idle") return null;
  const label = state === "ended" ? t("detail.replayTrailer") : muted ? t("detail.unmuteTrailer") : t("detail.muteTrailer");
  const btn = <button type="button" className={desk ? "dk-round dk-t-mute" : "ps-mute"} aria-label={label} onClick={state === "ended" ? onReplay : onToggleMute}>{muted || state === "ended" ? <IconMuted size={desk ? 18 : 16} /> : <IconSound size={desk ? 18 : 16} />}</button>;
  return desk ? <Tip content={label} side="left">{btn}</Tip> : btn;
}

export function SurfaceSeasonDownload({ mode: m, item, videos, season, part, label }: { mode?: SurfaceMode; item: MetaPreview; videos: Video[]; season?: number; part?: number; label: string }) {
  const t = useT();
  const mode = useMode(m), d = useBatchDownload({ item, videos, season, part });
  const c = 2 * Math.PI * 9;
  const text = d.active ? <>{t("detail.stop")}<br /><span className="tabular">{d.have}/{d.total}</span></> : d.all ? t("detail.downloaded") : d.failed > 0 ? <>{t("common.retry")}<br /><span className="tabular">{t("detail.retryFailedCount", { count: d.failed })}</span></> : <>{t("detail.download")}<br />{label}</>;
  return (
    <SurfaceAction mode={mode} label={text} pressed={d.active || d.all} disabled={d.disabled && !d.active} title={d.title} onClick={d.toggle}>
      {d.active ? (
        <svg className="download-ring" data-state="downloading" width="24" height="24" viewBox="0 0 24 24" aria-hidden>
          <circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
          <circle className="download-ring-fill" cx="12" cy="12" r="9" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - d.fraction)} transform="rotate(-90 12 12)" />
          <rect x="9.25" y="9.25" width="5.5" height="5.5" rx="1" fill="currentColor" />
        </svg>
      ) : d.all ? <IconCheck size={24} stroke={2.2} /> : <SeasonDownloadGlyph />}
    </SurfaceAction>
  );
}

export const SurfaceCreditRow = ({ desk, label, open, children }: { desk: boolean; label: string; open?: boolean; children: ReactNode }) => (
  <p data-open={(!desk && open) || undefined}>{desk ? <><span className="dk-t-credit-label">{label}</span><span>{children}</span></> : <>{label}: {children}</>}</p>
);

export function SurfaceFacts({ mode: m, item, meta, continuousAnime = false, scored }: { mode?: SurfaceMode; item: MetaPreview; meta?: Meta; continuousAnime?: boolean; scored?: boolean }) {
  const t = useT();
  const mode = useMode(m), year = item.releaseInfo?.match(/\d{4}/)?.[0];
  let size: string | undefined;
  if (item.type === "series" && meta) {
    const seasons = seasonsOf(meta).filter((s) => s > 0);
    if (!continuousAnime && seasons.length > 1) size = t("media.seasons", { count: seasons.length });
    else { const eps = meta.videos.filter((v) => v.season > 0).length; size = eps ? t("media.episodes", { count: eps }) : undefined; }
  } else if (item.type === "movie") size = formatRuntime(meta?.runtime);
  const cert = meta?.certification ?? item.certification;
  if (mode === "desk" && !year && !cert && !size) return null;
  return (
    <p className={mode === "desk" ? "dk-t-facts" : "ps-facts"}>
      {year && <span>{year}</span>}
      {mode === "desk" ? cert && <span className="dk-t-age">{cert}</span> : <AgeRatingBadge certification={cert} />}
      {size && <span>{size}</span>}
      {mode === "phone" && item.imdbRating && !scored && <span className="ps-fact-badge">{t("detail.imdbScoreBadge", { score: item.imdbRating })}</span>}
    </p>
  );
}

export function SurfaceCredits({ mode: m, meta, series, genres }: { mode?: SurfaceMode; meta?: Meta; series: boolean; genres?: string[] }) {
  const t = useT();
  const { navigate } = useNavigation(), [all, setAll] = useState(false), desk = useMode(m) === "desk";
  const cast = meta?.cast ?? [], crew = meta?.director ?? [], showGenres = desk && !!genres?.length;
  if (!cast.length && !crew.length && !showGenres) return null;
  const ids = new Map((meta?.people ?? []).filter((p) => p.tmdbId).map((p) => [p.name, p.tmdbId!])), cap = desk ? 5 : 3;
  const names = (list: string[]) => list.map((name, i) => {
    const pid = ids.get(name);
    return <span key={name}>{i > 0 && ", "}{pid ? <button type="button" className={desk ? "dk-t-person" : "ps-credit-name"} onClick={() => navigate({ name: "person", id: pid, title: name })}>{name}</button> : name}</span>;
  });
  const crewRole = series ? (crew.length > 1 ? t("detail.creators") : t("detail.creator")) : crew.length > 1 ? t("detail.directors") : t("detail.director");
  const moreBtn = !all && cast.length > cap && <button type="button" className={desk ? "dk-t-more" : "ps-credit-more"} onClick={() => setAll(true)}>{desk ? t("detail.more") : t("detail.moreCompact")}</button>;
  return (
    <div className={desk ? "dk-t-credits" : "ps-credits"}>
      {cast.length > 0 && <SurfaceCreditRow desk={desk} label={t("detail.cast")} open={all}>{names(all ? cast : cast.slice(0, cap))}{moreBtn}</SurfaceCreditRow>}
      {crew.length > 0 && <SurfaceCreditRow desk={desk} label={crewRole}>{names(crew.slice(0, 3))}</SurfaceCreditRow>}
      {showGenres && <SurfaceCreditRow desk label={t("browse.genres")}>{genres!.slice(0, 4).map((g) => genreLabel(g, t)).join(", ")}</SurfaceCreditRow>}
    </div>
  );
}

export function SurfaceTrailers({ mode: m, item, meta, animeTrailer }: { mode?: SurfaceMode; item?: MetaPreview; meta?: Meta; animeTrailer?: { name: string; imdbId?: string; ytId: string; art?: string } }) {
  const t = useT();
  const mode = useMode(m), p = mode === "desk" ? "dk-t" : "ps";
  const main = !animeTrailer && item && meta?.trailerYtId ? trailerFor(item.name, item.id, meta) : undefined;
  const rows: { key: string; name: string; art?: string; fallbacks?: string[]; onClick: () => void }[] = animeTrailer
    ? [{ key: "anime", name: t("detail.trailerFor", { title: animeTrailer.name }), art: animeTrailer.art, onClick: () => openTrailer({ name: animeTrailer.name, imdbId: animeTrailer.imdbId, ytId: animeTrailer.ytId, ytFrom: "AniList" }) }]
    : [
        ...(main && item ? [{ key: "main", name: t("detail.trailerFor", { title: item.name }), art: cardArtUrl(item.background, "landscape"), onClick: () => openTrailer(main) }] : []),
        ...((meta?.extras ?? []) as Extra[]).map((e) => { const stills = extraStills(e); return { key: e.key, name: `${extraKind(e.kind, t)}: ${e.name}`, art: stills[0], fallbacks: stills.slice(1), onClick: () => playExtra(e) }; }),
      ];
  return (
    <div className={`${p}-trailers`}>
      {rows.map((r) => (
        <button key={r.key} type="button" className={`${p}-trailer`} onClick={r.onClick}>
          <span className={`${p}-trailer-still scheme-dark`}>{r.art && <Img src={r.art} fallbacks={r.fallbacks} alt="" loading="lazy" />}<span className={mode === "desk" ? "dk-ep-play" : "ps-trailer-play"} aria-hidden><IconPlayRing size={44} /></span></span>
          <span className={`${p}-trailer-name`}>{r.name}</span>
        </button>
      ))}
    </div>
  );
}

export function SurfacePosterGrid({ mode: m, items }: { mode?: SurfaceMode; items?: readonly MetaPreview[] }) {
  const desk = useMode(m) === "desk", Poster = desk ? DeskPoster : PhonePoster;
  return <div className={desk ? "dk-t-grid" : "ps-grid"}>{items ? items.map((x) => <Poster key={`${x.type}:${x.id}`} item={x} />) : Array.from({ length: desk ? 10 : 9 }, (_, i) => <span key={i} className={desk ? "dk-poster dk-skeleton" : "ph-poster ph-skeleton"} aria-hidden />)}</div>;
}

export function SurfaceMoreLikeThis({ mode: m, type, id }: { mode?: SurfaceMode; type: ContentType; id: string }) {
  const t = useT();
  const mode = useMode(m), { data, isError } = useRecommend(type, id), visible = useBrowseVisible(useListable(data));
  const items = useMemo(() => (visible ?? []).filter((x) => x.id !== id), [visible, id]);
  return isError || (data && !items.length) ? <p className={mode === "desk" ? "dk-t-empty" : "ps-empty"}>{t("detail.noSimilarFound")}</p> : <SurfacePosterGrid mode={mode} items={data ? items : undefined} />;
}

export const SurfaceCollectionGrid = ({ mode: m, id, current }: { mode?: SurfaceMode; id: number; current: string }) => (
  <SurfacePosterGrid mode={m} items={useListable(useCollection(id).data)?.filter((x) => x.id !== current)} />
);

export function SurfaceAnimeMore({ mode: m, anime, franchiseCards }: { mode?: SurfaceMode; anime: Anime; franchiseCards?: AnimeCard[] }) {
  const t = useT();
  const desk = useMode(m) === "desk", { navigate } = useNavigation(), { title, combined } = useAnimeRecommendations(anime, franchiseCards);
  if (!combined.length) return <p className={desk ? "dk-t-empty" : "ps-empty"}>{t("detail.noSimilarFound")}</p>;
  return (
    <div className={desk ? "dk-t-grid" : "ps-grid"}>
      {combined.map((x) => {
        const name = title(x.title), art = cardArtUrl(x.coverImage.extraLarge ?? x.coverImage.large, "poster");
        return <button key={x.id} type="button" className={desk ? "dk-poster scheme-dark" : "ph-poster scheme-dark"} data-origin="4" aria-label={name} onClick={() => navigate({ name: "anime-detail", id: x.id, preview: x })}>{art ? <Img src={art} alt="" loading="lazy" decoding="async" draggable={false} /> : <span className={desk ? "dk-poster-name" : "ph-poster-name"}>{name}</span>}</button>;
      })}
    </div>
  );
}

export const PhoneLayoutSwitch = ({ layout, onChange }: { layout: EpisodeLayout; onChange: (next: EpisodeLayout) => void }) => {
  const t = useT();
  return (
    <div className="ps-layout" role="radiogroup" aria-label={t("detail.episode.layout")}>
      <button type="button" role="radio" aria-checked={layout === "row"} aria-label={t("detail.episode.sideBySide")} onClick={() => onChange("row")}><svg width="20" height="20" viewBox="0 0 20 20" aria-hidden><rect x="2" y="5" width="7" height="10" rx="2" fill="currentColor" /><rect x="11" y="5" width="7" height="10" rx="2" fill="currentColor" opacity="0.55" /></svg></button>
      <button type="button" role="radio" aria-checked={layout === "list"} aria-label={t("detail.episode.listed")} onClick={() => onChange("list")}><svg width="20" height="20" viewBox="0 0 20 20" aria-hidden><rect x="2" y="3.5" width="16" height="5.5" rx="1.8" fill="currentColor" /><rect x="2" y="11" width="16" height="5.5" rx="1.8" fill="currentColor" opacity="0.55" /></svg></button>
    </div>
  );
};

const DeskEpTools = ({ meta, video, slotCls, size, label, onSources }: { meta: Meta; video?: Video; slotCls?: string; size: number; label: string; onSources?: () => void }) => {
  const t = useT();
  const srcIntent = useCardIntent(() => {
    preloadSourcesOverlay();
    if (!loadCoordinator.shouldShed(TIER.bestEffort)) {
      const ty = video ? "series" : meta.type;
      const vid = video ? video.id : meta.id;
      void prefetchStreams(ty, vid).catch(() => {});
    }
  }, 90);
  return (
    <span className={slotCls ? `dk-ep-dl-slot ${slotCls}` : "dk-ep-dl-slot"}>
      <DownloadButton item={meta} video={video} className="dk-ep-dl" size={size} />
      {onSources && <Tip content={t("detail.chooseSource")} side="top"><button type="button" className="dk-ep-src" aria-label={label} {...srcIntent} onClick={onSources}><IconSources size={size} /></button></Tip>}
    </span>
  );
};
const EpBadges = ({ desk, flag }: { desk: boolean; flag?: EpisodeFlags }) => {
  const t = useT();
  return (
    <>{flag?.filler && <span className={desk ? "dk-ep-badge" : "ps-ep-badge"} data-kind={desk ? "filler" : undefined}>{t("anime.filler")}</span>}{flag?.recap && <span className={desk ? "dk-ep-badge" : "ps-ep-badge"} data-kind={desk ? "recap" : undefined}>{t("anime.recap")}</span>}</>
  );
};
const DeskStillOverlay = ({ s, card }: { s: ReturnType<typeof episodeTiming>; card: boolean }) => {
  const t = useT();
  return (
    <>
      {s.playable ? (
        <><span className="dk-ep-play dk-ep-play-hover" aria-hidden><IconPlayRing size={card ? 40 : 34} /></span>{s.soon && s.shortDate ? <span className="dk-ep-soon">{card ? t("detail.airsDate", { date: s.shortDate }) : s.shortDate}</span> : s.timeLabel && <span className="dk-ep-runtime tabular" aria-hidden><IconPlay size={card ? 10 : 9} />{s.timeLabel}</span>}</>
      ) : <span className="dk-ep-soon">{card ? (s.shortDate ? t("detail.comingDate", { date: s.shortDate }) : t("anime.upcoming")) : (s.shortDate ?? t("detail.tba"))}</span>}
      {s.watched && <span className="dk-ep-watched" aria-label={t("detail.episode.watched")}><IconCheck size={12} stroke={3} /></span>}
      {s.inProgress && <ProgressLine fraction={s.fraction} />}
    </>
  );
};

export function SurfaceMoviePartRow({ mode: m, anime, meta, label, runtime, fallbackBg, playable, onPlay, onSources }: { mode?: SurfaceMode; anime: Anime; meta?: Meta; label: string; runtime?: string; fallbackBg?: string; playable: boolean; onPlay: () => void; onSources?: () => void }) {
  const t = useT();
  const desk = useMode(m) === "desk", desc = anime.description ? cleanDescription(anime.description)[0] : undefined;
  const img = <Img src={anime.bannerImage ?? fallbackBg} fallbacks={[anime.coverImage.extraLarge ?? ""].filter(Boolean)} alt="" loading="lazy" />;
  return !desk ? (
    <ol className="ps-episode-list"><li className="ps-episode">
      <div className="ps-episode-head">
        <button type="button" className="ps-episode-still scheme-dark" aria-label={t("detail.playTitle", { title: label })} disabled={!playable} onClick={onPlay}>{img}{playable && <span className="ps-episode-play" aria-hidden><IconPlayRing size={34} /></span>}</button>
        <div className="ps-episode-name"><strong>{label}</strong><span>{[runtime, anime.seasonYear].filter(Boolean).join(" · ")}</span></div>
        {playable && meta && <DownloadButton item={meta} className="ps-episode-dl" size={22} />}
      </div>
      {desc && <p className="ps-episode-text">{desc}</p>}
    </li></ol>
  ) : (
    <ol className="dk-ep-list"><li className="dk-ep">
      <button type="button" className="dk-ep-main" aria-label={t("detail.playTitle", { title: label })} disabled={!playable} onClick={onPlay}>
        <span className="dk-ep-row-num tabular">1</span>
        <span className="dk-ep-row-still scheme-dark">{img}{playable && <><span className="dk-ep-play dk-ep-play-hover" aria-hidden><IconPlayRing size={34} /></span>{anime.duration && <span className="dk-ep-runtime tabular" aria-hidden><IconPlay size={9} />{anime.duration}m</span>}</>}</span>
        <span className="dk-ep-body"><span className="dk-ep-name"><strong>{label}</strong></span>{desc && <span className="dk-ep-text">{desc}</span>}{anime.seasonYear && <span className="dk-ep-date tabular">{anime.seasonYear}</span>}</span>
      </button>
      {playable && meta && <DeskEpTools meta={meta} size={18} label={t("detail.sourcesForTitle", { title: label })} onSources={onSources} />}
    </li></ol>
  );
}

export interface EpisodeCollectionProps {
  mode: SurfaceMode; meta?: Meta; episodes: Video[]; numbers?: Map<string, number>; progress: Map<string, Progress>;
  upNextId?: string; flagFor?: EpisodeFlagGetter; runtime?: string; fallbackBg?: string; pendingCheck?: boolean;
  onPlay: (v: Video) => void; onSources?: (v: Video) => void;
}

const renderEpisodeItems = (props: EpisodeCollectionProps, visible: Video[], variant: "card" | "row") =>
  visible.map((v) => <SurfaceEpisodeItem key={v.id} variant={variant} mode={props.mode} meta={props.meta} video={v} number={props.numbers?.get(v.id) ?? v.episode} runtime={props.runtime} progress={props.progress.get(v.id)} isUpNext={v.id === props.upNextId} flag={props.flagFor?.(v)} fallbackBg={props.fallbackBg} pendingCheck={!!props.pendingCheck} onPlay={props.onPlay} onSources={props.onSources} />);

export function SurfaceEpisodeStrip(props: EpisodeCollectionProps) {
  const t = useT();
  const desk = props.mode === "desk", strip = useRef<HTMLOListElement>(null), measureRaf = useRef(0);
  const upNextIndex = useMemo(() => (props.upNextId ? Math.max(0, props.episodes.findIndex((v) => v.id === props.upNextId)) : 0), [props.episodes, props.upNextId]);
  const win = useHorizontalWindow(strip, props.episodes.length, { initialIndex: upNextIndex, estimateWidth: desk ? 264 : 230, estimateGap: desk ? 14 : 12 });
  const [ends, setEnds] = useState({ start: true, end: true });
  const measure = useCallback(() => {
    const s = strip.current;
    if (!s) return;
    const start = s.scrollLeft <= 2, end = s.scrollLeft + s.clientWidth >= s.scrollWidth - 2;
    setEnds((e) => (e.start === start && e.end === end ? e : { start, end }));
  }, []);
  const handleScroll = useCallback(() => {
    win.onScroll();
    if (desk && !measureRaf.current) measureRaf.current = requestAnimationFrame(() => { measureRaf.current = 0; measure(); });
  }, [measure, desk, win.onScroll]);
  useEffect(() => () => cancelAnimationFrame(measureRaf.current), []);
  const { alignTo, page } = useCardStrip(strip);
  useLayoutEffect(() => {
    const el = strip.current?.querySelector<HTMLElement>("[data-up-next]");
    if (desk) { if (el) alignTo(el); measure(); } else if (el && strip.current) strip.current.scrollLeft = el.offsetLeft - 12;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const s = strip.current;
    if (!desk || !s) return;
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(s);
    return () => ro.disconnect();
  }, [measure, desk, props.episodes]);

  const listEl = (
    <ol className={desk ? "dk-ep-strip" : "ps-ep-strip"} ref={strip} onScroll={handleScroll}>
      {win.leadPx > 0 && <li data-spacer aria-hidden style={{ flex: "none", width: win.leadPx }} />}
      {renderEpisodeItems(props, win.active ? props.episodes.slice(win.start, win.end) : props.episodes, "card")}
      {win.trailPx > 0 && <li data-spacer aria-hidden style={{ flex: "none", width: win.trailPx }} />}
    </ol>
  );
  return !desk ? listEl : (
    <div className="dk-strip-wrap dk-ep-strip-wrap">
      {listEl}
      {!ends.start && <button type="button" className="dk-pager dk-pager-back" aria-label={t("detail.episode.scrollBack")} tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(-1); }}><IconChevronRight size={22} stroke={2.4} /></button>}
      {!ends.end && <button type="button" className="dk-pager" aria-label={t("detail.episode.scrollForward")} tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(1); }}><IconChevronRight size={22} stroke={2.4} /></button>}
    </div>
  );
}

export function SurfaceEpisodeList(props: EpisodeCollectionProps) {
  const desk = props.mode === "desk", listRef = useRef<HTMLOListElement>(null);
  const win = useVerticalWindow(listRef, props.episodes.length, { estimateRowHeight: desk ? 132 : 148 });
  return (
    <ol className={desk ? "dk-ep-list" : "ps-episode-list"} ref={listRef}>
      {win.topPx > 0 && <li data-spacer aria-hidden style={{ height: win.topPx }} />}
      {renderEpisodeItems(props, win.active ? props.episodes.slice(win.start, win.end) : props.episodes, "row")}
      {win.bottomPx > 0 && <li data-spacer aria-hidden style={{ height: win.bottomPx }} />}
    </ol>
  );
}

const SurfaceEpisodeItem = memo(function SurfaceEpisodeItem({
  variant, mode, meta, video: v, number, runtime, progress: p, isUpNext, flag, fallbackBg, pendingCheck, onPlay, onSources,
}: { variant: "card" | "row"; mode: SurfaceMode; meta?: Meta; video: Video; number: number; runtime?: string; progress?: Progress; isUpNext: boolean; flag?: EpisodeFlags; fallbackBg?: string; pendingCheck: boolean; onPlay: (v: Video) => void; onSources?: (v: Video) => void }) {
  const t = useT();
  const { locale } = useLocale();
  const desk = mode === "desk", card = variant === "card", [failed, setFailed] = useState(false);
  const s = episodeTiming(v, p, { meta, runtime, pendingCheck });
  const still = v.thumbnail ? sizedArt(v.thumbnail, card ? "w500" : "w300") : fallbackBg;
  const fallback = fallbackBg ?? (meta ? cardArtUrl(meta.background, "landscape") : undefined);
  const menuProps = meta && s.playable ? cardMenu(meta, episodeEntry(meta, v, p), { episode: true }) : {};
  const title = v.title?.trim() || t("media.episodeNumber", { episode: desk ? number : v.episode });
  const epIntent = useCardIntent(() => {
    if (!s.playable) return;
    preloadPlayerNow();
    preloadSourcesOverlay();
    if (!loadCoordinator.shouldShed(TIER.bestEffort)) void prefetchStreams("series", v.id).catch(() => {});
  }, 90);
  const stillImg = card || (still && !failed)
    ? <Img src={still} fallbacks={fallback ? [fallback] : undefined} alt="" loading="lazy" onFail={!card && !fallbackBg ? () => setFailed(true) : undefined} />
    : <span className={desk ? "dk-ep-blank" : "ps-episode-blank"} />;

  if (card) {
    return (
      <li className={desk ? "dk-ep-card" : "ps-ep-card"} data-up-next={isUpNext || undefined} data-unreleased={(desk && s.unreleased) || undefined} {...menuProps}>
        <button type="button" className={desk ? "dk-ep-still scheme-dark" : "ps-ep-still scheme-dark"} data-progress={(desk && s.inProgress) || undefined} aria-label={t("detail.episode.playEpisode", { episode: number })} disabled={!s.playable} {...(s.playable ? epIntent : undefined)} onClick={() => onPlay(v)}>
          {stillImg}
          {desk ? <DeskStillOverlay s={s} card /> : <>{s.playable ? <span className="ps-ep-play" aria-hidden><IconPlay size={18} /></span> : <span className="ps-ep-soon">{s.shortDate ?? t("detail.soon")}</span>}<PhoneProgress fraction={s.fraction} /></>}
        </button>
        {desk ? (
          <>
            {s.playable && meta && <DeskEpTools meta={meta} video={v} slotCls="dk-ep-card-tools" size={16} label={t("detail.episode.sourcesFor", { episode: number })} onSources={onSources && (() => onSources(v))} />}
            <span className="dk-ep-kicker tabular">{t("detail.episode.kickerUpper", { episode: number })}</span>
            <strong className="dk-ep-card-title">{title}<EpBadges desk flag={flag} /></strong>
            {v.overview && <p className="dk-ep-text">{v.overview}</p>}
            <span className="dk-ep-date tabular">{dateLine(v, s.unreleased, t, locale)}</span>
          </>
        ) : (
          <>
            <div className="ps-ep-head"><strong><span className="ps-ep-num">{number}</span>{title}<EpBadges desk={false} flag={flag} /></strong>{s.playable && meta && <DownloadButton item={meta} video={v} className="ps-episode-dl" size={20} />}</div>
            <span className="ps-ep-meta">{[pendingCheck && s.inProgress && p ? formatRemaining(p.position, p.duration) : runtime, s.fullDate && !s.unreleased ? (s.soon ? t("detail.airsDate", { date: s.fullDate }) : s.fullDate) : undefined].filter(Boolean).join(" · ")}</span>
            {v.overview && <p className="ps-ep-text">{v.overview}</p>}
          </>
        )}
      </li>
    );
  }
  if (!desk) {
    return (
      <li className="ps-episode" {...menuProps}>
        <div className="ps-episode-head">
          <button type="button" className="ps-episode-still scheme-dark" aria-label={t("detail.episode.playEpisode", { episode: number })} disabled={!s.playable} onClick={() => onPlay(v)}>{stillImg}{s.playable && <span className="ps-episode-play" aria-hidden><IconPlayRing size={34} /></span>}<PhoneProgress fraction={s.fraction} /></button>
          <div className="ps-episode-name">
            <strong>{number}. {title}</strong>
            <span>{s.unreleased ? (s.shortDate ? t("detail.comingDate", { date: s.shortDate }) : pendingCheck ? t("detail.notYetReleased") : "") : s.soon && s.shortDate ? t("detail.airsDate", { date: s.shortDate }) : pendingCheck && s.inProgress && p ? formatRemaining(p.position, p.duration) : runtime}<EpBadges desk={false} flag={flag} /></span>
          </div>
          {s.playable && meta && <DownloadButton item={meta} video={v} className="ps-episode-dl" size={22} />}
        </div>
        {v.overview && <p className="ps-episode-text">{v.overview}</p>}
      </li>
    );
  }
  return (
    <li className="dk-ep" data-up-next={isUpNext || undefined} data-unreleased={s.unreleased || undefined} {...menuProps}>
      <button type="button" className="dk-ep-main" aria-label={t("detail.episode.playEpisodeTitled", { episode: number, title: v.title?.trim() || t("media.episodeNumber", { episode: v.episode }) })} disabled={!s.playable} {...(s.playable ? epIntent : undefined)} onClick={() => s.playable && onPlay(v)}>
        <span className="dk-ep-row-num tabular">{number}</span>
        <span className="dk-ep-row-still scheme-dark" data-progress={s.inProgress || undefined}>{stillImg}<DeskStillOverlay s={s} card={false} /></span>
        <span className="dk-ep-body">
          <span className="dk-ep-name"><strong>{title}{s.unreleased && <span className="dk-ep-upcoming-pill">{t("anime.upcoming")}</span>}<EpBadges desk flag={flag} /></strong></span>
          {v.overview && <span className="dk-ep-text">{v.overview}</span>}
          <span className="dk-ep-date tabular">{dateLine(v, s.unreleased, t, locale)}</span>
        </span>
      </button>
      {s.playable && meta && <DeskEpTools meta={meta} video={v} size={18} label={t("detail.episode.sourcesFor", { episode: number })} onSources={onSources && (() => onSources(v))} />}
    </li>
  );
});

export interface SurfaceEpisodesFrameProps {
  collection: EpisodeCollectionProps; picker: SourcePickerState;
  season: { chooserLabel?: string; options: readonly SeasonOption[]; value: number; label: string; singleText?: string; singleCount?: number; onPick: (id: number) => void; resetKey: string | number; searchResetKey?: string | number; phoneControl: ReactNode };
  grid: { allow: boolean; totalCount: number; watchedTotal: number; upNextNumber?: number; onJumpUpNext?: () => void; isPlayable?: (v: Video) => boolean };
  ratings: { videos?: readonly Video[]; title: string; onOpen: (v: Video) => void };
  query: string; onQueryChange: (q: string) => void; swapKeyPrefix: string; stripKey?: string | number; epDir: number; setEpDir: (dir: number) => void;
  hideTools?: boolean; phoneLayoutOverride?: EpisodeLayout; deskBarExtra?: ReactNode; phoneTools?: ReactNode; customBody?: ReactNode; emptyText?: string; overlays?: ReactNode;
}

/** Shared Desk + Phone episodes browser (toolbar, search, layout switch, ratings overlay, grid/strip/list). */
export function SurfaceEpisodesFrame(p: SurfaceEpisodesFrameProps) {
  const t = useT();
  const { collection: col, season, grid, ratings } = p, desk = col.mode === "desk";
  const [layout, setLayout] = useEpisodeLayout(), [ratingsOpen, setRatingsOpen] = useState(false);
  const effectiveLayout: EpisodeLayout = layout === "grid" && !grid.allow ? "row" : layout;
  const ratingsGrid = useEpisodeRatings(desk ? (ratings.videos ?? NO_VIDEOS) : NO_VIDEOS), searching = desk && p.query.trim().length > 0;
  const pickLayout = (next: EpisodeLayout) => { if (next !== effectiveLayout) { const r = { row: 0, list: 1, grid: 2 } as const; p.setEpDir(r[next] >= r[effectiveLayout] ? 1 : -1); setLayout(next); } };

  const body = p.customBody ?? (
    searching && !col.episodes.length ? <p className={desk ? "dk-t-empty" : "ps-empty"}>{t("detail.episode.noSearchMatch", { query: p.query.trim() })}</p>
      : p.emptyText ? <p className={desk ? "dk-t-empty" : "ps-empty"}>{p.emptyText}</p>
      : desk && effectiveLayout === "grid" ? <EpisodeGrid key={p.stripKey} meta={col.meta} episodes={col.episodes} totalCount={grid.totalCount} watchedTotal={grid.watchedTotal} numbers={col.numbers} progress={col.progress} upNextId={col.upNextId} upNextNumber={grid.upNextNumber} onJumpUpNext={grid.onJumpUpNext} flagFor={col.flagFor} fallbackBg={col.fallbackBg} runtime={col.runtime} isPlayable={grid.isPlayable} onPlay={col.onPlay} />
      : effectiveLayout === "row" ? <SurfaceEpisodeStrip key={p.stripKey} {...col} onSources={desk ? col.onSources : undefined} />
      : <SurfaceEpisodeList key={p.stripKey} {...col} onSources={desk ? col.onSources : undefined} />
  );

  if (!desk) {
    return (
      <section className="ps-episodes" data-layout={p.phoneLayoutOverride ?? effectiveLayout}>
        <div className="ps-season-bar">{season.phoneControl}<span className="ps-flex" />{!p.hideTools && <PhoneLayoutSwitch layout={effectiveLayout} onChange={setLayout} />}</div>
        {p.phoneTools}{body}{p.overlays}<SourcePicker picker={p.picker} />
      </section>
    );
  }
  return (
    <section className="dk-eps" data-layout={effectiveLayout}>
      <div className="dk-eps-bar">
        {season.options.length > 1
          ? <SeasonChooser label={season.chooserLabel} options={season.options} value={season.value} currentLabel={season.label} onPick={season.onPick} resetKey={season.resetKey} />
          : <span className="dk-season-name">{season.singleText ?? season.label}{(season.singleCount ?? 0) > 0 && <span className="dk-season-inline-count tabular"> ({t("media.episodes", { count: season.singleCount! })})</span>}</span>}
        {p.deskBarExtra}<span className="dk-flex" />
        {!p.hideTools && ratingsGrid && <button type="button" className="dk-eps-ratings-btn" onClick={() => setRatingsOpen(true)}><IconRatingsGrid /><span>{t("detail.ratings.titleLower")}</span></button>}
        {!p.hideTools && <div className="dk-eps-layout" role="group" aria-label={t("detail.episode.tools")}><EpisodeSearch value={p.query} onChange={p.onQueryChange} resetKey={season.searchResetKey ?? season.resetKey} /><span className="dk-eps-layout-sep" aria-hidden /><EpisodeLayoutSwitch value={effectiveLayout} allowGrid={grid.allow} onChange={pickLayout} /></div>}
      </div>
      <AnimatedSwap activeKey={`${p.swapKeyPrefix}:${p.hideTools ? "movie" : effectiveLayout}`} dir={p.epDir} slide={44}>{body}</AnimatedSwap>
      {p.overlays}
      {ratingsGrid && <DeskRatingsOverlay grid={ratingsGrid} title={ratings.title} open={ratingsOpen} onClose={() => setRatingsOpen(false)} onOpen={ratings.onOpen} />}
      <SourcePicker picker={p.picker} />
    </section>
  );
}

/** Shared AniList rich details (rankings, characters, facts, tags, links) for Desk's Details tab and TV's Details panel. */
export function AnimeRichDetails({ variant, anilistId, malId, titleName, enabled = true }: { variant: "desk" | "tv"; anilistId?: number; malId?: number; titleName: string; enabled?: boolean }) {
  const t = useT();
  const { locale } = useLocale();
  const desk = variant === "desk", p = desk ? "dk-ad" : "tv-ad", { animeVoices, animeSpoilerTags } = usePrefs();
  const { data, isPending, isError } = useAnimeDetails(anilistId, malId, enabled);
  const [showAllChars, setShowAllChars] = useState(false), [showAllTags, setShowAllTags] = useState(false), [tip] = useState(() => createTooltipController<string>());
  if (!enabled) return null;
  if (isPending) return desk ? <div className="dk-ad"><div className="dk-ad-cast">{Array.from({ length: 6 }, (_, i) => <div key={i} className="dk-ad-pair dk-skeleton" style={{ height: 68 }} aria-hidden />)}</div><div className="dk-ad-card dk-skeleton" style={{ height: 180 }} aria-hidden /></div> : <div className="tv-ad tv-ad-pending" aria-hidden />;
  if (isError || !data?.anilistId) return desk ? <p className="dk-t-empty">{t("detail.animeDetailsEmpty")}</p> : null;

  const rankings = desk ? (data.rankings ?? []) : (data.rankings ?? []).slice(0, 4);
  const allChars = data.characters ?? [], shownChars = desk ? (showAllChars ? allChars : allChars.slice(0, 6)) : allChars.slice(0, 12);
  const facts = buildAnimeRichFacts(data, titleName, { maxAka: desk ? 4 : 3, includeExtra: desk }, t, locale);
  const allTags = data.tags ?? [], spoilerCount = allTags.filter((tag) => tag.spoiler).length, eligibleTags = allTags.filter((tag) => animeSpoilerTags || !tag.spoiler);
  const shownTags = desk ? (showAllTags ? eligibleTags : eligibleTags.slice(0, 10)) : eligibleTags.slice(0, 16), hiddenTags = eligibleTags.length - shownTags.length;
  const streaming = data.streamingLinks ?? [], labelCls = desk ? "dk-ad-label" : "details-label";
  const face = (src?: string) => (src ? <Img src={src} alt="" className={`${p}-photo`} loading="lazy" /> : <span className={desk ? "dk-ad-photo dk-ad-photo-empty" : "tv-ad-photo"} aria-hidden />);
  const en = animeVoices === "english";

  return (
    <div className={p}>
      {rankings.length > 0 && <div className={`${p}-ranks`}>{rankings.map((r) => <span key={`${r.rank}/${r.context}/${r.year}/${r.season}`} className={`${p}-rank tabular`}><strong>#{r.rank}</strong> {formatRankingText(r)}</span>)}</div>}
      {shownChars.length > 0 && (
        <section className={`${p}-section`}>
          {desk ? (
            <div className="dk-ad-head">
              <h3 className={labelCls}>{t("detail.charactersAndVoices")}</h3>
              {allChars.some((c) => !!c.voiceJa) && allChars.some((c) => !!c.voiceEn) && (
                <div className="dk-ad-seg" role="radiogroup" aria-label={t("detail.voiceActorLanguage")}>
                  <button type="button" role="radio" aria-checked={!en} onClick={() => setPrefs({ animeVoices: "japanese" })}>{t("detail.japanese")}</button>
                  <button type="button" role="radio" aria-checked={en} onClick={() => setPrefs({ animeVoices: "english" })}>{t("detail.english")}</button>
                </div>
              )}
            </div>
          ) : <h3 className={labelCls}>{t("detail.charactersAndVoices")}</h3>}
          {desk ? (
            <div className="dk-ad-cast">
              {shownChars.map((c) => {
                const va = en ? (c.voiceEn ?? c.voiceJa) : (c.voiceJa ?? c.voiceEn);
                return (
                  <div key={c.id} className="dk-ad-pair">
                    <div className="dk-ad-side">{face(c.image)}<div className="dk-ad-meta"><strong className="dk-ad-name">{c.name}</strong><span className="dk-ad-sub">{c.role}</span></div></div>
                    {va && <div className="dk-ad-side dk-ad-va"><div className="dk-ad-meta"><strong className="dk-ad-name">{va.name}</strong><span className="dk-ad-sub">{en && c.voiceEn ? t("detail.english") : t("detail.japanese")}</span></div>{face(va.image)}</div>}
                  </div>
                );
              })}
            </div>
          ) : (
            <ul className="tv-ad-cast">
              {shownChars.map((c) => {
                const va = en ? (c.voiceEn ?? c.voiceJa) : (c.voiceJa ?? c.voiceEn);
                return <li key={c.id} className="tv-ad-pair">{face(c.image)}<span className="tv-ad-text"><strong>{c.name}</strong><span>{va ? `${va.name}${en && c.voiceEn ? ` · ${t("detail.english")}` : ""}` : c.role}</span></span>{va && face(va.image)}</li>;
              })}
            </ul>
          )}
          {desk && allChars.length > 6 && <button type="button" className="dk-ad-more" onClick={() => setShowAllChars((v) => !v)}>{showAllChars ? t("detail.showFewerCharacters") : t("detail.showAllCharacters", { count: allChars.length })}</button>}
        </section>
      )}
      {facts.length > 0 && <section className={`${p}-section`}><h3 className={labelCls}>{t("detail.information")}</h3><dl className={`${p}-facts`}>{facts.map(([k, v]) => <div key={k} className={desk ? "dk-ad-fact" : undefined}><dt className={desk ? undefined : "details-label"}>{k}</dt><dd>{v}</dd></div>)}</dl></section>}
      {(desk ? allTags.length : shownTags.length) > 0 && (
        <section className={`${p}-section`}>
          {desk ? (
            <>
              <div className="dk-ad-head">
                <h3 className={labelCls}>{t("detail.tags")}</h3>
                {spoilerCount > 0 && <button type="button" className="dk-ad-text-btn" onClick={() => setPrefs({ animeSpoilerTags: !animeSpoilerTags })}>{animeSpoilerTags ? t("detail.hideSpoilerTags") : t("detail.showSpoilerTags", { count: spoilerCount })}</button>}
              </div>
              <div className="dk-ad-tags">
                {shownTags.map((tag) => {
                  const body = <><span>{tag.name}</span><span className="dk-ad-tag-pct tabular">{tag.rank}%</span></>;
                  return tag.description ? <TooltipTrigger key={tag.name} controller={tip} payload={tag.description} render={<span className="dk-ad-tag" data-spoiler={tag.spoiler || undefined} tabIndex={0} />}>{body}</TooltipTrigger> : <span key={tag.name} className="dk-ad-tag" data-spoiler={tag.spoiler || undefined}>{body}</span>;
                })}
                <Tooltip controller={tip} delay={350} type="description"><TooltipContent<string> className="ui-tip ui-tip-multi" side="top" sideOffset={7} collisionPadding={10} arrowPadding={8}>{({ payload }) => payload ? <><TooltipArrow className="ui-tip-arrow" /><span className="ui-tip-text">{payload}</span></> : null}</TooltipContent></Tooltip>
                {hiddenTags > 0 && <button type="button" className="dk-ad-tag dk-ad-tag-btn" onClick={() => setShowAllTags(true)}>{t("detail.moreCount", { count: hiddenTags })}</button>}
                {showAllTags && eligibleTags.length > 10 && <button type="button" className="dk-ad-tag dk-ad-tag-btn" onClick={() => setShowAllTags(false)}>{t("common.showLess")}</button>}
              </div>
            </>
          ) : <><h3 className={labelCls}>{t("detail.tags")}</h3><ul className="tv-ad-tags">{shownTags.map((tag) => <li key={tag.name} className="tv-ad-tag" style={{ "--rank": `${tag.rank ?? 0}%` } as CSSProperties}>{tag.name}{tag.rank ? <span className="tabular">{tag.rank}%</span> : null}</li>)}</ul></>}
        </section>
      )}
      {desk && (
        <div className="dk-ad-links-row">
          {streaming.length > 0 && (
            <section className="dk-ad-section">
              <h3 className="dk-ad-label">{t("detail.watchOfficially")}</h3>
              <div className="dk-ad-links">{streaming.map((l) => <button key={`${l.site}:${l.url}`} type="button" className="dk-ad-link" onClick={() => void api.openExternal(l.url)}>{l.icon && <img src={l.icon} alt="" className="dk-ad-link-ico" />}<span>{l.site}</span>{l.language && l.language !== "English" && <span className="dk-ad-link-lang">· {l.language}</span>}</button>)}</div>
            </section>
          )}
          <section className="dk-ad-section">
            <h3 className="dk-ad-label">{t("detail.elsewhere")}</h3>
            <div className="dk-ad-links">
              <button type="button" className="dk-ad-link" onClick={() => void api.openExternal(`https://anilist.co/anime/${data.anilistId}`)}><BrandIcon site="anilist" size={14} /><span>AniList</span></button>
              {data.malId && <button type="button" className="dk-ad-link" onClick={() => void api.openExternal(`https://myanimelist.net/anime/${data.malId}`)}><BrandIcon site="myanimelist" size={14} /><span>MyAnimeList</span></button>}
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
