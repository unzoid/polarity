import { Fragment, memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { DownloadButton } from "../components/DownloadButton";
import { Info, Instant } from "../components/icons";
import { Img } from "../components/Img";
import { isMpv, type MediaLike } from "../components/player/mpvMedia";
import type { OptionItem } from "../components/player/OptionsOverlay";
import { useStepSlider } from "../components/player/SpeedLine";
import { VideoBackdrop } from "../components/player/VideoBackdrop";
import { usePagedOptions } from "../components/shared/player/playerUi";
import { SourceFilterBar } from "../components/SourceFilters";
import { useSourceRowPress } from "../components/SourceInfo";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { Tip } from "../components/ui/Tooltip";
import { airLabel, formatRemaining, shortRuntime } from "../lib/format";
import { episodeState, watchedFraction } from "../lib/library";
import { os } from "../lib/platform";
import type { useSourceFilters } from "../lib/playback";
import { SLEEP_CHOICES, type SleepChoice } from "../lib/playback/sleepTimer";
import type { ContentType, Meta, Progress, SubtitleStyle, Video } from "../lib/types";
import { useLayer } from "../lib/ui";
import { appleCornerPath } from "../lib/ui/cornerSmoothing";
import { IconPlayRing } from "../phone/icons";
import { playSound } from "../tv/sounds";
import { focusEl, KEY_DIRS, move, navigables, nearest } from "../tv/spatial";
import { useTvMode } from "../tv/tvMode";
import { IconCheck, IconPlayerClose, IconShuffle, IconTune } from "./DeskPlayerIcons";
import { DeskSoundSettings, DeskSubtitleStyle } from "./DeskSubtitleStyle";
import { SeasonChooser, type SeasonOption } from "./SeasonChooser";

export type DeskSheetKind = "speed" | "sleep" | "tracks" | "episodes" | "sources" | "party";

const EXIT_MS = 180;
const FROST_SIZE = { top: [220, 110] as const, right: [110, 220] as const, bottom: [240, 48] as const };
const THUMB_W = 29, THUMB_H = 19;
const THUMB_PATH = appleCornerPath({ width: THUMB_W, height: THUMB_H, radius: THUMB_H / 2, smoothing: 60 });

export interface DeskPlayerSheetsProps {
  media: MediaLike | null; options: DeskSheetKind | null; instant: boolean; onClose: () => void;
  speeds: number[]; rate: number; onRate: (r: number) => void; speedLabel: (r: number) => string;
  type: ContentType; sleepChoice: SleepChoice; onSleepChoice: (c: SleepChoice) => void;
  audioOptions: OptionItem[]; audioValue?: string; onSelectAudio: (id: string) => void;
  canAudioSettings: boolean; audioSettingsOpen: boolean; onToggleAudioSettings: () => void;
  audioDelay: number; onAudioDelay: (seconds: number) => void;
  subOptions: OptionItem[]; subValue?: string; onSelectSub: (id: string) => void; subsLoading: boolean;
  subSettingsOpen: boolean; onToggleSubSettings: () => void; subStyle: SubtitleStyle; onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number; onSubDelay: (seconds: number) => void; onStepLine?: (by: 1 | -1) => void;
  secondSubtitles: boolean; onSecondSubtitlesChange?: (on: boolean) => void; secondSubValue?: string; onSelectSecondSub?: (id: string) => void;
  canPosition: boolean; local: boolean; meta?: Meta;
  seasonGroups: SeasonOption[]; shownSeason?: number; onSeason: (id: number) => void;
  episodes: Video[]; numbers?: Map<string, number>; playing: string; progress: Map<string, Progress>;
  still: (v: Video) => string | undefined; onPlayEpisode: (id: string) => void; folderItems: OptionItem[];
  shuffling: boolean; onToggleShuffle: () => void;
  sourceFilters: ReturnType<typeof useSourceFilters>; hiddenSources: number; sourceOptions: OptionItem[];
  currentSource?: string; sourcesEmpty?: string; onSelectSource: (id: string) => void;
  canParty: boolean; partyPanel: ReactNode;
}

function DeskSheet({ open, side, kind, label, media, onClose, instant = false, expanded = false, children }: {
  open: boolean; side: "top" | "bottom" | "right"; kind: DeskSheetKind; label: string;
  media: MediaLike | null; onClose: () => void; instant?: boolean; expanded?: boolean; children: ReactNode | (() => ReactNode);
}) {
  const root = useRef<HTMLDivElement>(null);
  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (open) return setMounted(true);
    const t = window.setTimeout(() => setMounted(false), instant ? 0 : EXIT_MS);
    return () => window.clearTimeout(t);
  }, [open, instant]);

  useLayer(root, open, onClose, { modal: true });
  const tv = useTvMode();
  useEffect(() => {
    if (!tv || !open) return;
    const frame = requestAnimationFrame(() => {
      const el = root.current;
      if (!el || (document.activeElement instanceof HTMLElement && document.activeElement !== el && el.contains(document.activeElement))) return;
      const chosen = el.querySelector<HTMLElement>('[role="slider"], [aria-checked="true"], [aria-current="true"]');
      const target = (chosen && (chosen.matches("button, [tabindex]") ? chosen : chosen.querySelector<HTMLElement>("button, [tabindex]"))) ?? navigables(el).find((n) => !n.classList.contains("dk-pl-sheet-close"));
      if (target) focusEl(target, false);
    });
    const onKey = (e: globalThis.KeyboardEvent) => {
      const dir = KEY_DIRS[e.key], t = e.target as HTMLElement | null;
      if (!dir || !root.current || !t) return;
      const list = t.closest<HTMLElement>('[role="listbox"]');
      if ((!list && !root.current.contains(t)) || t.closest('[role="slider"], input[type="range"]')) return;
      e.preventDefault(); e.stopPropagation();
      if (list) { const next = nearest(t, navigables(list), dir); if (next) focusEl(next); return playSound(next ? "move" : "edge"); }
      playSound(move(dir) ? "move" : "edge");
    };
    window.addEventListener("keydown", onKey, true);
    return () => { cancelAnimationFrame(frame); window.removeEventListener("keydown", onKey, true); };
  }, [tv, open]);

  if (!open && !mounted) return null;
  return (
    <div
      ref={root} className="dk-pl-sheet-layer" data-side={side} data-kind={kind} data-open={open}
      data-instant={instant || undefined} data-expanded={expanded || undefined} role="dialog" aria-modal="true"
      aria-label={label} tabIndex={-1} data-layer="" data-nav-scope={tv ? "" : undefined}
      onPointerDown={(e) => { if (e.target === e.currentTarget && e.button === 0) { e.stopPropagation(); onClose(); } }}
      onClick={(e) => e.stopPropagation()}
    >
      <div className="dk-pl-sheet" data-side={side} data-kind={kind}>
        {media && !(os === "android" && isMpv(media)) && <VideoBackdrop media={media} className="dk-pl-frost" crop fade cropSize={FROST_SIZE[side]} cropFilter="blur(14px) saturate(92%)" />}
        <Tip content="Close" shortcut="Esc" side="bottom">
          <button type="button" className="dk-pl-sheet-close" onClick={onClose} aria-label="Close"><IconPlayerClose size={side === "bottom" ? 19 : 21} stroke={1.75} /></button>
        </Tip>
        {typeof children === "function" ? children() : children}
      </div>
    </div>
  );
}

