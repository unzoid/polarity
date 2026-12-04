import { memo, useCallback, useMemo, useRef, useState, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { PlayerClock, type TimeDisplay } from "../components/player/PlayerClock";
import { Scrubber } from "../components/player/Scrubber";
import { SkipTransport } from "../components/player/SkipTransport";
import type { CastDevice } from "../components/player/chromecast";
import type { MediaLike } from "../components/player/mpvMedia";
import { Spinner } from "../components/Spinner";
import { SwapIcon } from "../components/SwapIcon";
import { MenuCheckItem, MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "../components/ui/Menu";
import { Tip } from "../components/ui/Tooltip";
import { WindowControls } from "../components/WindowControls";
import { WATCH_LOG } from "../lib/playback/watchLog";
import { sleepLabel } from "../lib/playback/sleepTimer";
import type { LivePreviewProvider } from "../lib/playback";
import { cropModeLabel, shortcutText, type CropMode } from "../lib/settings";
import { useSimklTitle } from "../lib/simkl";
import { useTraktRating } from "../lib/trakt";
import type { ContentType, SeekTrack, SkipSegments, Video } from "../lib/types";
import type { PlayerPadAction } from "../tv/padBindings";
import {
  IconAirPlay,
  IconAudioSubs,
  IconCast,
  IconEpisodes,
  IconExitFullscreen,
  IconFullscreen,
  IconLock,
  IconMoon,
  IconMore,
  IconNextEpisode,
  IconParty,
  IconPauseSolid,
  IconPip,
  IconPlayerClose,
  IconPlaySolid,
  IconSources,
  IconSpeed,
  IconSun,
  IconThumbDown,
  IconThumbLove,
  IconThumbUp,
  IconVolume,
  IconVolumeMuted,
  IconWindowExitFullscreen,
  IconWindowFullscreen,
} from "./DeskPlayerIcons";
import type { DeskSheetKind } from "./DeskPlayerSheets";
import "./deskPlayer.css";

export interface DeskPlayerChromeProps {
  type: ContentType;
  metaId: string;
  title: string;
  current?: Video;
  local: boolean;
  link?: string;
  ytId?: string;
  /** TV mode: always full screen, no window controls, and the system's volume rather than the player's. */
  tv?: boolean;
  /** The controller button bound to the first of `actions` that has one (TV mode with a controller), else null. */
  pad?: (...actions: PlayerPadAction[]) => ReactNode;
  /** Whether a skip-intro/recap button is up: it takes the Skip-or-Next button's glyph from Next Episode. */
  skipActive?: boolean;
  pinned: boolean;
  fullscreen: boolean;
  isDesktop: boolean;
  ready: boolean;
  started: boolean;
  paused: boolean;
  spinner: boolean;
  chromeVisible: boolean;
  options: DeskSheetKind | null;
  // Navigation / transport
  onExit: () => void;
  onTogglePlay: () => void;
  seekStep: number;
  kicks: { back: number; forward: number };
  onSeekBack: () => void;
  onSeekForward: () => void;
  // Scrubber & clock
  media: MediaLike | null;
  seekTrack?: SeekTrack | null;
  livePreview?: LivePreviewProvider | null;
  segments?: SkipSegments | null;
  onSeekTo: (t: number) => void;
  onScrubChange: (scrubbing: boolean) => void;
  timeDisplay: TimeDisplay;
  playRate: number;
  onCycleClock: () => void;
  steppingFps: number | null;
  sleepLeft: number | null;
  // Volume
  systemVolume: boolean;
  volume: number;
  volumeTop: number;
  muted: boolean;
  onVolume: (v: number) => void;
  onToggleMute: () => void;
  // Brightness (tablets / iPads)
  brightnessAvailable: boolean;
  brightnessLevel: number | null;
  onBrightness: (level: number) => void;
  // Cast / PiP / Lock / Fullscreen / More
  airplay: { available: boolean; casting: boolean; pick: () => void };
  chromecast: { available: boolean; casting: CastDevice | null; devices: CastDevice[]; start: (d: CastDevice) => void; stop: () => void };
  canMini: boolean;
  mini: boolean;
  onToggleMini: () => void;
  canPin: boolean;
  onTogglePin: () => void;
  showFill: boolean;
  crop: CropMode;
  onCycleCrop: () => void;
  touchLockAvailable: boolean;
  onTouchLock: () => void;
  onToggleFullscreen: () => void;
  canShoot: boolean;
  shotSaved: boolean;
  onScreenshot: () => void;
  onRevealScreenshot: () => void;
  canHandOff: boolean;
  otherPlayers: { id: string; name: string }[];
  onHandOff: (p: { id: string; name: string }) => void;
  watchLog: boolean;
  onCopyWatchLog: () => void;
  onMoreOpenChange: (open: boolean) => void;
  // Bottom bar actions
  rate: number;
  inParty: boolean;
  canParty: boolean;
  castingAway: boolean;
  partyMembers: number;
  partyBadge?: ReactNode;
  next?: Video;
  onPlayNext: () => void;
  onOpenSheet: (sheet: DeskSheetKind) => void;
  controlHover: { onPointerEnter: (e: { pointerType?: string }) => void; onPointerLeave: () => void };
}

const ICON_SPEED = <IconSpeed size={20} />;
const ICON_EPISODES = <IconEpisodes size={20} />;
const ICON_AUDIO_SUBS = <IconAudioSubs size={20} />;
const ICON_SOURCES = <IconSources size={20} />;
const ICON_NEXT_EPISODE = <IconNextEpisode size={20} />;
const ICON_FULLSCREEN = <IconFullscreen size={20} />;
const ICON_EXIT_FULLSCREEN = <IconExitFullscreen size={20} />;

/**
 * 1:1 Netflix iPad / desktop player HUD (IMG_3251):
 * - Top-left: crisp ✕ + single-line S1:E1 “Title”
 * - Top-center: circular rating pills (when Trakt/Simkl is linked)
 * - Top-right: minimal outline icon cluster (Volume, Cast, Sleep Timer, Watch Party, PiP, Lock, More)
 * - Left edge: slim vertical brightness bar (on devices that expose screen brightness)
 * - Center: widely spaced 10s-back, solid Play/Pause, 10s-forward
 * - Bottom: thin accent scrubber with permanent dot + remaining time, and centered outline icon+label actions
 */
export const DeskPlayerChrome = memo(function DeskPlayerChrome(p: DeskPlayerChromeProps) {
  const [castOpen, setCastOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const episodeHeading =
    !p.local && p.current
      ? `S${p.current.season}:E${p.current.episode}${p.current.title?.trim() ? ` “${p.current.title.trim()}”` : ""}`
      : p.current?.title || p.title;

  const hasMoreItems = p.canPin || p.canShoot || p.canHandOff || p.watchLog;
  // Pause scrubber & clock completely when chrome is hidden or a sheet covers/dims the HUD;
  // when `tracks` top sheet is open, bottom bar stays visible so keep Scrubber in passive (no-rAF) mode.
  const activeTimeline = p.chromeVisible && (!p.options || p.options === "tracks");
  const cropActionLabel = p.crop === "fit" ? "Crop" : p.crop === "bars" ? "Crop (Bars)" : "Crop (Fill)";

  const { onOpenSheet } = p;
  const openSleep = useCallback(() => onOpenSheet("sleep"), [onOpenSheet]);
  const openParty = useCallback(() => onOpenSheet("party"), [onOpenSheet]);
  const openSpeed = useCallback(() => onOpenSheet("speed"), [onOpenSheet]);
  const openEpisodes = useCallback(() => onOpenSheet("episodes"), [onOpenSheet]);
  const openTracks = useCallback(() => onOpenSheet("tracks"), [onOpenSheet]);
  const openSources = useCallback(() => onOpenSheet("sources"), [onOpenSheet]);

  return (
    <>
      {/* Top bar: ✕ + single-line title left, optional ratings center, crisp outline actions right */}
      <div className="dk-pl-top" data-tauri-drag-region={p.pinned ? undefined : true} {...p.controlHover}>
        <div className="dk-pl-top-start" data-tauri-drag-region={p.pinned ? undefined : true}>
          <Tip content="Back" shortcut="Esc" side="bottom">
            <button
              type="button"
              className="dk-pl-icon dk-pl-close"
              onClick={p.onExit}
              aria-label="Back"
            >
              <IconPlayerClose size={24} stroke={1.85} />
            </button>
          </Tip>
          <span className="dk-pl-title" data-tauri-drag-region={p.pinned ? undefined : true}>
            {episodeHeading}
          </span>
        </div>

        <div className="dk-pl-top-center">
          {!p.local && !p.link && <DeskRatingPills type={p.type} metaId={p.metaId} />}
        </div>

        <div className="dk-pl-top-end">
          {p.partyBadge}

          {!p.systemVolume && (
            <div className="dk-pl-vol">
              <Tip content={p.muted ? "Unmute" : "Mute"} shortcut={shortcutText("mute")} side="bottom">
                <button
                  type="button"
                  className="dk-pl-icon"
                  onClick={p.onToggleMute}
                  aria-label={p.muted ? "Unmute" : "Mute"}
                >
                  {p.muted || p.volume === 0 ? <IconVolumeMuted size={22} /> : <IconVolume size={22} />}
                </button>
              </Tip>
              {!p.tv && (
              <span className="dk-pl-vol-pop">
                <input
                  type="range"
                  min={0}
                  max={p.volumeTop}
                  step={0.01}
                  value={p.muted ? 0 : Math.min(p.volume, p.volumeTop)}
                  onChange={(e) => p.onVolume(Number(e.target.value))}
                  aria-label="Volume"
                  aria-valuetext={`${Math.round((p.muted ? 0 : Math.min(p.volume, p.volumeTop)) * 100)}%`}
                  style={{ "--value": `${((p.muted ? 0 : Math.min(p.volume, p.volumeTop)) / p.volumeTop) * 100}%` } as CSSProperties}
                />
              </span>
              )}
            </div>
          )}

          <Tip content={p.sleepLeft != null ? `Sleep Timer (${sleepLabel(p.sleepLeft)})` : "Sleep Timer"} side="bottom">
            <button
              type="button"
              className="dk-pl-icon"
              data-active={p.sleepLeft != null || undefined}
              onClick={openSleep}
              aria-label="Sleep Timer"
            >
              <IconMoon size={20} />
            </button>
          </Tip>

          {p.canParty && !p.castingAway && (
            <Tip content={p.inParty ? `Watch Party (${p.partyMembers})` : "Watch Party"} side="bottom">
              <button
                type="button"
                className="dk-pl-icon"
                data-active={p.inParty || undefined}
                onClick={openParty}
                aria-label={p.inParty ? `Watch Party (${p.partyMembers})` : "Watch Party"}
              >
                <IconParty size={21} />
              </button>
            </Tip>
          )}

          {p.airplay.available && (
            <Tip content="AirPlay" side="bottom">
              <button
                type="button"
                className="dk-pl-icon"
                aria-pressed={p.airplay.casting}
                onClick={p.airplay.pick}
                aria-label="AirPlay"
              >
                <IconAirPlay size={22} />
              </button>
            </Tip>
          )}

          {p.chromecast.available && (
            <MenuRoot
              modal={false}
              open={castOpen}
              onOpenChange={(o) => {
                setCastOpen(o);
                p.onMoreOpenChange(o);
              }}
            >
              <Tip content="Cast to a TV" side="bottom" disabled={castOpen}>
                <MenuTrigger className="dk-pl-icon" aria-label="Cast to a TV" aria-pressed={!!p.chromecast.casting}>
                  <IconCast size={22} />
                </MenuTrigger>
              </Tip>
              <MenuPopup sideOffset={8} align="end" collisionPadding={12} aria-label="Cast to a TV" className="scheme-dark dk-pl-menu">
                {p.chromecast.devices.map((d) => (
                  <MenuCheckItem
                    key={d.id}
                    checked={p.chromecast.casting?.id === d.id}
                    onCheckedChange={() => (p.chromecast.casting?.id === d.id ? p.chromecast.stop() : p.chromecast.start(d))}
                  >
                    {d.name}
                  </MenuCheckItem>
                ))}
                {p.chromecast.casting && <MenuItem onClick={p.chromecast.stop}>Stop Casting</MenuItem>}
              </MenuPopup>
            </MenuRoot>
          )}

          {p.canMini && (
            <Tip content="Picture in Picture" shortcut={shortcutText("miniPlayer")} side="bottom">
              <button
                type="button"
                className="dk-pl-icon"
                aria-pressed={p.mini}
                onClick={p.onToggleMini}
                aria-label="Picture in Picture"
              >
                <IconPip size={22} />
              </button>
            </Tip>
          )}

          {p.touchLockAvailable && (
            <Tip content="Lock screen" side="bottom">
              <button type="button" className="dk-pl-icon" onClick={p.onTouchLock} aria-label="Lock screen">
                <IconLock size={21} />
              </button>
            </Tip>
          )}

          {p.isDesktop && (
            <Tip content={p.fullscreen ? "Exit Full Screen" : "Full Screen"} shortcut={shortcutText("fullscreen")} side="bottom">
              <button
                type="button"
                className="dk-pl-icon"
                aria-pressed={p.fullscreen || undefined}
                onClick={p.onToggleFullscreen}
                aria-label={p.fullscreen ? "Exit Full Screen" : "Full Screen"}
              >
                {p.fullscreen ? <IconWindowExitFullscreen size={21} /> : <IconWindowFullscreen size={21} />}
              </button>
            </Tip>
          )}

          {hasMoreItems && (
            <MenuRoot
              modal={false}
              open={moreOpen}
              onOpenChange={(o) => {
                setMoreOpen(o);
                p.onMoreOpenChange(o);
              }}
            >
              <Tip content="More" side="bottom" disabled={moreOpen}>
                <MenuTrigger className="dk-pl-icon" aria-label="More">
                  <IconMore size={22} />
                </MenuTrigger>
              </Tip>
              <MenuPopup sideOffset={8} align="end" collisionPadding={12} aria-label="More" className="scheme-dark dk-pl-menu">
                {p.canPin && !p.fullscreen && (
                  <MenuCheckItem checked={p.pinned} onCheckedChange={p.onTogglePin} meta={shortcutText("pinWindow")}>
                    Pin window on top
                  </MenuCheckItem>
                )}
                <MenuItem onClick={openSleep} meta={p.sleepLeft != null ? sleepLabel(p.sleepLeft) : undefined}>
                  Sleep Timer
                </MenuItem>
                {p.canShoot && (
                  <MenuItem onClick={p.onScreenshot} meta={shortcutText("screenshot")}>
                    Save Screenshot
                  </MenuItem>
                )}
                {p.canShoot && p.shotSaved && <MenuItem onClick={p.onRevealScreenshot}>Show Last Screenshot</MenuItem>}
                {p.canHandOff &&
                  p.otherPlayers.map((pl) => (
                    <MenuItem key={pl.id} onClick={() => p.onHandOff(pl)}>
                      {`Play in ${pl.name}`}
                    </MenuItem>
                  ))}
                {WATCH_LOG && p.watchLog && <MenuItem onClick={p.onCopyWatchLog}>Copy Watch Log</MenuItem>}
              </MenuPopup>
            </MenuRoot>
          )}

          {!p.fullscreen && !p.tv && <WindowControls pinned={p.pinned} />}
        </div>
      </div>

      {/* Left-edge vertical brightness bar (IMG_3251), shown on devices with screen brightness control */}
      {p.brightnessAvailable && p.brightnessLevel != null && (
        <DeskBrightnessBar level={p.brightnessLevel} onChange={p.onBrightness} {...p.controlHover} />
      )}

      {/* Centre transport (IMG_3251): widely spaced 10s-back, crisp Play/Pause, 10s-forward */}
      {p.ready && p.started && (
        <div className="dk-pl-center">
          <SkipTransport
            direction="back"
            seconds={p.seekStep}
            kick={p.kicks.back}
            onSkip={p.onSeekBack}
            label={`Back ${p.seekStep} seconds`}
            title={`Back ${p.seekStep}s`}
            shortcut={shortcutText("seekBack")}
            {...p.controlHover}
          />
          <Tip content={p.paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top" sideOffset={10}>
            <button
              type="button"
              className="dk-pl-play"
              onClick={p.onTogglePlay}
              aria-label={p.paused ? "Play" : "Pause"}
              {...p.controlHover}
            >
              {p.spinner ? (
                <Spinner className="player-spinner" size="calc(48 * var(--pl-pt, 1px))" label="Buffering" />
              ) : (
                <SwapIcon state={p.paused ? "play" : "pause"}>
                  {p.paused ? <IconPlaySolid size={52} className="dk-pl-play-tri" /> : <IconPauseSolid size={50} />}
                </SwapIcon>
              )}
            </button>
          </Tip>
          <SkipTransport
            direction="forward"
            seconds={p.seekStep}
            kick={p.kicks.forward}
            onSkip={p.onSeekForward}
            label={`Forward ${p.seekStep} seconds`}
            title={`Forward ${p.seekStep}s`}
            shortcut={shortcutText("seekForward")}
            {...p.controlHover}
          />
        </div>
      )}

      {/* Bottom timeline + centered Netflix action row (IMG_3251) */}
      <div className="dk-pl-bottom" {...p.controlHover}>
        <div className="dk-pl-timeline" inert={!p.started || undefined}>
          <Scrubber
            media={p.media}
            previews={p.seekTrack}
            livePreview={p.livePreview}
            span={p.segments?.intro}
            segments={p.segments}
            active={activeTimeline}
            passive={!!p.options}
            onSeek={p.onSeekTo}
            onScrubChange={p.onScrubChange}
          />
          {p.sleepLeft != null && (
            <button
              type="button"
              className="dk-pl-sleep-pill tabular"
              role="timer"
              aria-label={`Sleep timer: ${sleepLabel(p.sleepLeft)} left`}
              onClick={openSleep}
            >
              <IconMoon size={14} />
              <span>{sleepLabel(p.sleepLeft)}</span>
            </button>
          )}
          <PlayerClock
            media={p.media}
            display={p.timeDisplay}
            rate={p.inParty ? 1 : p.playRate}
            onCycle={p.onCycleClock}
            fps={p.steppingFps}
            active={activeTimeline}
          />
        </div>

        <div className="dk-pl-actions">
          {!p.inParty && (
            <DeskAction
              icon={ICON_SPEED}
              label={`Speed (${p.rate}x)`}
              active={p.options === "speed"}
              shortcut={shortcutText("speed")}
              glyph={p.pad?.("speed")}
              onClick={openSpeed}
            />
          )}
          {p.type === "series" && (
            <DeskAction
              icon={ICON_EPISODES}
              label={p.local ? "In this folder" : "Episodes"}
              active={p.options === "episodes"}
              shortcut={shortcutText("episodes")}
              glyph={p.pad?.("episodes")}
              onClick={openEpisodes}
            />
          )}
          {!p.ytId && (
            <DeskAction
              icon={ICON_AUDIO_SUBS}
              label="Audio & Subtitles"
              active={p.options === "tracks"}
              shortcut={shortcutText("tracks")}
              glyph={p.pad?.("tracks")}
              onClick={openTracks}
            />
          )}
          {!p.link && !p.local && (
            <DeskAction
              icon={ICON_SOURCES}
              label="Sources"
              active={p.options === "sources"}
              shortcut={shortcutText("sources")}
              glyph={p.pad?.("sources")}
              onClick={openSources}
            />
          )}
          {p.next && (
            <DeskAction
              icon={ICON_NEXT_EPISODE}
              label={p.local ? "Next video" : "Next Episode"}
              shortcut={shortcutText("nextEpisode")}
              glyph={p.skipActive ? null : p.pad?.("skipOrNext", "nextEpisode")}
              onClick={p.onPlayNext}
            />
          )}
          {p.showFill && (
            <DeskAction
              icon={p.crop !== "fit" ? ICON_EXIT_FULLSCREEN : ICON_FULLSCREEN}
              label={cropActionLabel}
              active={p.crop !== "fit"}
              tip={`Crop: ${cropModeLabel(p.crop)}`}
              shortcut={shortcutText("fill")}
              glyph={p.pad?.("fill")}
              onClick={p.onCycleCrop}
            />
          )}
        </div>
      </div>
    </>
  );
});

const DeskAction = memo(function DeskAction({
  icon,
  label,
  active,
  tip,
  shortcut,
  glyph,
  onClick,
}: {
  icon: ReactNode;
  label: string;
  active?: boolean;
  tip?: string;
  shortcut?: string | null;
  /** The controller button that does the same (TV mode with a controller). */
  glyph?: ReactNode;
  onClick: () => void;
}) {
  return (
    <Tip content={tip ?? (shortcut ? label : undefined)} shortcut={shortcut} side="top">
      <button
        type="button"
        className="dk-pl-action"
        aria-pressed={active || undefined}
        onClick={onClick}
      >
        {icon}
        <span>{label}</span>
        {glyph}
      </button>
    </Tip>
  );
});

/** Top-center Netflix rating pills (IMG_3251), wired to linked Trakt / Simkl ratings when available. */
const DeskRatingPills = memo(function DeskRatingPills({ type, metaId }: { type: ContentType; metaId: string }) {
  const item = useMemo(() => ({ id: metaId, type }), [metaId, type]);
  const trakt = useTraktRating(item);
  const simkl = useSimklTitle(item);
  if (!trakt && !simkl) return null;

  const current = trakt?.rating ?? simkl?.rating ?? null;
  const pick = (score: number) => {
    const next = current === score ? null : score;
    trakt?.rate(next);
    if (next !== null) simkl?.rate(next);
  };

  return (
    <div className="dk-pl-ratings" role="group" aria-label="Rate this title">
      <Tip content="Not for me" side="bottom">
        <button
          type="button"
          className="dk-pl-rate"
          aria-label="Not for me"
          aria-pressed={current !== null && current <= 4}
          onClick={() => pick(3)}
        >
          <IconThumbDown size={18} />
        </button>
      </Tip>
      <Tip content="I like this" side="bottom">
        <button
          type="button"
          className="dk-pl-rate"
          aria-label="I like this"
          aria-pressed={current !== null && current >= 5 && current <= 8}
          onClick={() => pick(8)}
        >
          <IconThumbUp size={18} />
        </button>
      </Tip>
      <Tip content="Love this!" side="bottom">
        <button
          type="button"
          className="dk-pl-rate"
          aria-label="Love this!"
          aria-pressed={current !== null && current >= 9}
          onClick={() => pick(10)}
        >
          <IconThumbLove size={19} />
        </button>
      </Tip>
    </div>
  );
});

/** Left-edge vertical brightness bar (IMG_3251): sun icon above slim vertical track. */
const DeskBrightnessBar = memo(function DeskBrightnessBar({
  level,
  onChange,
  onPointerEnter,
  onPointerLeave,
}: {
  level: number;
  onChange: (n: number) => void;
  onPointerEnter: (e: { pointerType?: string }) => void;
  onPointerLeave: () => void;
}) {
  const rail = useRef<HTMLDivElement>(null);
  const rectRef = useRef<DOMRect | null>(null);
  const pick = (clientY: number) => {
    const r = rectRef.current ?? rail.current?.getBoundingClientRect();
    if (!r || r.height <= 0) return;
    const next = Math.max(0.02, Math.min(1, 1 - (clientY - r.top) / r.height));
    onChange(next);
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
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      rectRef.current = null;
    }
  };
  const pct = Math.max(0, Math.min(1, level));

  return (
    <div className="dk-pl-bright" onPointerEnter={onPointerEnter} onPointerLeave={onPointerLeave}>
      <IconSun size={21} className="dk-pl-bright-icon" />
      <div
        ref={rail}
        className="dk-pl-bright-rail"
        role="slider"
        tabIndex={0}
        aria-label="Brightness"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(pct * 100)}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        <span className="dk-pl-bright-track">
          <span className="dk-pl-bright-fill" style={{ transform: `scaleY(${pct})` }} />
        </span>
      </div>
    </div>
  );
});
