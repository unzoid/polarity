import { memo, useCallback, useMemo, useRef, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import type { CastDevice } from "../components/player/chromecast";
import type { MediaLike } from "../components/player/mpvMedia";
import { PlayerClock, type TimeDisplay } from "../components/player/PlayerClock";
import { Scrubber } from "../components/player/Scrubber";
import { SkipTransport } from "../components/player/SkipTransport";
import { CastMenuItems, MoreMenuItems, PlayerMenuButton } from "../components/shared/player/playerUi";
import { Spinner } from "../components/Spinner";
import { SwapIcon } from "../components/SwapIcon";
import { Tip } from "../components/ui/Tooltip";
import { WindowControls } from "../components/WindowControls";
import type { LivePreviewProvider } from "../lib/playback";
import { abLoopStatusLabel, isAbLoopActive, type AbLoopState, type VideoBookmark } from "../lib/playback/bookmarks";
import { sleepLabel } from "../lib/playback/sleepTimer";
import { WATCH_LOG } from "../lib/playback/watchLog";
import { cropModeLabel, shortcutText, type CropMode } from "../lib/settings";
import { useSimklTitle } from "../lib/simkl";
import { useTraktRating } from "../lib/trakt";
import type { ContentType, SeekTrack, SkipSegments, Video } from "../lib/types";
import type { PlayerPadAction } from "../tv/padBindings";
import {
  IconAirPlay, IconAudioSubs, IconCast, IconChapters, IconEpisodes, IconExitFullscreen, IconFullscreen, IconLock, IconLoop, IconMoon, IconMore,
  IconNextEpisode, IconParty, IconPauseSolid, IconPip, IconPlayerClose, IconPlaySolid, IconSources, IconSpeed, IconSun,
  IconThumbDown, IconThumbLove, IconThumbUp, IconVolume, IconVolumeMuted, IconWindowExitFullscreen, IconWindowFullscreen,
} from "./DeskPlayerIcons";
import type { DeskSheetKind } from "./DeskPlayerSheets";
import "./deskPlayer.css";

export interface DeskPlayerChromeProps {
  type: ContentType; metaId: string; title: string; current?: Video; local: boolean; link?: string; ytId?: string;
  tv?: boolean; pad?: (...actions: PlayerPadAction[]) => ReactNode; skipActive?: boolean;
  pinned: boolean; fullscreen: boolean; isDesktop: boolean; ready: boolean; started: boolean; paused: boolean;
  spinner: boolean; chromeVisible: boolean; options: DeskSheetKind | null;
  onExit: () => void; onTogglePlay: () => void; seekStep: number; kicks: { back: number; forward: number };
  onSeekBack: () => void; onSeekForward: () => void;
  media: MediaLike | null; seekTrack?: SeekTrack | null; livePreview?: LivePreviewProvider | null; segments?: SkipSegments | null;
  abLoop?: AbLoopState | null; onClearAbLoop?: () => void; bookmarks?: readonly VideoBookmark[] | null;
  chaptersCount?: number; pictureModified?: boolean;
  statsOpen?: boolean; onToggleStats?: () => void; onOpenShortcuts?: () => void;
  queuedNextTitle?: string;
  onSeekTo: (t: number) => void; onScrubChange: (scrubbing: boolean) => void;
  timeDisplay: TimeDisplay; playRate: number; onCycleClock: () => void; steppingFps: number | null;
  sleepLeft: number | null; systemVolume: boolean; volume: number; volumeTop: number; muted: boolean;
  onVolume: (v: number) => void; onToggleMute: () => void;
  brightnessAvailable: boolean; brightnessLevel: number | null; onBrightness: (level: number) => void;
  airplay: { available: boolean; casting: boolean; pick: () => void };
  chromecast: { available: boolean; casting: CastDevice | null; devices: CastDevice[]; start: (d: CastDevice) => void; stop: () => void };
  canMini: boolean; mini: boolean; onToggleMini: () => void; canPin: boolean; onTogglePin: () => void;
  showFill: boolean; crop: CropMode; onCycleCrop: () => void; touchLockAvailable: boolean; onTouchLock: () => void;
  onToggleFullscreen: () => void; canShoot: boolean; shotSaved: boolean; onScreenshot: () => void; onRevealScreenshot: () => void;
  canHandOff: boolean; otherPlayers: { id: string; name: string }[]; onHandOff: (p: { id: string; name: string }) => void;
  watchLog: boolean; onCopyWatchLog: () => void; onMoreOpenChange: (open: boolean) => void;
  rate: number; inParty: boolean; canParty: boolean; castingAway: boolean; partyMembers: number; partyBadge?: ReactNode;
  next?: Video; onPlayNext: () => void; onOpenSheet: (sheet: DeskSheetKind) => void;
  controlHover: { onPointerEnter: (e: { pointerType?: string }) => void; onPointerLeave: () => void };
}

const ICON_SPEED = <IconSpeed size={20} />;
const ICON_EPISODES = <IconEpisodes size={20} />;
const ICON_CHAPTERS = <IconChapters size={20} />;
const ICON_AUDIO_SUBS = <IconAudioSubs size={20} />;
const ICON_SOURCES = <IconSources size={20} />;
const ICON_NEXT_EPISODE = <IconNextEpisode size={20} />;
const ICON_FULLSCREEN = <IconFullscreen size={20} />;
const ICON_EXIT_FULLSCREEN = <IconExitFullscreen size={20} />;
const MENU_POPUP_PROPS = { className: "scheme-dark dk-pl-menu" };

const TopIconBtn = memo(function TopIconBtn({ tip, shortcut, label = tip, className = "dk-pl-icon", active, pressed, onClick, children }: {
  tip: string; shortcut?: string | null; label?: string; className?: string; active?: boolean; pressed?: boolean; onClick: () => void; children: ReactNode;
}) {
  return (
    <Tip content={tip} shortcut={shortcut} side="bottom">
      <button type="button" className={className} data-active={active || undefined} aria-pressed={pressed} onClick={onClick} aria-label={label}>{children}</button>
    </Tip>
  );
});

const DeskAction = memo(function DeskAction({ icon, label, active, tip, shortcut, glyph, onClick }: {
  icon: ReactNode; label: string; active?: boolean; tip?: string; shortcut?: string | null; glyph?: ReactNode; onClick: () => void;
}) {
  return (
    <Tip content={tip ?? (shortcut ? label : undefined)} shortcut={shortcut} side="top">
      <button type="button" className="dk-pl-action" aria-pressed={active || undefined} onClick={onClick}>{icon}<span>{label}</span>{glyph}</button>
    </Tip>
  );
});

const RATING_PILLS = [
  { label: "Not for me", score: 3, match: (r: number) => r <= 4, icon: <IconThumbDown size={18} /> },
  { label: "I like this", score: 8, match: (r: number) => r >= 5 && r <= 8, icon: <IconThumbUp size={18} /> },
  { label: "Love this!", score: 10, match: (r: number) => r >= 9, icon: <IconThumbLove size={19} /> },
];

export const DeskPlayerChrome = memo(function DeskPlayerChrome(p: DeskPlayerChromeProps) {
  const episodeHeading = !p.local && p.current ? `S${p.current.season}:E${p.current.episode}${p.current.title?.trim() ? ` “${p.current.title.trim()}”` : ""}` : p.current?.title || p.title;
  const showBookmarks = !p.ytId;
  const showPicture = !p.ytId;
  const showStats = !!p.onToggleStats;
  const showShortcuts = !!p.onOpenShortcuts;
  const hasMoreItems = p.canPin || p.canShoot || p.canHandOff || p.watchLog || showBookmarks || showPicture || showStats || showShortcuts;
  const moreActiveDot = Boolean(p.pictureModified || p.statsOpen);
  const abLoopActive = isAbLoopActive(p.abLoop);
  const abLabel = abLoopStatusLabel(p.abLoop);
  const hasAbLoop = Boolean(abLabel);
  const bookmarksMeta = abLoopActive ? "A-B" : (p.bookmarks?.length ?? 0) > 0 ? `${p.bookmarks!.length}` : "B";
  // Pause scrubber & clock completely when chrome is hidden or a sheet covers/dims the HUD;
  // when `tracks` top sheet is open, bottom bar stays visible so keep Scrubber in passive (no-rAF) mode.
  const activeTimeline = p.chromeVisible && (!p.options || p.options === "tracks");
  const cropActionLabel = p.crop === "fit" ? "Crop" : p.crop === "bars" ? "Crop (Bars)" : "Crop (Fill)";
  const volValue = p.muted ? 0 : Math.min(p.volume, p.volumeTop);
  const drag = p.pinned ? undefined : true;

  const { onOpenSheet } = p;
  const openSleep = useCallback(() => onOpenSheet("sleep"), [onOpenSheet]);
  const openParty = useCallback(() => onOpenSheet("party"), [onOpenSheet]);
  const openSpeed = useCallback(() => onOpenSheet("speed"), [onOpenSheet]);
  const openEpisodes = useCallback(() => onOpenSheet("episodes"), [onOpenSheet]);
  const openChapters = useCallback(() => onOpenSheet("chapters"), [onOpenSheet]);
  const openTracks = useCallback(() => onOpenSheet("tracks"), [onOpenSheet]);
  const openSources = useCallback(() => onOpenSheet("sources"), [onOpenSheet]);
  const openBookmarks = useCallback(() => onOpenSheet("bookmarks"), [onOpenSheet]);
  const openPicture = useCallback(() => onOpenSheet("picture"), [onOpenSheet]);

  return (
    <>
      <div className="dk-pl-top" data-tauri-drag-region={drag} {...p.controlHover}>
        <div className="dk-pl-top-start" data-tauri-drag-region={drag}>
          <TopIconBtn tip="Back" shortcut="Esc" className="dk-pl-icon dk-pl-close" onClick={p.onExit}><IconPlayerClose size={24} stroke={1.85} /></TopIconBtn>
          <span className="dk-pl-title" data-tauri-drag-region={drag}>{episodeHeading}</span>
        </div>
        <div className="dk-pl-top-center">{!p.local && !p.link && <DeskRatingPills type={p.type} metaId={p.metaId} />}</div>
        <div className="dk-pl-top-end">
          {p.partyBadge}
          {!p.systemVolume && (
            <div className="dk-pl-vol">
              <TopIconBtn tip={p.muted ? "Unmute" : "Mute"} shortcut={shortcutText("mute")} onClick={p.onToggleMute}>
                {p.muted || p.volume === 0 ? <IconVolumeMuted size={22} /> : <IconVolume size={22} />}
              </TopIconBtn>
              {!p.tv && (
                <span className="dk-pl-vol-pop">
                  <input type="range" min={0} max={p.volumeTop} step={0.01} value={volValue} onChange={(e) => p.onVolume(Number(e.target.value))} aria-label="Volume" aria-valuetext={`${Math.round(volValue * 100)}%`} style={{ "--value": `${(volValue / p.volumeTop) * 100}%` } as CSSProperties} />
                </span>
              )}
            </div>
          )}
          <TopIconBtn tip={p.sleepLeft != null ? `Sleep Timer (${sleepLabel(p.sleepLeft)})` : "Sleep Timer"} label="Sleep Timer" active={p.sleepLeft != null} onClick={openSleep}><IconMoon size={20} /></TopIconBtn>
          {p.canParty && !p.castingAway && <TopIconBtn tip={p.inParty ? `Watch Party (${p.partyMembers})` : "Watch Party"} active={p.inParty} onClick={openParty}><IconParty size={21} /></TopIconBtn>}
          {p.airplay.available && <TopIconBtn tip="AirPlay" pressed={p.airplay.casting} onClick={p.airplay.pick}><IconAirPlay size={22} /></TopIconBtn>}
          {p.chromecast.available && (
            <PlayerMenuButton label="Cast to a TV" tipSide="bottom" triggerClass="dk-pl-icon" pressed={!!p.chromecast.casting} icon={<IconCast size={22} />} onOpenChange={p.onMoreOpenChange} sideOffset={8} popupProps={MENU_POPUP_PROPS}>
              <CastMenuItems chromecast={p.chromecast} />
            </PlayerMenuButton>
          )}
          {p.canMini && <TopIconBtn tip="Picture in Picture" shortcut={shortcutText("miniPlayer")} pressed={p.mini} onClick={p.onToggleMini}><IconPip size={22} /></TopIconBtn>}
          {p.touchLockAvailable && <TopIconBtn tip="Lock screen" onClick={p.onTouchLock}><IconLock size={21} /></TopIconBtn>}
          {p.isDesktop && (
            <TopIconBtn tip={p.fullscreen ? "Exit Full Screen" : "Full Screen"} shortcut={shortcutText("fullscreen")} pressed={p.fullscreen || undefined} onClick={p.onToggleFullscreen}>
              {p.fullscreen ? <IconWindowExitFullscreen size={21} /> : <IconWindowFullscreen size={21} />}
            </TopIconBtn>
          )}
          {hasMoreItems && (
            <PlayerMenuButton label="More" tipSide="bottom" triggerClass="dk-pl-icon" activeDot={moreActiveDot} icon={<IconMore size={22} />} onOpenChange={p.onMoreOpenChange} sideOffset={8} popupProps={MENU_POPUP_PROPS}>
              <MoreMenuItems
                showPin={p.canPin && !p.fullscreen} pinned={p.pinned} onTogglePin={p.onTogglePin}
                showSleep sleepLeft={p.sleepLeft} onSleep={openSleep}
                canShoot={p.canShoot} shotSaved={p.shotSaved} onScreenshot={p.onScreenshot} onRevealScreenshot={p.onRevealScreenshot}
                canHandOff={p.canHandOff} otherPlayers={p.otherPlayers} onHandOff={p.onHandOff}
                watchLog={!!WATCH_LOG && p.watchLog} onCopyWatchLog={p.onCopyWatchLog}
                showBookmarks={showBookmarks} bookmarksMeta={bookmarksMeta} onBookmarks={openBookmarks}
                showPicture={showPicture} pictureModified={p.pictureModified} onPicture={openPicture}
                showStats={showStats} statsOpen={p.statsOpen} onToggleStats={p.onToggleStats}
                showShortcuts={showShortcuts} onShortcuts={p.onOpenShortcuts}
              />
            </PlayerMenuButton>
          )}
          {!p.fullscreen && !p.tv && <WindowControls pinned={p.pinned} />}
        </div>
      </div>

      {p.brightnessAvailable && p.brightnessLevel != null && <DeskBrightnessBar level={p.brightnessLevel} onChange={p.onBrightness} {...p.controlHover} />}

      {p.ready && p.started && (
        <div className="dk-pl-center">
          <SkipTransport direction="back" seconds={p.seekStep} kick={p.kicks.back} onSkip={p.onSeekBack} label={`Back ${p.seekStep} seconds`} title={`Back ${p.seekStep}s`} shortcut={shortcutText("seekBack")} {...p.controlHover} />
          <Tip content={p.paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top" sideOffset={10}>
            <button type="button" className="dk-pl-play" onClick={p.onTogglePlay} aria-label={p.paused ? "Play" : "Pause"} {...p.controlHover}>
              {p.spinner ? <Spinner className="player-spinner" size="calc(48 * var(--pl-pt, 1px))" label="Buffering" /> : (
                <SwapIcon state={p.paused ? "play" : "pause"}>{p.paused ? <IconPlaySolid size={52} className="dk-pl-play-tri" /> : <IconPauseSolid size={50} />}</SwapIcon>
              )}
            </button>
          </Tip>
          <SkipTransport direction="forward" seconds={p.seekStep} kick={p.kicks.forward} onSkip={p.onSeekForward} label={`Forward ${p.seekStep} seconds`} title={`Forward ${p.seekStep}s`} shortcut={shortcutText("seekForward")} {...p.controlHover} />
        </div>
      )}

      <div className="dk-pl-bottom" {...p.controlHover}>
        <div className="dk-pl-timeline" inert={!p.started || undefined}>
          <Scrubber media={p.media} previews={p.seekTrack} livePreview={p.livePreview} span={p.segments?.intro} segments={p.segments} abLoop={p.abLoop} bookmarks={p.bookmarks} active={activeTimeline} passive={!!p.options} onSeek={p.onSeekTo} onScrubChange={p.onScrubChange} />
          {hasAbLoop && (
            <div className="dk-pl-loop-pill tabular" role="status" data-active={abLoopActive || undefined} aria-label={`Loop ${abLabel}`}>
              <button type="button" className="dk-pl-loop-pill-main" onClick={openBookmarks} aria-label={`Loop ${abLabel}, open loop and bookmarks`}>
                <IconLoop size={13} />
                <span>{`Loop ${abLabel}`}</span>
              </button>
              {p.onClearAbLoop && (
                <>
                  <span className="dk-pl-loop-pill-sep" aria-hidden>·</span>
                  <button type="button" className="dk-pl-loop-pill-clear" onClick={p.onClearAbLoop} aria-label="Clear A-B loop">
                    Clear
                  </button>
                </>
              )}
            </div>
          )}
          {p.sleepLeft != null && (
            <button type="button" className="dk-pl-sleep-pill tabular" role="timer" aria-label={`Sleep timer: ${sleepLabel(p.sleepLeft)} left`} onClick={openSleep}>
              <IconMoon size={14} /><span>{sleepLabel(p.sleepLeft)}</span>
            </button>
          )}
          <PlayerClock media={p.media} display={p.timeDisplay} rate={p.inParty ? 1 : p.playRate} onCycle={p.onCycleClock} fps={p.steppingFps} active={activeTimeline} />
        </div>
        <div className="dk-pl-actions">
          {!p.inParty && <DeskAction icon={ICON_SPEED} label={`Speed (${p.rate}x)`} active={p.options === "speed"} shortcut={shortcutText("speed")} glyph={p.pad?.("speed")} onClick={openSpeed} />}
          {p.type === "series" && <DeskAction icon={ICON_EPISODES} label={p.local ? "In this folder" : "Episodes"} active={p.options === "episodes"} shortcut={shortcutText("episodes")} glyph={p.pad?.("episodes")} onClick={openEpisodes} />}
          {(p.chaptersCount ?? 0) > 0 && <DeskAction icon={ICON_CHAPTERS} label="Chapters" active={p.options === "chapters"} onClick={openChapters} />}
          {!p.ytId && <DeskAction icon={ICON_AUDIO_SUBS} label="Audio & Subtitles" active={p.options === "tracks"} shortcut={shortcutText("tracks")} glyph={p.pad?.("tracks")} onClick={openTracks} />}
          {!p.link && !p.local && <DeskAction icon={ICON_SOURCES} label="Sources" active={p.options === "sources"} shortcut={shortcutText("sources")} glyph={p.pad?.("sources")} onClick={openSources} />}
          {(p.next || p.queuedNextTitle) && (
            <DeskAction
              icon={ICON_NEXT_EPISODE}
              label={p.queuedNextTitle ? "Play Next" : p.local ? "Next video" : "Next Episode"}
              tip={p.queuedNextTitle ? `Up Next: ${p.queuedNextTitle}` : undefined}
              shortcut={shortcutText("nextEpisode")}
              glyph={p.skipActive ? null : p.pad?.("skipOrNext", "nextEpisode")}
              onClick={p.onPlayNext}
            />
          )}
          {p.showFill && <DeskAction icon={p.crop !== "fit" ? ICON_EXIT_FULLSCREEN : ICON_FULLSCREEN} label={cropActionLabel} active={p.crop !== "fit"} tip={`Crop: ${cropModeLabel(p.crop)}`} shortcut={shortcutText("fill")} glyph={p.pad?.("fill")} onClick={p.onCycleCrop} />}
        </div>
      </div>
    </>
  );
});

const DeskRatingPills = memo(function DeskRatingPills({ type, metaId }: { type: ContentType; metaId: string }) {
  const item = useMemo(() => ({ id: metaId, type }), [metaId, type]);
  const trakt = useTraktRating(item), simkl = useSimklTitle(item);
  if (!trakt && !simkl) return null;
  const current = trakt?.rating ?? simkl?.rating ?? null;
  const pick = (pill: (typeof RATING_PILLS)[number]) => {
    const next = current !== null && pill.match(current) ? null : pill.score;
    trakt?.rate(next);
    simkl?.rate(next);
  };
  return (
    <div className="dk-pl-ratings" role="group" aria-label="Rate this title">
      {RATING_PILLS.map((r) => (
        <Tip key={r.score} content={r.label} side="bottom">
          <button type="button" className="dk-pl-rate" aria-label={r.label} aria-pressed={current !== null && r.match(current)} onClick={() => pick(r)}>{r.icon}</button>
        </Tip>
      ))}
    </div>
  );
});

const DeskBrightnessBar = memo(function DeskBrightnessBar({ level, onChange, onPointerEnter, onPointerLeave }: {
  level: number; onChange: (n: number) => void; onPointerEnter: (e: { pointerType?: string }) => void; onPointerLeave: () => void;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const rectRef = useRef<DOMRect | null>(null);
  const pick = (clientY: number) => {
    const r = rectRef.current ?? rail.current?.getBoundingClientRect();
    if (!r || r.height <= 0) return;
    onChange(Math.max(0.02, Math.min(1, 1 - (clientY - r.top) / r.height)));
  };
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary)) return;
    e.stopPropagation();
    rectRef.current = rail.current?.getBoundingClientRect() ?? null;
    e.currentTarget.setPointerCapture(e.pointerId);
    pick(e.clientY);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) pick(e.clientY);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) rectRef.current = null;
  };
  const pct = Math.max(0, Math.min(1, level));
  return (
    <div className="dk-pl-bright" onPointerEnter={onPointerEnter} onPointerLeave={onPointerLeave}>
      <IconSun size={21} className="dk-pl-bright-icon" />
      <div
        ref={rail} className="dk-pl-bright-rail" role="slider" tabIndex={0} aria-label="Brightness"
        aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct * 100)}
        onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}
      >
        <span className="dk-pl-bright-track"><span className="dk-pl-bright-fill" style={{ transform: `scaleY(${pct})` }} /></span>
      </div>
    </div>
  );
});