function TrackRadioList({ options, value, onSelect, listRef, className, label, turn, navScroll, markCurrent, showHeadings, empty }: {
  options: { id: string; label: string; detail?: string; heading?: string; disabled?: boolean }[];
  value?: string; onSelect: (id: string) => void; listRef?: RefObject<HTMLDivElement | null>; className: string; label: string;
  turn?: "in" | "back"; navScroll?: boolean; markCurrent?: boolean; showHeadings?: boolean; empty?: string;
}) {
  return (
    <div ref={listRef} className={className} data-turn={turn} data-nav-scroll={navScroll ? "center" : undefined} data-nav-group={navScroll ? "" : undefined} role="radiogroup" aria-label={label}>
      {options.length === 0 && empty && <p className="dk-pl-empty">{empty}</p>}
      {options.map((o) => {
        const selected = o.id === value;
        return (
          <Fragment key={o.id}>
            {showHeadings && o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}
            <button type="button" role="radio" aria-checked={selected} aria-current={(markCurrent && selected) || undefined} disabled={o.disabled} className="dk-pl-track-row" onClick={() => onSelect(o.id)}>
              <span className="dk-pl-track-check" aria-hidden>{selected && <IconCheck size={18} stroke={2.2} />}</span>
              <span className="dk-pl-track-text"><span className="dk-pl-track-label">{o.label}</span>{o.detail && <span className="dk-pl-track-detail">{o.detail}</span>}</span>
            </button>
          </Fragment>
        );
      })}
    </div>
  );
}

function DeskSpeedSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const { ref, at, last, frac, sliderProps } = useStepSlider(p.speeds, p.rate, p.onRate, 0);
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => ref.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open, ref]);

  return (
    <DeskSheet open={open} side="bottom" kind="speed" label="Playback Speed" media={p.media} instant={p.instant} onClose={p.onClose}>
      <div className="dk-pl-speed">
        <div {...sliderProps} className="dk-pl-speed-track" aria-valuetext={p.speedLabel(p.rate)}>
          <span className="dk-pl-speed-rail" aria-hidden><span className="dk-pl-speed-fill" style={{ transform: `scaleX(${frac})` }} /></span>
          <span className="dk-pl-speed-rider" style={{ left: `${frac * 100}%` }} aria-hidden>
            <svg className="dk-pl-speed-thumb" width={THUMB_W} height={THUMB_H} viewBox={`0 0 ${THUMB_W} ${THUMB_H}`}>
              <path className="dk-pl-speed-thumb-ring" d={THUMB_PATH} /><path className="dk-pl-speed-thumb-fill" d={THUMB_PATH} />
            </svg>
          </span>
        </div>
        <div className="dk-pl-speed-stops" role="radiogroup" aria-label="Playback speed choices">
          {p.speeds.map((s, i) => (
            <button key={s} type="button" role="radio" aria-checked={i === at} className="dk-pl-speed-stop" style={{ left: `${last ? (i / last) * 100 : 0}%` }} onClick={() => p.onRate(s)}>
              <span className="dk-pl-speed-val tabular">{s}x</span>{s === 1 && <span className="dk-pl-speed-norm">Normal</span>}
            </button>
          ))}
        </div>
      </div>
    </DeskSheet>
  );
}

function DeskTracksSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const audioListRef = useRef<HTMLDivElement>(null), subListRef = useRef<HTMLDivElement>(null), secondListRef = useRef<HTMLDivElement>(null);
  const prev = useRef({ open, sub: p.subSettingsOpen, audio: p.audioSettingsOpen });
  const subTurn = useRef<"in" | "back" | undefined>(undefined), audioTurn = useRef<"in" | "back" | undefined>(undefined);
  if (!open) subTurn.current = audioTurn.current = undefined;
  else if (prev.current.open) {
    if (prev.current.sub !== p.subSettingsOpen) subTurn.current = p.subSettingsOpen ? "in" : "back";
    if (prev.current.audio !== p.audioSettingsOpen) audioTurn.current = p.audioSettingsOpen ? "in" : "back";
  }
  prev.current = { open, sub: p.subSettingsOpen, audio: p.audioSettingsOpen };

  useLayoutEffect(() => {
    if (!open) return;
    for (const ref of [audioListRef, subListRef, secondListRef]) {
      const list = ref.current, checked = list?.querySelector<HTMLElement>('[aria-checked="true"]');
      if (list && checked) list.scrollTop = Math.max(0, checked.offsetTop - list.clientHeight / 2 + checked.offsetHeight / 2);
    }
  }, [open, p.audioSettingsOpen, p.subSettingsOpen]);

  const showSecond = p.secondSubtitles && !!p.onSelectSecondSub && !p.subSettingsOpen;
  return (
    <DeskSheet open={open} side="top" kind="tracks" label="Audio & Subtitles" media={p.media} instant={p.instant} expanded={p.subSettingsOpen} onClose={p.onClose}>
      {() => (
        <div key={p.subSettingsOpen ? "sub-style" : "tracks"} className="dk-pl-tracks" data-cols={p.subSettingsOpen ? 1 : showSecond ? 3 : 2} data-sub-settings={p.subSettingsOpen || undefined} data-turn={subTurn.current}>
          {!p.subSettingsOpen && (
            <section className="dk-pl-tracks-col">
              <div className="dk-pl-tracks-head">
                <h2 className="dk-pl-tracks-title">Audio</h2>
                {p.canAudioSettings && (
                  <Tip content={p.audioSettingsOpen ? "Back to audio tracks" : "Audio settings"} side="top">
                    <button type="button" className="dk-pl-tune-btn" aria-pressed={p.audioSettingsOpen} aria-label="Audio settings" onClick={p.onToggleAudioSettings}><IconTune size={16} /><span>{p.audioSettingsOpen ? "Tracks" : "Sound"}</span></button>
                  </Tip>
                )}
              </div>
              {p.audioSettingsOpen ? (
                <div key="audio-settings" className="dk-pl-tracks-scroll dk-pl-settings-body dk-pl-pane" data-turn={audioTurn.current}><DeskSoundSettings delay={p.audioDelay} onDelay={p.onAudioDelay} /></div>
              ) : (
                <TrackRadioList key="audio-list" listRef={audioListRef} className="dk-pl-tracks-scroll dk-pl-pane" turn={audioTurn.current} label="Audio" options={p.audioOptions} value={p.audioValue} onSelect={p.onSelectAudio} />
              )}
            </section>
          )}
          <section className="dk-pl-tracks-col" data-wide={p.subSettingsOpen || undefined}>
            <div className="dk-pl-tracks-head">
              <h2 className="dk-pl-tracks-title">{p.subSettingsOpen ? "Subtitle Style" : "Subtitles"}</h2>
              <Tip content={p.subSettingsOpen ? "Back to subtitles" : "Subtitle style & delay"} side="top">
                <button type="button" className="dk-pl-tune-btn" aria-pressed={p.subSettingsOpen} aria-label="Subtitle settings" onClick={p.onToggleSubSettings}><IconTune size={16} /><span>{p.subSettingsOpen ? "Tracks" : "Style"}</span></button>
              </Tip>
            </div>
            {p.subSettingsOpen ? (
              <div className="dk-pl-tracks-scroll dk-pl-settings-body">
                <DeskSubtitleStyle style={p.subStyle} onChange={p.onSubStyleChange} delay={p.subDelay} onDelay={p.onSubDelay} onStepLine={p.onStepLine} second={p.onSecondSubtitlesChange ? { on: p.secondSubtitles, onChange: p.onSecondSubtitlesChange } : undefined} canPosition={p.canPosition} />
              </div>
            ) : (
              <TrackRadioList listRef={subListRef} className="dk-pl-tracks-scroll" navScroll showHeadings label="Subtitles" options={p.subOptions} value={p.subValue} onSelect={p.onSelectSub} empty={p.subsLoading ? "Loading…" : undefined} />
            )}
          </section>
          {showSecond && (
            <section className="dk-pl-tracks-col">
              <div className="dk-pl-tracks-head"><h2 className="dk-pl-tracks-title">Second Subtitles</h2></div>
              <TrackRadioList listRef={secondListRef} className="dk-pl-tracks-scroll" navScroll label="Second Subtitles" options={p.subOptions} value={p.secondSubValue} onSelect={(id) => p.onSelectSecondSub?.(id)} />
            </section>
          )}
        </div>
      )}
    </DeskSheet>
  );
}

function DeskEpisodesSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const listRef = useRef<HTMLDivElement>(null);
  const firstEp = p.episodes[0]?.id;
  useLayoutEffect(() => {
    if (!open) return;
    const list = listRef.current, active = list?.querySelector<HTMLElement>('[aria-current="true"]');
    if (list) list.scrollTop = active ? Math.max(0, active.offsetTop - list.clientHeight / 3) : 0;
  }, [open, firstEp, p.playing]);

  const seasonLabel = p.seasonGroups.find((g) => g.id === p.shownSeason)?.label ?? (p.shownSeason != null ? `Season ${p.shownSeason}` : "Episodes");
  return (
    <DeskSheet open={open} side="right" kind="episodes" label={p.local ? "In this folder" : "Episodes"} media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head">
            {p.local ? <h2 className="dk-pl-drawer-title">In this folder</h2> : p.seasonGroups.length > 1 ? (
              <SeasonChooser options={p.seasonGroups} value={p.shownSeason} currentLabel={seasonLabel} onPick={p.onSeason} triggerClassName="dk-pl-season-pill" popupClassName="dk-season-pop dk-season-pop-player" resetKey={open} />
            ) : <span className="dk-pl-season-pill dk-pl-season-static">{seasonLabel}</span>}
            {!p.local && (
              <Tip content={p.shuffling ? "Shuffle is on" : "Shuffle episodes"} side="top">
                <button type="button" className="dk-pl-head-icon" aria-pressed={p.shuffling} aria-label="Shuffle" onClick={p.onToggleShuffle}><IconShuffle size={18} /></button>
              </Tip>
            )}
          </div>
          <div ref={listRef} className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
            {p.local ? (
              <TrackRadioList className="dk-pl-simple-list" label="In this folder" markCurrent options={p.folderItems} value={p.playing} onSelect={(id) => { if (id === p.playing) return; p.onClose(); p.onPlayEpisode(id); }} />
            ) : !p.episodes.length ? (
              <p className="dk-pl-empty">No episodes in this season yet.</p>
            ) : (
              <ol className="dk-pl-ep-list">
                {p.episodes.map((v) => {
                  const prog = p.progress.get(v.id);
                  const { released, openable, fraction, watched, inProgress } = episodeState(v, prog, watchedFraction());
                  const current = v.id === p.playing, num = p.numbers?.get(v.id) ?? v.episode, thumb = p.still(v);
                  const runtime = inProgress && prog ? formatRemaining(prog.position, prog.duration) : shortRuntime(p.meta?.runtime);
                  return (
                    <li key={v.id} className="dk-pl-ep-item" aria-current={current || undefined} data-unwatched={!watched || undefined}>
                      <div className="dk-pl-ep-top">
                        <button type="button" className="dk-pl-ep-btn" disabled={!openable} aria-disabled={current || undefined} aria-label={`${num}. ${v.title}${current ? ", playing" : ""}`} onClick={() => { if (current || !openable) return; p.onClose(); p.onPlayEpisode(v.id); }}>
                          <span className="dk-pl-ep-thumb" data-unwatched={!watched || undefined}>
                            {thumb ? <Img src={thumb} alt="" /> : <StillPlaceholder />}
                            {!current && openable && <span className="dk-pl-ep-play" aria-hidden><IconPlayRing size={34} /></span>}
                            {!watched && fraction > 0 && <span className="dk-pl-ep-bar" aria-hidden><span style={{ transform: `scaleX(${fraction})` }} /></span>}
                          </span>
                          <span className="dk-pl-ep-info">
                            <span className="dk-pl-ep-title">{num}. {v.title?.trim() || `Episode ${v.episode}`}</span>
                            <span className="dk-pl-ep-meta tabular">{released ? runtime : airLabel(v)}</span>
                          </span>
                        </button>
                        {openable && p.meta && <DownloadButton item={p.meta} video={v} className="dk-pl-ep-dl" size={20} />}
                      </div>
                      {v.overview && <p className="dk-pl-ep-overview">{v.overview}</p>}
                    </li>
                  );
                })}
              </ol>
            )}
          </div>
        </>
      )}
    </DeskSheet>
  );
}

function DeskSourcesSheet({ p, open }: { p: DeskPlayerSheetsProps; open: boolean }) {
  const { shown, remaining, listRef, sentinelRef, loadMore } = usePagedOptions(p.sourceOptions, p.currentSource, open);
  const tv = useTvMode();
  return (
    <DeskSheet open={open} side="right" kind="sources" label="Sources" media={p.media} instant={p.instant} onClose={p.onClose}>
      {() => (
        <>
          <div className="dk-pl-drawer-head dk-pl-sources-head">
            <h2 className="dk-pl-drawer-title">Sources</h2>
            <div className="dk-pl-sources-filters"><SourceFilterBar f={p.sourceFilters} tv={tv} note={p.hiddenSources > 0 ? `${p.hiddenSources} more hidden by Settings → Sources` : undefined} /></div>
          </div>
          <div ref={listRef} className="dk-pl-ep-scroll dk-pl-sources-scroll" data-nav-scroll="center" data-nav-group role="radiogroup" aria-label="Sources">
            {p.sourceOptions.length === 0 && p.sourcesEmpty && <p className="dk-pl-empty">{p.sourcesEmpty}</p>}
            {shown.map((o) => <Fragment key={o.id}>{o.heading && <p className="dk-pl-group-heading">{o.heading}</p>}<DeskSourceRow item={o} selected={o.id === p.currentSource} onSelect={p.onSelectSource} /></Fragment>)}
            {remaining > 0 && <div ref={sentinelRef} className="dk-pl-show-more"><button type="button" onClick={loadMore}>Show more ({remaining} left)</button></div>}
          </div>
        </>
      )}
    </DeskSheet>
  );
}

function DeskSourceRow({ item: o, selected, onSelect }: { item: OptionItem; selected: boolean; onSelect: (id: string) => void }) {
  const press = useSourceRowPress({ onPick: () => onSelect(o.id), onInfo: (a) => o.onInfo?.(a), onMenu: o.onMenu });
  return (
    <div className="dk-pl-src-wrap" data-selected={selected || undefined} data-ready={o.ready}>
      <button type="button" role="radio" aria-checked={selected} disabled={o.disabled} className="dk-pl-src-row" title={o.note} onClick={() => onSelect(o.id)} {...(o.onInfo ? press : {})}>
        <span className="dk-pl-src-lead" aria-hidden>{selected ? <IconCheck size={17} stroke={2.3} /> : o.ready === "yes" ? <Instant size={15} fill="currentColor" strokeWidth={0} /> : null}</span>
        <span className="dk-pl-src-text"><span className="dk-pl-src-label">{o.label}</span>{o.detail && <span className="dk-pl-src-detail">{o.detail}</span>}</span>
        {o.badge && <span className="dk-pl-src-badge" data-tone={o.badge.tone}>{o.badge.icon ?? o.badge.text}</span>}
      </button>
      {o.onInfo && (
        <Tip content="Source info" side="left">
          <button type="button" className="dk-pl-src-info" aria-label="Source info" onPointerDown={(e) => e.stopPropagation()} onClick={(e) => { e.stopPropagation(); o.onInfo?.(e.currentTarget.previousElementSibling as HTMLElement); }}><Info size={18} /></button>
        </Tip>
      )}
    </div>
  );
}

export const DeskPlayerSheets = memo(function DeskPlayerSheets(p: DeskPlayerSheetsProps) {
  const sleepChoices = SLEEP_CHOICES.map((c) => (c.id === "episode" && p.type !== "series" ? { ...c, label: "When this video ends" } : c));
  return (
    <>
      <DeskSpeedSheet p={p} open={p.options === "speed"} />
      <DeskSheet open={p.options === "sleep"} side="right" kind="sleep" label="Sleep Timer" media={p.media} instant={p.instant} onClose={p.onClose}>
        <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">Sleep Timer</h2></div>
        <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>
          <TrackRadioList className="dk-pl-simple-list" label="Sleep Timer" options={sleepChoices} value={p.sleepChoice} onSelect={(id) => { p.onSleepChoice(id as SleepChoice); p.onClose(); }} />
        </div>
      </DeskSheet>
      <DeskTracksSheet p={p} open={p.options === "tracks"} />
      <DeskEpisodesSheet p={p} open={p.options === "episodes"} />
      <DeskSourcesSheet p={p} open={p.options === "sources"} />
      {p.canParty && (
        <DeskSheet open={p.options === "party"} side="right" kind="party" label="Watch Party" media={p.media} instant={p.instant} onClose={p.onClose}>
          <div className="dk-pl-drawer-head"><h2 className="dk-pl-drawer-title">Watch Party</h2></div>
          <div className="dk-pl-ep-scroll" data-nav-scroll="center" data-nav-group>{p.partyPanel}</div>
        </DeskSheet>
      )}
    </>
  );
});
