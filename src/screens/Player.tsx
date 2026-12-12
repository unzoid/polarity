import "../styles/player.css";
import { useQuery } from "@tanstack/react-query";
import {
  Captions,
  Cast,
  Close,
  Episodes,
  ExitFullscreen,
  CropBars,
  CropFill,
  CropFit,
  LayoutList,
  LayoutRow,
  Fullscreen,
  Pause,
  Play,
  Reset,
  Settings as Cog,
  Shuffle,
  SkipForward,
  Sources,
  Speed,
  Tv,
  Volume,
  VolumeMuted,
} from "../components/icons";
import { AnimatePresence, motion } from "motion/react";
import { ease, lazyNamed, useDismiss, useFormFactor, useLayer } from "../lib/ui";
import { useDeskUi } from "../desk/mode";
import { DeskPlayerChrome, type DeskPlayerChromeProps } from "../desk/DeskPlayerChrome";
import { IconLoop } from "../desk/DeskPlayerIcons";
import { DeskPlayerSheets, type DeskPlayerSheetsProps, type DeskSheetKind } from "../desk/DeskPlayerSheets";
import { DeskPartyPanel } from "../desk/DeskParty";
import { appWindow, canEmbedOtherSites, isDesktop, isMac, isTvDevice, keepScreenOn, os, setImmersive, setPlayerCursorHidden, torrentsPlayHere } from "../lib/platform";
import { memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { BackButton } from "../components/BackButton";
import { Img } from "../components/Img";
import { Spinner } from "../components/Spinner";
import { SwapIcon } from "../components/SwapIcon";
import { streamKey } from "../components/StreamList";
import { SourceFilterBar } from "../components/SourceFilters";
import { TvSourceMenu, useSourceInfo } from "../components/SourceInfo";
import { Tip } from "../components/ui/Tooltip";
import { playingReport } from "../components/player/playingReport";
import {
  airedAt,
  autoPickOrder,
  autoplayStreak,
  buildFixPlan,
  classifyPlaybackError,
  warmLinks,
  countAutoplay,
  describeStream,
  lastUsedInfoValue,
  lastUsedLabel,
  lastUsedSource,
  requestHeaders,
  savedDownload,
  videoFile,
  READY_CHECKS,
  readinessNote,
  recordFail,
  redact,
  recallTracks,
  rememberLanguage,
  rememberTracks,
  resetAutoplay,
  MAX_VOLUMES,
  sliderAmplitude,
  sourceRow,
  trackMemoryKey,
  useReadiness,
  useResetAutoplayOnInput,
  useSourceFilters,
  useTitleSettings,
  wantedTitleOf,
  CAPTIONS_NOTE,
  CAPTIONS_OFF,
  SPEED_ONE_NOTE,
  SPEED_PARTY_NOTE,
  captionChoices,
  speedChoices,
  resumeFrom,
  startPosition,
  type FixAction,
  type StartStage,
  type StartStep,
  type StepTone,
} from "../lib/playback";
import { downloadedStream, episodeState, isLocalFile, nextVideo, previousVideo, progressMap, seasonsOf, useDownloads, watchedFraction } from "../lib/library";
import { nextInOrder, previousInOrder, shelfGroupOf, shelfGroups, useEpisodeOrders } from "../lib/library";
import { WindowControls } from "../components/WindowControls";
import { Scrubber } from "../components/player/Scrubber";
import { useLiveThumbs } from "../components/player/useLiveThumbs";
import { VideoBackdrop } from "../components/player/VideoBackdrop";
import { useSource } from "../components/player/useSource";
import { useSourceRecord, useThroughput } from "../components/player/useSourceRecord";
import { SkipButton, useSkipSegments } from "../components/player/SkipSegments";
import { OptionsOverlay, type OptionColumn, type OptionItem } from "../components/player/OptionsOverlay";
import { VolumeHud, type VolumePing } from "../components/player/VolumeHud";
import { EpisodeRail } from "../components/player/EpisodeRail";
import { EpisodeMenu } from "../components/player/EpisodeMenu";
import { SpeedLine } from "../components/player/SpeedLine";
import { Dropdown } from "../components/Dropdown";
import { SkipTransport } from "../components/player/SkipTransport";
import { useTracks, type TrackOption } from "../components/player/useTracks";
import { useKeyboardFocus } from "../components/player/useKeyboardFocus";
import { usePinch } from "../components/player/usePinch";
const speedLabel = (rate: number) => (rate === 1 ? "1x (Normal)" : `${rate}x`);
import {
  DEFAULT_SUBTITLE_STYLE,
  SubtitlePreview,
  SubtitleSettings,
  applySubtitleStyleToMpv,
  forgetAssOverride,
  subtitleCueVars,
} from "../components/player/SubtitleSettings";
import { AudioSettings } from "../components/player/AudioSettings";
import { BookmarksPopover } from "../components/player/BookmarksPopover";
import { formatChapterDetail, resolveActiveChapterId } from "../components/player/ChapterList";
import { isMpv, isPrematureEof, MpvMedia, type MediaLike, type MpvChapter, type StepDetail } from "../components/player/mpvMedia";
import { PlayerOsdPill, type PlayerOsdMessage } from "../components/player/PlayerOsdPill";
import { ShortcutsHud } from "../components/player/ShortcutsHud";
import { StatsOverlay, type StatsSourceInfo } from "../components/player/StatsOverlay";
import { useAbLoop } from "../components/player/useAbLoop";
import { useSubtitleSyncKeys } from "../components/player/useSubtitleSyncKeys";
import { VideoAdjustSettings } from "../components/player/VideoAdjustSettings";
import { createFrameStepper, DEFAULT_FPS, measureFps, stepFrame } from "../components/player/frameStep";
import { useStepping } from "../components/player/useStepping";
import { createWindowPin } from "../components/player/windowPin";
import { createMiniWindow } from "../components/player/miniWindow";
import { YouTubeMedia } from "../components/player/youtubeMedia";
import { useYouTubeSpeed } from "../components/player/useYouTubeSpeed";
import { useHoldSpeed } from "../components/player/useHoldSpeed";
import { useDockZoom } from "../components/player/useDockZoom";
import { useSwipeLevels } from "../components/player/useSwipeLevels";
import { useScreenBrightness } from "../components/player/useScreenBrightness";
import { BrightnessHud } from "../components/player/BrightnessHud";
import { TouchLockLayer, useTouchLock } from "../components/player/TouchLock";
import { Lock } from "../components/icons";
import { usePlayingFormat } from "../components/player/usePlayingFormat";
import { useMediaSession } from "../components/player/useMediaSession";
import { useChromecast } from "../components/player/useChromecast";
import { useYouTubeEmbedBridge, youtubeEmbed, youtubeUrl } from "../components/Trailer";
import { listenProbe, nextProbeId, probeStep, type LogStep } from "../components/player/useStartLog";
import {
  actionFor,
  cropModeLabel,
  getPrefs,
  isSettingsOpen,
  nextCropMode,
  openSettings,
  setPrefs,
  shortcutText,
  shownCropMode,
  useEpisodeLayout,
  usePref,
  withShortcut,
} from "../lib/settings";
import { Segmented } from "../components/Segmented";
import { api } from "../lib/api";
import { useAccount } from "../lib/account";
import { airLabel, episodeCode, formatRemaining, formatTime, runtimeSeconds } from "../lib/format";
import { applyAnimeStreamsTransform, cachedStreams, keys, loadCoordinator, prefetchStreams, queryClient, useMeta, usePartialStreams, useProgress, useStreams, useUpdateSettings } from "../lib/net";
import { useLocale, useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import type { ContentType, Meta, Progress, RankedStream, Settings, Stream, SubtitleStyle, Video, VideoFile } from "../lib/types";
import { playContext, stillFor } from "../lib/anime";
import { useMpvTune } from "../components/player/useMpvTune";
import { useTvMode } from "../tv/tvMode";
import { usePadGlyph } from "../tv/TvChrome";
import { fileId, filePlace, fileStream, isFileId, recentPosition, useRecentFiles } from "../lib/localFiles";
import {
  closePartySurface,
  getParty,
  isLinkId,
  linkLabel,
  linkMedia,
  openPartySurface,
  partyAvailable,
  partyPosition,
  startParty,
  streamHint,
  useParty,
  usePartySurface,
  useJoinDesk,
  youtubeId,
} from "../lib/party";
import { watchPage } from "../lib/deepLink";
import { setWatching } from "../lib/friends";
import { usePartySync } from "../components/player/usePartySync";
import { useDiscordPresence } from "../components/player/useDiscordPresence";
import { useNowPlaying } from "../components/player/useNowPlaying";
import { LinkForm, PartyBadge, PartyHold, partyHoldText, PartyNotes, PartyStart } from "../components/party/PartyUI";
import { PartyRoomPane, PartySettingsPane } from "../components/party/PartyMenu";
import { Moon, More, Pin, Pinned, WatchParty } from "../components/icons";
import { Button, IconButton, iconButtonClass } from "../components/ui/Button";
import { MenuCheckItem, MenuItem, MenuSeparator } from "../components/ui/Menu";
import { bindMediaEvents, CastMenuItems, PlayerMenuButton } from "../components/shared/player/playerUi";
import {
  abLoopStatusLabel,
  addBookmark,
  isAbLoopActive,
  useVideoBookmarks,
  type AbLoopState,
  type VideoBookmark,
} from "../lib/playback/bookmarks";
import {
  consumeNextQueuedItem,
  queueEpisodeBadge,
  queueItemToPreview,
  queueKeyOf,
  removeFromQueueByKey,
  usePlayQueue,
} from "../lib/playback/playQueue";
import {
  activeChapterIndex,
  adjacentChapterTime,
  applyVideoAdjustToMpv,
  buildChapterList,
  DEFAULT_VIDEO_ADJUST,
  isNeutralVideoAdjust,
  loadStoredVideoAdjust,
  resetMpvVideoAdjustCache,
  saveStoredVideoAdjust,
  videoCssFilter,
  type VideoAdjust,
} from "../lib/playback/videoFilters";
import { setPlaybackActive } from "../lib/playback/activePlayback";
import { watch, watchLog } from "../lib/playback/watchLog";
import { useWatchLog, watchLogText } from "../components/player/useWatchLog";
import { useBarFit } from "../components/player/useBarFit";
import { errorMessage, storeLocal, warnFailed } from "../lib/errors";
import { PLAYER_EXIT_MS } from "../components/PlayerLayer";
import { PlayerStatus } from "../components/player/PlayerStatus";
import { useLoadingArt } from "../components/player/useLoadingArt";
import { FrameLabel, PlayerClock, TIME_DISPLAYS } from "../components/player/PlayerClock";
import { useMediaTime } from "../components/player/useMediaTime";
import { usePlayerChrome } from "../components/player/usePlayerChrome";
import { BLOCKED_DIALOG_ANCESTORS, hasOpenPlayerBlockingDialog, usePlayerKeyboard } from "../components/player/usePlayerKeyboard";
import { useProgressSaver } from "../components/player/useProgressSaver";
import {
  extendSleep,
  FADE_MS,
  SLEEP_CHOICES,
  sleepDone,
  sleepGain,
  sleepLabel,
  sleepLeft,
  sleepWarns,
  startSleep,
  type SleepChoice,
  type SleepTimer,
} from "../lib/playback/sleepTimer";
import { noteShuffled, shuffledNext, startShuffle } from "../lib/playback/shuffle";
import { useSimklScrobble } from "../components/player/useSimklScrobble";
import { useTraktScrobble } from "../components/player/useTraktScrobble";
import { useAirPlay } from "../components/player/useAirPlay";
import { PlayerPauseScreen } from "../components/player/PauseScreen";
import { PlayerRatingPrompt } from "../components/player/RatingPrompt";

const TorrentNotice = lazyNamed(() => import("../components/player/TorrentNotice"), "TorrentNotice");

const win = appWindow;
/** In a watch party, how long a source gets to start before the next one is tried. */
const PARTY_START_MS = 20_000;
/** Solo playback: how long a direct link (or torrent) gets to render frame 1 before auto-failing over. */
const SOLO_START_MS = 15_000;
const TORRENT_START_MS = 45_000;
/** Continuous mid-playback buffering before offering a one-click switch to the next source. */
const STALL_PROMPT_MS = 12_000;
/** Bounded exponential backoff delays for same-source mid-watch reconnect before failing over. */
const RECONNECT_BACKOFF_MS = [1500, 4000, 8000] as const;
/** Guard window after starting a fullscreen exit so a rapid second Esc doesn't immediately back out of Player. */
const FS_EXIT_GUARD_MS = 650;
/** Short delay on desktop mouse click so double-click to fullscreen never pauses and unpauses the video. */
const CLICK_PAUSE_DELAY_MS = 200;
const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3];
/** What Subtitles & Audio and Speed say for a YouTube video outside TV mode: they're YouTube's own controls there (#384). TV mode has menus for them (#434). */
const YT_CAPTIONS = "Captions for a YouTube video are in YouTube's player: its CC button and settings.";
const YT_SPEED = "Speed for a YouTube video is in YouTube's player settings.";
/** How long the party's hold lasts before YouTube's bar comes out to say so: longer than over a picture (400 ms), as the bar moves YouTube's. */
const HOLD_SHOWS_MS = 1200;
/** With "Up next" set to the very end, it appears this many seconds before. */
const NEXT_UP_AT_END = 12;
/** A media key's Previous this early in an episode goes to the one before; later it starts this one again. */
const PREVIOUS_RESTARTS_S = 5;
/** The subtitle list's "Add from a File…" entry. */
const PICK_SUBTITLE = "pick-file";
type OptionsKind = DeskSheetKind;

const EMPTY_PLAYERS: { id: string; name: string }[] = [];
const EMPTY_VIDEOS: Video[] = [];
const EMPTY_OPTIONS: OptionItem[] = [];
const EMPTY_RANKED: RankedStream[] = [];
const DEFAULT_AUDIO_OPTIONS: OptionItem[] = [{ id: "default", label: "Default" }];
const PICK_SUBTITLE_OPTION: OptionItem = { id: PICK_SUBTITLE, label: "Add from a File…", heading: "On This Computer" };
const DOCK_CROP_SIZE = [192, 168] as const;
const SPEED_OPTIONS: OptionItem[] = SPEEDS.map((r) => ({ id: String(r), label: speedLabel(r) }));
const WINDOW_OPTIONS: OptionItem[] = [
  { id: "normal", label: "Normal" },
  { id: "pinned", label: "Pinned on top" },
];
const SLEEP_OPTIONS_VIDEO = SLEEP_CHOICES.map((c) => (c.id === "episode" ? { ...c, label: "When this video ends" } : c));
const episodeStill = (v: Video) => stillFor(v.id) ?? v.thumbnail;
const NOOP = () => {};
const START_LOG_MAX_STEPS = 200;
const START_LOG_SAME_STEP_MS = 250;
const VOLUME_PERSIST_DEBOUNCE_MS = 300;


export function Player({
  type,
  metaId,
  videoId,
  stream,
  shuffle = false,
  startParty: autoParty = false,
  leaving = false,
}: {
  type: ContentType;
  metaId: string;
  videoId: string;
  stream?: Stream;
  /** The show's episodes in random order; nothing is saved or scrobbled (lib/playback/shuffle.ts). */
  shuffle?: boolean;
  /** Automatically open a Watch Party room once playback starts (one-click "Watch Together" from Detail). */
  startParty?: boolean;
  /** Route already popped; only the exit fade is left. Ignore input. */
  leaving?: boolean;
}) {
  const { back, navigate, replace, tab } = useNavigation();
  // TV mode keeps the window fullscreen: no fullscreen toggle, and Esc simply goes back.
  const tv = useTvMode();
  // With a controller in TV mode, controls show the button that triggers them.
  const pad = usePadGlyph(tv);
  // On Android the system bars hide while the player is open (#178), and come back when it closes.
  useEffect(() => {
    setImmersive(true);
    return () => setImmersive(false);
  }, []);
  // Signal active playback so background auth/account refreshes defer destructive gate unmounts until exit.
  useEffect(() => {
    if (leaving) return;
    setPlaybackActive(true);
    return () => setPlaybackActive(false);
  }, [leaving]);
  // A link pasted into a watch party (#136): no title behind it, so no title page, episodes, sources,
  // progress or lookups by id; it plays the URL it came with.
  const link = isLinkId(metaId) ? stream?.url : undefined;
  // A YouTube video's link plays in YouTube's own embedded player (#201), never in mpv.
  const ytId = link ? youtubeId(link) : undefined;
  // On Android YouTube's player can't go in a frame (lib/platform canEmbedOtherSites): the video opens in YouTube.
  const ytOutside = ytId && !canEmbedOtherSites() ? ytId : undefined;
  // Otherwise it plays in the app with YouTube's own controls, and nothing of ours over it (#384: YouTube's
  // terms forbid drawing over any part of an embedded player): a bar above it, the party panel beside it.
  const ytFramed = !!ytId && !ytOutside;
  // A video file on this device (#204): its title is the file or its folder (lib/localFiles), its
  // source the file itself, and where it stopped is kept on this device; nothing is looked up online.
  const local = isFileId(metaId);
  const { data: meta, isPending: metaPending } = useMeta(type, metaId, !isLinkId(metaId) && !local);
  // The loading screen draws the title page's logo and backdrop (#391).
  const art = useLoadingArt(meta, metaPending && !isLinkId(metaId) && !local, videoId);
  // Its languages are Settings → Anime's for an anime (#235).
  const { settings, anime, original } = useTitleSettings(type, videoId);
  const { touch, form, compact } = useFormFactor();
  // Engine: embedded mpv when installed (plays every codec, AC3/DTS audio, every
  // subtitle format), else the WebView's own <video>. `forceHtml` allows "Fix Playback"
  // to fall back to the built-in player for a session.
  const [forceHtml, setForceHtml] = useState(false);
  const engineQuery = useQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity });
  const engine: "mpv" | "html" | "youtube" | null = ytId
    ? "youtube"
    : forceHtml
      ? "html"
      : engineQuery.isFetched
        ? engineQuery.data
          ? "mpv"
          : "html"
        : null;
  const mpv = useMemo(() => new MpvMedia(), []);
  const yt = useMemo(() => new YouTubeMedia(), []);
  const ytBridge = useYouTubeEmbedBridge(engine === "youtube");
  const [ytFrame, setYtFrame] = useState<HTMLIFrameElement | null>(null);
  useEffect(() => (ytFrame ? yt.attach(ytFrame) : undefined), [yt, ytFrame]);
  // TV's Captions menu (#434): the language YouTube's embed loads with captions on (null for its own default),
  // and whether it starts by itself: loaded again while paused, it stays paused.
  const [ytEmbed, setYtEmbed] = useState<{ captions: string | null; autoplay: boolean }>({ captions: null, autoplay: true });
  const ytSpeed = useYouTubeSpeed(yt);
  // Watch party: signed-in profiles only. Joining the room's video, look for the file it's on.
  const { profile } = useAccount();
  const canParty = partyAvailable() && !!profile;
  const [roomHint] = useState(() => {
    const p = getParty()?.playback;
    return p?.media.videoId === videoId ? p.media.hint : undefined;
  });
  // What the loading screen lists as it happens (and copies for a bug report).
  // Kept in an external store so loading / torrent peer steps only re-render PlayerStatus, never root Player.
  const startLog = useStartLogStore();
  const logStep = startLog.add;
  useEffect(() => {
    if (engine === "mpv") logStep("Player: mpv", "info", "player");
    else if (engine === "youtube") logStep("Player: YouTube's embedded player", "info", "player");
    // What the built-in player can't do depends on the file's codecs and the machine, not on MKV (test report 1, item 23).
    else if (engine === "html")
      logStep("Player: built-in (mpv isn't installed, so some files may not play: AC3/DTS audio, HEVC where the system can't decode it)", "info", "player");
  }, [engine, logStep]);
  const startedRef = useRef(false);
  const sourceStartedCheck = useCallback(() => startedRef.current, []);
  const playStream = stream ?? (local ? fileStream(videoId) : undefined);
  const source = useSource(type, metaId, videoId, playStream, roomHint, logStep, sourceStartedCheck);
  const sourceStateRef = useRef(source.state);
  sourceStateRef.current = source.state;

  const [videoEl, setVideoEl] = useState<HTMLVideoElement | null>(null);
  /** What plays in the app; `media` is what the controls drive, an AirPlay receiver's element while casting with mpv. */
  const baseMedia: MediaLike | null = engine === "mpv" ? mpv : engine === "youtube" ? yt : videoEl;
  const baseRef = useRef<MediaLike | null>(null);
  baseRef.current = baseMedia;
  const videoRef = useRef<MediaLike | null>(null);
  const [paused, setPaused] = useState(true);
  const [buffering, setBuffering] = useState(true);
  // Until the first frame actually plays, the loading screen stays up.
  const [started, setStarted] = useState(false);
  startedRef.current = started;
  // Narrow Watch Party summary so heartbeats, chat, notes, and reactions never re-render root Player.
  const [partySummary, setPartySummary] = useState(() => {
    const p = getParty();
    return { inParty: !!p, members: p?.members.length ?? 0 };
  });
  const onPartySummary = useCallback((inParty: boolean, members: number) => {
    setPartySummary((prev) => (prev.inParty === inParty && prev.members === members ? prev : { inParty, members }));
  }, []);
  const inParty = partySummary.inParty;
  const partyMembers = partySummary.members;

  // --- Progress -------------------------------------------------------------
  // Before AirPlay: leaving the player saves the receiver's position before the cast ends.
  const current = useMemo(() => meta?.videos?.find((v) => v.id === videoId), [meta, videoId]);
  // An episode shuffle picked leaves progress, Continue Watching and the scrobbles as they were: a random
  // episode isn't where you are in the show. The one shuffle was turned on in keeps its own.
  const shuffled = shuffle && type === "series";
  const [shuffling, setShuffling] = useState(shuffled);
  useEffect(() => setShuffling(shuffled), [shuffled, videoId]);
  const { save, saveIfDue } = useProgressSaver({ media: videoRef, meta, type, metaId, videoId, current, state: source.state, keep: !shuffled });
  useTraktScrobble({ media: videoRef, videoId, type, playing: started && !paused, enabled: !local && !shuffled });
  useSimklScrobble({ media: videoRef, videoId, type, playing: started && !paused, enabled: !local && !shuffled });

  const [notice, flashNotice] = useNotice();
  const onChromecastProblem = useCallback((text: string) => flashNotice(text, 5000), [flashNotice]);

  // --- AirPlay (#19) ----------------------------------------------------------
  const playingUrl = source.state.status === "ready" && started ? source.state : undefined;
  const playingHeaders = useMemo(() => (playingUrl ? requestHeaders(playingUrl.stream) : null), [playingUrl]);
  const airplay = useAirPlay({
    media: baseMedia,
    video: engine === "html" ? videoEl : null,
    url: playingUrl?.url,
    headers: playingHeaders,
    // YouTube's player has no file to hand over.
    enabled: !inParty && engine !== "youtube",
  });
  // --- Chromecast (#443): the same link on a TV, this player its remote -------------------------
  const chromecast = useChromecast({
    media: baseMedia,
    url: playingUrl?.url,
    headers: playingHeaders,
    title: current ? `${episodeCode(current.season, current.episode)} · ${current.title}` : (meta?.name ?? stream?.name ?? ""),
    subtitle: current ? meta?.name : undefined,
    artwork: meta?.background ?? meta?.poster,
    // Never with a watch party or AirPlay; YouTube's player has its own.
    enabled: !inParty && engine !== "youtube" && !airplay.casting,
    onProblem: onChromecastProblem,
  });
  const airplayPickRef = useRef(airplay.pick);
  airplayPickRef.current = airplay.pick;
  const stableAirplayPick = useCallback(() => airplayPickRef.current(), []);
  const stableAirplay = useMemo(
    () => ({ available: airplay.available, casting: airplay.casting, pick: stableAirplayPick }),
    [airplay.available, airplay.casting, stableAirplayPick],
  );
  const chromecastRef = useRef(chromecast);
  chromecastRef.current = chromecast;
  const stableCastStart = useCallback((d: Parameters<typeof chromecast.start>[0]) => chromecastRef.current.start(d), []);
  const stableCastStop = useCallback(() => chromecastRef.current.stop(), []);
  const stableChromecast = useMemo(
    () => ({
      available: chromecast.available,
      casting: chromecast.casting,
      devices: chromecast.devices,
      start: stableCastStart,
      stop: stableCastStop,
    }),
    [chromecast.available, chromecast.casting, chromecast.devices, stableCastStart, stableCastStop],
  );
  /** The video plays on a TV (AirPlay or Chromecast): this player is its remote. */
  const castingAway = airplay.casting || !!chromecast.casting;
  const media: MediaLike | null = airplay.media ?? chromecast.media ?? baseMedia;
  // What the player did while it played, for "Copy Watch Log" (dev builds only, #424).
  useWatchLog(media, videoId);
  videoRef.current = media;
  /** Why the link check turned the built-in player's source down (mpv reports its own). */
  const linkError = useRef<string | null>(null);
  // Past 100% only mpv can play (Settings → Subtitles & Audio): a <video>, AirPlay's included, stops at 100%.
  const maxVolume = usePref("maxVolume");
  const holdSpeed = usePref("holdSpeed");
  const pauseShowsControls = usePref("pauseShowsControls");
  const showPlayingFormat = usePref("showPlayingFormat");
  const secondSubtitles = usePref("secondSubtitles");
  const volumeTop = engine === "mpv" && !castingAway ? maxVolume : 1;
  // Where the system owns the volume (phones, tablets, TV mode) the player plays at full volume and leaves
  // the volume keys, and their level display, to the system.
  const systemSound = systemVolume || tv;
  // Volume & mute live in a lightweight store so 60Hz slider drags/swipes never re-render root Player or stall localStorage.
  const volumeStore = useVolumeStore();
  volumeStore.syncEnv(media, volumeTop, systemSound);
  useEffect(() => {
    volumeStore.applyToMedia();
  }, [volumeStore, media, volumeTop, systemSound]);
  useEffect(() => {
    const flush = () => volumeStore.flushPersist();
    window.addEventListener("pagehide", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      volumeStore.flushPersist();
    };
  }, [volumeStore]);
  // Sleep timer (#270): off at every start; 1s/4Hz ticking and volume fade stay out of root Player renders.
  const sleep = useSleepController(media, volumeStore.setSleepGain);
  useEffect(() => {
    if (!sleep.asleep) return;
    videoRef.current?.pause();
    save();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sleep.asleep]);
  const [fullscreen, setFullscreen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [ended, setEnded] = useState(false);
  const [nextDismissed, setNextDismissed] = useState(false);
  const [options, setOptions] = useState<OptionsKind | null>(null);
  // The Watch Party panel is a party surface (lib/party/surface.ts, #247): another one coming up closes it.
  const partySurface = usePartySurface();
  useEffect(() => {
    if (options !== "party") return;
    openPartySurface("panel");
    return () => closePartySurface("panel");
  }, [options]);
  const lastSurface = useRef(partySurface);
  useEffect(() => {
    if (lastSurface.current === "panel" && partySurface !== "panel") setOptions((o) => (o === "party" ? null : o));
    lastSurface.current = partySurface;
  }, [partySurface]);
  const updateSettings = useUpdateSettings();
  const updateSettingsMutate = updateSettings.mutate;
  const rememberSpeed = !!settings?.rememberSpeed;
  // Settings → Playback → "Remember playback speed" (settings may arrive after the player opens).
  const [picked, setPicked] = useState<number>();
  const rate = picked ?? (settings?.rememberSpeed && settings.playbackSpeed > 0 ? settings.playbackSpeed : 1);
  const pendingSpeedRef = useRef<number | null>(null);
  const speedPersistTimerRef = useRef<number | undefined>(undefined);
  const flushSpeedPersist = useCallback(() => {
    if (speedPersistTimerRef.current !== undefined) {
      window.clearTimeout(speedPersistTimerRef.current);
      speedPersistTimerRef.current = undefined;
    }
    if (pendingSpeedRef.current !== null) {
      const next = pendingSpeedRef.current;
      pendingSpeedRef.current = null;
      updateSettingsMutate({ playbackSpeed: next });
    }
  }, [updateSettingsMutate]);
  useEffect(() => {
    window.addEventListener("pagehide", flushSpeedPersist);
    return () => {
      window.removeEventListener("pagehide", flushSpeedPersist);
      flushSpeedPersist();
    };
  }, [flushSpeedPersist]);
  const setRate = useCallback(
    (r: number) => {
      setPicked(r);
      if (!rememberSpeed) return;
      pendingSpeedRef.current = r;
      if (speedPersistTimerRef.current !== undefined) window.clearTimeout(speedPersistTimerRef.current);
      speedPersistTimerRef.current = window.setTimeout(flushSpeedPersist, VOLUME_PERSIST_DEBOUNCE_MS);
    },
    [rememberSpeed, flushSpeedPersist],
  );
  const seekStep = settings?.seekStep ?? 10;
  // Each seek from the centre buttons, a double-tap, or the seek keys (and so the controller): SkipTransport shows the jump.
  const [kicks, setKicks] = useState({ back: 0, forward: 0 });
  const kick = useCallback((dir: "back" | "forward") => setKicks((k) => ({ ...k, [dir]: k[dir] + 1 })), []);
  const hideAfter = Math.max(1, settings?.controlsHideSecs ?? 2) * 1000;
  const countdown = Math.max(3, settings?.autoplayCountdown ?? 8);
  const timeDisplay = settings?.timeDisplay ?? "remaining";
  // Subtitle look (saved) and timing offset (this source of this episode, remembered on this device, #418).
  const subStyle = settings?.subtitleStyle ?? DEFAULT_SUBTITLE_STYLE;
  const subtitleCueStyle = useMemo(() => (engine === "html" ? subtitleCueVars(subStyle) : undefined), [engine, subStyle]);
  const playingStream = source.state.status === "ready" ? source.state.stream : undefined;
  const memoryKey = trackMemoryKey(videoId, playingStream);
  const [subDelay, setSubDelay] = useState(0);
  const pendingSubDelayRef = useRef<{ key: string | undefined; videoId: string; delay: number } | null>(null);
  const subDelayPersistTimerRef = useRef<number | undefined>(undefined);
  const flushSubDelayPersist = useCallback(() => {
    if (subDelayPersistTimerRef.current !== undefined) {
      window.clearTimeout(subDelayPersistTimerRef.current);
      subDelayPersistTimerRef.current = undefined;
    }
    if (pendingSubDelayRef.current !== null) {
      const { key, videoId: vid, delay } = pendingSubDelayRef.current;
      pendingSubDelayRef.current = null;
      rememberTracks(key, vid, { delay });
    }
  }, []);
  useEffect(() => {
    flushSubDelayPersist();
    setSubDelay(recallTracks(memoryKey)?.delay ?? 0);
  }, [memoryKey, flushSubDelayPersist]);
  useEffect(() => {
    window.addEventListener("pagehide", flushSubDelayPersist);
    return () => {
      window.removeEventListener("pagehide", flushSubDelayPersist);
      flushSubDelayPersist();
    };
  }, [flushSubDelayPersist]);
  const changeSubDelay = useCallback(
    (delay: number) => {
      setSubDelay(delay);
      pendingSubDelayRef.current = { key: memoryKey, videoId, delay };
      if (subDelayPersistTimerRef.current !== undefined) window.clearTimeout(subDelayPersistTimerRef.current);
      subDelayPersistTimerRef.current = window.setTimeout(flushSubDelayPersist, VOLUME_PERSIST_DEBOUNCE_MS);
    },
    [memoryKey, videoId, flushSubDelayPersist],
  );
  // --- Picture adjustments (per-video by default, persisted only if "Remember for all videos" is enabled) ---
  const [storedVideoAdjust] = useState(() => loadStoredVideoAdjust());
  const [videoAdjust, setVideoAdjust] = useState<VideoAdjust>(() =>
    storedVideoAdjust.remember ? storedVideoAdjust.adjust : { ...DEFAULT_VIDEO_ADJUST },
  );
  const [videoAdjustRemember, setVideoAdjustRemember] = useState<boolean>(() => storedVideoAdjust.remember);
  const videoAdjustRef = useRef(videoAdjust);
  videoAdjustRef.current = videoAdjust;
  const prevVideoIdForAdjust = useRef(videoId);
  useEffect(() => {
    if (prevVideoIdForAdjust.current === videoId) return;
    prevVideoIdForAdjust.current = videoId;
    if (!videoAdjustRemember) setVideoAdjust({ ...DEFAULT_VIDEO_ADJUST });
  }, [videoId, videoAdjustRemember]);
  const onVideoAdjustChange = useCallback(
    (next: VideoAdjust) => {
      setVideoAdjust(next);
      if (videoAdjustRemember) saveStoredVideoAdjust(next, true);
    },
    [videoAdjustRemember],
  );
  const onVideoAdjustRememberChange = useCallback((remember: boolean) => {
    setVideoAdjustRemember(remember);
    saveStoredVideoAdjust(videoAdjustRef.current, remember);
  }, []);
  const pictureModified = !isNeutralVideoAdjust(videoAdjust);
  const videoFilter = useMemo(() => (engine === "html" ? videoCssFilter(videoAdjust) : ""), [engine, videoAdjust]);
  const htmlVideoStyle = useMemo<React.CSSProperties | undefined>(() => {
    if (!subtitleCueStyle && !videoFilter) return undefined;
    return {
      ...subtitleCueStyle,
      ...(videoFilter ? { filter: videoFilter } : {}),
    };
  }, [subtitleCueStyle, videoFilter]);
  useEffect(() => {
    if (!media || !isMpv(media)) return;
    const apply = () => applyVideoAdjustToMpv(media, videoAdjust);
    apply();
    const onLoaded = () => {
      resetMpvVideoAdjustCache(media);
      applyVideoAdjustToMpv(media, videoAdjust);
    };
    return bindMediaEvents(media, ["loadedmetadata"], onLoaded);
  }, [media, videoAdjust]);
  useEffect(() => {
    return () => {
      if (baseRef.current && isMpv(baseRef.current)) {
        applyVideoAdjustToMpv(baseRef.current, DEFAULT_VIDEO_ADJUST);
        resetMpvVideoAdjustCache(baseRef.current);
      }
    };
  }, []);
  // --- Playback diagnostics HUD & Keyboard Shortcuts cheat sheet ---
  const [statsOpen, setStatsOpen] = useState(false);
  const toggleStats = useCallback(() => setStatsOpen((open) => !open), []);
  const closeStats = useCallback(() => setStatsOpen(false), []);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const toggleShortcuts = useCallback(() => setShortcutsOpen((open) => !open), []);
  const closeShortcuts = useCallback(() => setShortcutsOpen(false), []);
  // --- Chapters (mpv MKV chapters) ---
  const [chapters, setChapters] = useState<MpvChapter[]>([]);
  useEffect(() => {
    if (!media || !isMpv(media)) {
      setChapters([]);
      return;
    }
    const sync = () => setChapters(media.chapters.length ? media.chapters.slice() : []);
    sync();
    return bindMediaEvents(media, ["chapters", "loadedmetadata", "durationchange"], sync);
  }, [media]);
  // --- A-B Loop & Scene Bookmarks ---
  const showOsdRef = useRef<(payload: Omit<PlayerOsdMessage, "id">) => void>(NOOP);
  const onAbLoopHint = useCallback((hint: string) => {
    showOsdRef.current({ label: hint, kind: "loop" });
  }, []);
  const abLoop = useAbLoop(media, videoId, { onHint: onAbLoopHint });
  const abLoopRef = useRef(abLoop);
  abLoopRef.current = abLoop;
  const bookmarks = useVideoBookmarks(videoId);
  const onBookmarkAdded = useCallback((bm: VideoBookmark) => {
    showOsdRef.current({ label: "Bookmarked", detail: formatTime(bm.time), kind: "info" });
  }, []);
  const dropInstantBookmark = useCallback(() => {
    const t = videoRef.current?.currentTime ?? 0;
    const created = addBookmark(videoId, t);
    if (created) onBookmarkAdded(created);
  }, [videoId, onBookmarkAdded]);
  const [subSettingsOpen, setSubSettingsOpen] = useState(false);
  // The system's file dialog hands mpv the file: desktop, not while another screen plays.
  const canPickSubtitle = isDesktop && engine === "mpv" && !castingAway;
  // mpv: the line heard before (-1) or after (1) shows now; the delay that makes it is this source's, like any other.
  const stepLine = useCallback(
    async (by: 1 | -1) => {
      if (engine !== "mpv") return;
      await mpv.command("sub-step", by).catch(warnFailed("sub-step"));
      const delay = await mpv.command("get_property", "sub-delay").catch(() => null);
      if (typeof delay === "number") changeSubDelay(Math.round(delay * 100) / 100);
    },
    [engine, mpv, changeSubDelay],
  );
  // Sound ahead of or behind the picture, remembered for this source like the subtitle delay (mpv only).
  const [audioDelay, setAudioDelay] = useState(0);
  useEffect(() => setAudioDelay(recallTracks(memoryKey)?.audioDelay ?? 0), [memoryKey]);
  const changeAudioDelay = useCallback(
    (seconds: number) => {
      setAudioDelay(seconds);
      rememberTracks(memoryKey, videoId, { audioDelay: seconds });
    },
    [memoryKey, videoId],
  );
  const [audioSettingsOpen, setAudioSettingsOpen] = useState(false);
  useEffect(() => {
    if (engine !== "mpv") return;
    // An mpv option: it outlives the file, so each load gets this source's own (0 for most).
    const apply = () => void mpv.set("audio-delay", audioDelay);
    apply();
    return bindMediaEvents(mpv, ["loadedmetadata"], apply);
  }, [engine, mpv, audioDelay]);

  // Subtitle add-ons match on the file's size and name (React Query compares keys by value).
  // Track state lives in TracksBridge + tracksStore so track/addon updates & pref changes never re-render root Player.
  const playingFile = useMemo(() => videoFile(playingStream), [playingStream]);
  const tracksPrefs = useMemo(
    () => ({
      audio: settings?.audioLanguage ?? "",
      subtitle: settings?.subtitleLanguage ?? "",
      subtitleMode: settings?.subtitleMode ?? ("always" as const),
    }),
    [settings?.audioLanguage, settings?.subtitleLanguage, settings?.subtitleMode],
  );
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const onTrackPrefChange = useCallback(
    (patch: { audioLanguage?: string; subtitleLanguage?: string }) =>
      updateSettingsMutate(rememberLanguage(settingsRef.current, anime, original, patch)),
    [updateSettingsMutate, anime, original],
  );
  const tracksStore = useTracksStore();

  // Optional seek-bar thumbnails (Seekr). Keyed to whole seconds of duration:
  // the API aligns cues to the length of the release being played.
  const durationS = useMediaTime(media, (t) => Math.round(t.duration));
  const seekrEnabled = !!settings?.seekPreviews && !!settings?.seekrKey && durationS > 0 && !link && !local;
  const { data: seekTrack, isFetching: seekrFetching } = useQuery({
    queryKey: keys.seekr(videoId, durationS),
    queryFn: () => api.seekPreviews(videoId, durationS * 1000),
    enabled: seekrEnabled,
    staleTime: Infinity,
    retry: false,
  });
  // Keyless native fallback (`thumbfast`-style): active whenever timeline previews are on,
  // mpv is playing a finite non-YouTube video, and Seekr hasn't provided a sprite track.
  const activeSourceUrl = source.state.status === "ready" ? source.state.url : "";
  const livePreview = useLiveThumbs({
    enabled: !!settings?.seekPreviews && engine === "mpv" && started && !ytFramed && !seekTrack && !(seekrEnabled && seekrFetching),
    durationS,
    sessionKey: `${videoId}:${activeSourceUrl}`,
  });

  // --- Chrome visibility --------------------------------------------------
  // Paused on a stepped frame, the controls hide after the set time, not the paused wait (#346).
  const frameSteps = useStepping(paused, buffering);
  // YouTube's bar stays out of the way while paused too: showing it moves the picture (#384).
  // Settings → Playback can leave the picture clear on pause: the controls then come only with input.
  const { chrome, poke, hide: hideChrome, controlHover } = usePlayerChrome(hideAfter, paused && pauseShowsControls && !frameSteps.stepping && !ytFramed);
  const onPoke = useCallback(() => poke(), [poke]);
  const onHoldHide = useCallback(() => hideChrome("hold speed"), [hideChrome]);
  // Press and hold on the picture: faster until let go (Settings → Playback). Not in a party, nor on YouTube's own player.
  // Hides chrome immediately when 2x kicks in so the bars and touch's 45% dim never obscure the sped-up video.
  const hold = useHoldSpeed(holdSpeed > 0 && !inParty && !ytFramed && started, started && !paused, onHoldHide);
  const playRate = hold.held ? holdSpeed : rate;
  const [scrubbing, setScrubbing] = useState(false);
  const onScrubChange = useCallback(
    (active: boolean) => {
      setScrubbing(active);
      if (!active) poke(false, "scrub");
    },
    [poke],
  );
  // The focus ring shows only for focus moved by the keyboard, never after a click (#329).
  const keyFocus = useKeyboardFocus();
  const ready = source.state.status === "ready" && !error;
  // The top bar's "More" menu (#396) keeps the controls up while it's open.
  const [moreOpen, setMoreOpen] = useState(false);
  const [moreEverOpened, setMoreEverOpened] = useState(false);
  const [sourceMenu, setSourceMenu] = useState<{ r: RankedStream; anchor: HTMLElement } | null>(null);
  // Playing on a TV, nobody watches this screen: the controls that drive the TV stay up.
  // Phones and tablets: locked against touches (TouchLock.tsx), the controls stay hidden.
  const touchLock = useTouchLock(touch && !tv);
  const touchLockFnRef = useRef(touchLock.lock);
  touchLockFnRef.current = touchLock.lock;
  const onTouchLock = useCallback(() => touchLockFnRef.current(), []);
  const interactiveOverlayOpen = shortcutsOpen || !!sourceMenu || sleep.warning || sleep.asleep;
  const chromeVisible =
    !touchLock.locked &&
    !hold.held &&
    (chrome.visible ||
      scrubbing ||
      !!options ||
      moreOpen ||
      interactiveOverlayOpen ||
      !ready ||
      !started ||
      airplay.casting ||
      !!chromecast.casting);
  const cursorHidden = !ytFramed && !chromeVisible && !interactiveOverlayOpen;
  useEffect(() => {
    if (!cursorHidden) return;
    setPlayerCursorHidden(true);
    return () => setPlayerCursorHidden(false);
  }, [cursorHidden]);
  // YouTube's bar (#384) collapses once the video has played, and says what the party's hold says once it lasts.
  const [ytPlayed, setYtPlayed] = useState(false);
  useEffect(() => {
    if (ytFramed && started && !paused) setYtPlayed(true);
  }, [ytFramed, started, paused]);
  // Whether the controls showed when the press on the picture began: the
  // player's own pointerdown shows them before the click, so a tap that should
  // bring them back would otherwise hide them again at once.
  const chromeAtPress = useRef(false);
  const chromeBeforeTap = useRef(false);
  const touchChain = useRef<{ side: "back" | "forward"; until: number } | null>(null);

  // --- Current / next episode ---------------------------------------------
  const animeSkipFiller = usePref("animeSkipFiller");
  // The episode order chosen for the show on its page (lib/library/episodeOrder.ts): Up Next, autoplay and the
  // Episodes panel follow it; undefined: as aired.
  const order = useEpisodeOrders(local ? undefined : meta).view;
  // With "Skip filler" on, the next episode that isn't filler; `skipped` says how many were passed over.
  const { next, skipped } = useMemo(() => {
    // Shuffling: one not played yet in this run, picked once per episode so Up Next doesn't change under you.
    if (shuffling && meta) {
      noteShuffled(metaId, videoId);
      return { next: shuffledNext(meta, videoId), skipped: [] as Video[] };
    }
    const after = (m: Meta, id: string) => (order ? nextInOrder(order, id) : nextVideo(m, id));
    let n = meta && type === "series" ? after(meta, videoId) : undefined;
    const skipped: Video[] = [];
    while (n && animeSkipFiller && playContext.isFiller(n.id) && meta) {
      skipped.push(n);
      n = after(meta, n.id);
    }
    return { next: n, skipped };
  }, [meta, type, videoId, animeSkipFiller, shuffling, metaId, order]);
  // A YouTube video is called by its own title once its player says it.
  const [ytTitle, setYtTitle] = useState<string | null>(null);
  // YouTube's player is up with its own controls (#384): the loading screen leaves them clear, even before it plays.
  const [ytShown, setYtShown] = useState(false);
  useEffect(() => {
    const onReady = () => setYtShown(true);
    yt.addEventListener("playerready", onReady);
    return () => yt.removeEventListener("playerready", onReady);
  }, [yt]);
  useEffect(() => {
    const onTitle = () => setYtTitle(yt.title);
    yt.addEventListener("titlechange", onTitle);
    return () => yt.removeEventListener("titlechange", onTitle);
  }, [yt]);
  const title = link ? ytTitle || stream?.name || linkLabel(link) : (meta?.name ?? "");
  const heading = local ? (current?.title ?? title) : current ? `${episodeCode(current.season, current.episode)} · ${current.title}` : title;

  // --- Watch party ------------------------------------------------------------
  // A link is its own file: no release name for others to look for.
  const hint = useMemo(() => (link ? undefined : streamHint(playingStream)), [link, playingStream]);
  const partyMedia = useMemo(
    () => (link ? linkMedia(link) : { type, metaId, videoId, label: heading || undefined }),
    [link, type, metaId, videoId, heading],
  );
  const startHere = useCallback(() => {
    const v = videoRef.current;
    if (!getParty() && profile && v) startParty({ ...partyMedia, hint }, v.currentTime, v.paused, profile);
  }, [profile, partyMedia, hint]);
  const autoPartyStarted = useRef(false);
  useEffect(() => {
    if (!autoParty || autoPartyStarted.current || !ready || !started || !profile || inParty || !videoRef.current) return;
    autoPartyStarted.current = true;
    const v = videoRef.current;
    startParty({ ...partyMedia, hint }, v.currentTime, v.paused, profile);
    setOptions("party");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoParty, ready, started, profile, inParty]);

  // --- mpv lifecycle ----------------------------------------------------------
  useEffect(() => {
    if (engine !== "mpv") return;
    void api.mpvWarm(getPrefs().mpvUserConfig);
    let alive = true;
    let dispose: (() => void) | undefined;
    void mpv.attach().then((d) => {
      if (alive) dispose = d;
      else d(); // this mount is already gone; drop only its own listeners
    });
    return () => {
      alive = false;
      dispose?.();
      mpv.stop();
    };
  }, [engine, mpv]);

  // Leaving the player: silence playback right away instead of playing audio through the 260 ms fade-out.
  useEffect(() => {
    if (!leaving) return;
    const v = baseRef.current;
    if (!v) return;
    if (v instanceof MpvMedia) v.stop();
    else v.pause();
  }, [leaving]);

  // Release any active network socket immediately when the built-in <video> unmounts.
  useEffect(() => {
    if (!videoEl) return;
    return () => {
      videoEl.pause();
      videoEl.removeAttribute("src");
      videoEl.load();
    };
  }, [videoEl]);

  // mpv draws in the native window *under* the page, so the page must be
  // see-through — but only once mpv has a picture. Until then the player is
  // an opaque black layer, so neither the page nor mpv's idle window shows.
  // Layout effect: the page turns clear (and back) in the same frame the
  // player does, never one frame apart.
  const seeThrough = engine === "mpv" && started;
  useLayoutEffect(() => {
    if (!seeThrough) return;
    document.documentElement.dataset.player = "mpv";
    return () => {
      delete document.documentElement.dataset.player;
    };
  }, [seeThrough]);

  // --- Load source ----------------------------------------------------------
  /** Where to pick up (Settings → Playback: resume on/off, rewind), or undefined to start over. */
  const resumePoint = (r?: Pick<Progress, "position" | "duration">) =>
    resumeFrom(r, { resume: settings?.resumePlayback !== false, rewind: settings?.resumeRewind ?? 0, watchedFraction: watchedFraction() });
  const resumed = useRef(false);
  /** Where a source that failed had got to: the next one carries on from there (not from where the episode was opened). */
  const reached = useRef<number | undefined>(undefined);
  const [reloadSeq, setReloadSeq] = useState(0);
  const [reconnecting, setReconnecting] = useState(false);
  const reconnectAttemptRef = useRef(0);
  const reconnectTimerRef = useRef<number | undefined>(undefined);
  const reconnectOnlineCleanupRef = useRef<(() => void) | undefined>(undefined);
  const cancelReconnectTimer = useCallback(() => {
    if (reconnectTimerRef.current !== undefined) {
      window.clearTimeout(reconnectTimerRef.current);
      reconnectTimerRef.current = undefined;
    }
    reconnectOnlineCleanupRef.current?.();
    reconnectOnlineCleanupRef.current = undefined;
  }, []);
  const clearReconnect = useCallback(() => {
    cancelReconnectTimer();
    setReconnecting(false);
  }, [cancelReconnectTimer]);
  useEffect(() => clearReconnect, [clearReconnect]);
  useEffect(() => {
    if (leaving) clearReconnect();
  }, [leaving, clearReconnect]);
  useEffect(() => {
    clearReconnect();
    reconnectAttemptRef.current = 0;
    if (source.state.status === "searching" || source.state.status === "resolving") {
      setError(null);
    }
  }, [source.state, clearReconnect]);

  useEffect(() => {
    // Always the app's own player: handing over to AirPlay and back isn't a new source.
    const v = baseRef.current;
    if (!v || source.state.status !== "ready") return;
    resumed.current = false;
    setError(null);
    setBuffering(true);
    watch(`source: ${describeStream(source.state.stream, source.state.url)}, ${engine}`);
    const volSnap = volumeStore.getLevelSnapshot();
    v.volume = sliderAmplitude(systemSound ? 1 : volSnap.volume, volumeTop) * sleep.store.getGain();
    v.muted = !systemSound && volSnap.muted;
    if (v instanceof MpvMedia) {
      // Start at the resume point (or where the watch party is) directly: no
      // fetching the opening of a network stream only to seek away from it.
      const start = startPosition(partyPosition(videoId), reached.current, resumePoint(source.resume ?? (local ? recentPosition(videoId) : undefined)));
      resumed.current = true;
      v.load(source.state.url, start, requestHeaders(source.state.stream), !!link);
      return () => {
        v.stop();
      };
    } else if (v instanceof YouTubeMedia) {
      resumed.current = true;
      v.load(partyPosition(videoId) ?? null);
    } else if (v instanceof HTMLVideoElement) {
      const url = source.state.url;
      const play = (src: string) => {
        v.src = src;
        v.play().catch(() => setPaused(true));
      };
      const release = () => {
        v.pause();
        v.removeAttribute("src");
        v.load();
      };
      linkError.current = null;
      if (isLocalFile(url)) {
        play(url);
        return release;
      }
      // The same link check mpv_load runs, so this player gets the warmed link and the same steps.
      let cancelled = false;
      const id = nextProbeId();
      const unlisten = listenProbe(id, (e) => logStep(...probeStep(e)));
      api
        .streamProbe(url, id, requestHeaders(source.state.stream), !!link)
        .then(
          (final) => !cancelled && play(final),
          (e) => {
            if (cancelled) return;
            linkError.current = errorMessage(e);
            logStep(errorMessage(e), "fail", "server");
            v.dispatchEvent(new Event("error"));
          },
        )
        .finally(() => void unlisten.then((f) => f()));
      return () => {
        cancelled = true;
        release();
      };
    }
    // Volume is applied by its own effect; only a new source or explicit reload reloads.
  }, [source.state, baseMedia, reloadSeq]);

  // Handing over to AirPlay or back: the controls show the new element's state at once.
  useEffect(() => {
    if (media) setPaused(media.paused);
  }, [media]);

  // mpv's own steps (link check, opening, buffering) go to the log until the picture starts.
  useEffect(() => {
    if (!media) return;
    const onStep = (e: Event) => {
      const d = (e as CustomEvent<StepDetail>).detail;
      if (!startedRef.current) logStep(d.text, d.tone, d.stage, d.key);
    };
    return bindMediaEvents(media, ["step"], onStep);
  }, [media, logStep]);

  // Phones and tablets: a finger up or down the right half sets the volume, the left the screen's brightness
  // (useSwipeLevels; Settings → Controls & TV turns it off). Not in TV mode, while locked or held, nor on YouTube's player.
  const swipeGestures = usePref("swipeGestures");
  const brightness = useScreenBrightness(touch && !tv);
  const brightnessSetRef = useRef(brightness.set);
  brightnessSetRef.current = brightness.set;
  const onBrightness = useCallback((level: number) => brightnessSetRef.current(level), []);
  const swipe = useSwipeLevels({
    enabled: touch && !tv && swipeGestures && !touchLock.locked && started && !ytFramed,
    begin: (side) => {
      if (hold.held) return null;
      if (side === "left") return brightness.level == null ? null : { level: brightness.level, max: 1 };
      const snap = volumeStore.getLevelSnapshot();
      return { level: snap.muted ? 0 : Math.min(snap.volume, volumeTop), max: volumeTop };
    },
    change: (side, level) => {
      if (side === "left") return brightness.set(level);
      volumeStore.setFromSwipe(level);
    },
  });
  useEffect(() => {
    if (videoRef.current) videoRef.current.playbackRate = inParty ? 1 : playRate;
  }, [playRate, source.state, media, inParty]);

  // A source that hangs before showing frame 1 shouldn't trap the viewer (party OR solo): move on to the next candidate.
  // Waits for baseMedia, preserves TORRENT_START_MS even inside a Watch Party, extends while file-loaded/buffer progress
  // advances (up to 3× limit), and stops the underlying player if no fallback remains.
  const sourceNext = source.next;
  useEffect(() => {
    if (!baseMedia || started || error || leaving || source.state.status !== "ready" || local || link) return;
    const isTorrent = !!source.state.stream.infoHash;
    const limit = isTorrent ? TORRENT_START_MS : inParty ? PARTY_START_MS : SOLO_START_MS;
    const maxLimit = limit * 3;
    const armedAt = Date.now();
    let timer: number | undefined;
    const onTimeout = () => {
      timer = undefined;
      const elapsedS = Math.max(1, Math.round((Date.now() - armedAt) / 1000));
      logStep(
        inParty ? `Not playing after ${elapsedS} s; the watch party is waiting` : `No picture after ${elapsedS} s; trying another source`,
        "warn",
        "player",
      );
      recordFail(source.kind);
      if (sourceNext()) {
        setStarted(false);
        flashNotice("That source was slow to start. Trying the next best one.", 3500);
      } else {
        const v = baseRef.current;
        if (v instanceof MpvMedia) v.stop();
        else if (v) v.pause();
        setError("This source timed out before video started.");
      }
    };
    const arm = (ms: number) => {
      if (timer !== undefined) window.clearTimeout(timer);
      timer = window.setTimeout(onTimeout, ms);
    };
    arm(limit);
    const onProgress = () => {
      if (startedRef.current) return;
      const remainingCap = armedAt + maxLimit - Date.now();
      if (remainingCap > 0) arm(Math.min(limit, remainingCap));
    };
    const unbind = bindMediaEvents(baseMedia, ["loadedmetadata", "progress"], onProgress);
    return () => {
      if (timer !== undefined) window.clearTimeout(timer);
      unbind();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a new attempt is a new source.state / reloadSeq
  }, [baseMedia, inParty, started, error, leaving, source.state, reloadSeq, local, link]);

  // Mid-playback stall recovery: if buffering runs continuously for 12s, offer a non-blocking source switch.
  const [stallPrompt, setStallPrompt] = useState(false);
  const [stallDismissed, setStallDismissed] = useState(false);
  useEffect(() => {
    setStallDismissed(false);
    setStallPrompt(false);
  }, [source.state]);
  useEffect(() => {
    if (!started || paused || ended || !buffering || castingAway || local || link || !!options || stallDismissed) {
      setStallPrompt(false);
      return;
    }
    const t = window.setTimeout(() => setStallPrompt(true), STALL_PROMPT_MS);
    return () => window.clearTimeout(t);
  }, [started, paused, ended, buffering, castingAway, local, link, options, stallDismissed]);

  const switchStalledSource = useCallback(() => {
    setStallPrompt(false);
    const at = videoRef.current?.currentTime;
    if (at != null && Number.isFinite(at) && at > 0) reached.current = at;
    recordFail(source.kind);
    if (sourceNext()) {
      clearReconnect();
      reconnectAttemptRef.current = 0;
      setStarted(false);
      logStep("Switched source after stall", "warn", "player");
      flashNotice("Switching to the next best source…", 3000);
    } else {
      setOptions("sources");
    }
  }, [source.kind, sourceNext, clearReconnect, logStep, flashNotice]);

  // 4-tier load shedding: while playback is starting or buffering, mark critical traffic active
  // so background readiness probes / next-episode warming yield bandwidth automatically.
  const criticalPlayback = !started || buffering;
  useEffect(() => {
    if (!criticalPlayback) return;
    return loadCoordinator.enterCritical();
  }, [criticalPlayback]);

  // Self-healing "Diagnose & Fix Playback" runner: classifies failures deterministically inside PlayerStatusHost
  // (so startLog & prefs never re-render root Player) and steps through safe non-destructive fixes.
  const [appliedFixes, setAppliedFixes] = useState<string[]>([]);
  const [lastFixLabel, setLastFixLabel] = useState<string | null>(null);

  useEffect(() => {
    if (started && lastFixLabel) {
      flashNotice(`Fixed playback: ${lastFixLabel}. Saved on this device.`, 4500);
      setLastFixLabel(null);
    }
  }, [started, lastFixLabel, flashNotice]);

  const sourceRetry = source.retry;
  const retryPlayback = useCallback(() => {
    clearReconnect();
    reconnectAttemptRef.current = 0;
    setError(null);
    if (sourceStateRef.current.status === "ready") {
      setStarted(false);
      setBuffering(true);
      logStep("Retrying stream", "info", "player");
      setReloadSeq((n) => n + 1);
      return;
    }
    setStarted(false);
    sourceRetry();
  }, [clearReconnect, logStep, sourceRetry]);
  const runPlaybackFix = useCallback(
    (fix: FixAction) => {
      setAppliedFixes((prev) => [...prev, fix.id]);
      logStep(`Fix Playback: ${fix.label}`, "info", "player");
      clearReconnect();
      reconnectAttemptRef.current = 0;
      if (fix.id === "nextSource") {
        setError(null);
        if (sourceNext()) setStarted(false);
        else setOptions("sources");
        return;
      }
      if (fix.id === "htmlFallback") {
        setError(null);
        setStarted(false);
        setForceHtml(true);
        setLastFixLabel(fix.label);
        if (sourceStateRef.current.status !== "ready") sourceRetry();
        return;
      }
      setPrefs(fix.prefsPatch);
      setLastFixLabel(fix.label);
      setError(null);
      setStarted(false);
      if (sourceStateRef.current.status === "ready") {
        setBuffering(true);
        setReloadSeq((n) => n + 1);
        return;
      }
      sourceRetry();
    },
    [logStep, clearReconnect, sourceNext, sourceRetry],
  );

  // Debounce single-click play/pause on desktop mouse so double-click fullscreen never stutters.
  const clickTimer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(clickTimer.current), []);

  // Fullscreen carries over from the previous episode; Settings → Playback
  // can also start every video in it.
  const fullscreenApplied = useRef(false);
  useEffect(() => {
    if (!settings || fullscreenApplied.current) return;
    fullscreenApplied.current = true;
    void win.isFullscreen().then((fs) => {
      if (!fs && settings.startFullscreen && !tv) {
        void win.setFullscreen(true);
        setFullscreen(true);
      } else setFullscreen(fs);
    });
  }, [settings, tv]);

  // Settings → Playback → "Pause when minimized".
  const pauseOnMinimize = usePref("pauseOnMinimize");
  const discordPresence = usePref("discordPresence");
  const discordJoin = usePref("discordJoin");
  // A file on this device stays private: its name isn't shown on Discord.
  // The button (#153): this title in the viewer's own Polarity (only where the title is shown); in a party joinable
  // from Discord, Discord's own Join instead (#357).
  const { token: joinToken, party: joinParty } = useJoinDesk();
  const presenceLinks = useMemo(
    () => ({
      watch: (discordPresence === "title" && watchPage(type, metaId)) || undefined,
      join: joinToken && joinParty ? { party: joinParty, secret: joinToken, members: Math.max(1, partyMembers), ask: discordJoin !== "anyone" } : undefined,
    }),
    [discordPresence, type, metaId, joinToken, joinParty, partyMembers, discordJoin],
  );
  useDiscordPresence(media, meta, videoId, local ? "off" : discordPresence, presenceLinks);
  // The lock screen and media controls on phones, which keep the sound playing in the background (#461).
  useNowPlaying(media, meta, videoId);
  // What friends may see playing (#135); the same rule: never a file on this device.
  const friendsLabel = current?.season !== undefined && current.episode !== undefined ? `S${current.season}:E${current.episode}` : undefined;
  useEffect(() => {
    if (local || !meta?.name) return;
    setWatching({ type, metaId, title: meta.name, ...(friendsLabel ? { label: friendsLabel } : {}) });
    return () => setWatching(null);
  }, [local, type, metaId, meta?.name, friendsLabel]);
  useEffect(() => {
    if (!pauseOnMinimize) return;
    const unlisten = win.onResized(() => {
      void win.isMinimized().then((min) => {
        if (min && videoRef.current && !videoRef.current.paused) videoRef.current.pause();
      });
    });
    return () => void unlisten.then((f) => f());
  }, [pauseOnMinimize]);

  // Any deliberate input means someone's still there ("Still watching?").
  useResetAutoplayOnInput();

  // --- Media events (identical for <video> and mpv) ---------------------------
  const scheduleMidWatchReconnect = (reason: string, atOverride?: number): boolean => {
    if (source.halted() || source.state.status !== "ready" || leaving) return false;
    if (reconnectTimerRef.current !== undefined) return true;
    const v = videoRef.current;
    const at = atOverride ?? v?.currentTime;
    const hadProgress = startedRef.current || (reached.current != null && reached.current > 0);
    if (!hadProgress) return false;
    if (at != null && Number.isFinite(at) && at > 0) reached.current = at;
    // Don't waste retries on permanent HTML5 codec/format incompatibility (codes 3/4 unless premature EOF).
    if (v instanceof HTMLVideoElement && v.error && (v.error.code === 3 || v.error.code === 4) && atOverride === undefined) {
      return false;
    }
    const attemptIdx = reconnectAttemptRef.current;
    if (attemptIdx >= RECONNECT_BACKOFF_MS.length) {
      clearReconnect();
      return false;
    }
    reconnectAttemptRef.current = attemptIdx + 1;
    const delayMs = RECONNECT_BACKOFF_MS[attemptIdx];
    cancelReconnectTimer();
    setReconnecting(true);
    setBuffering(true);
    setEnded(false);
    logStep(`${reason} — reconnecting (${attemptIdx + 1}/${RECONNECT_BACKOFF_MS.length}) in ${(delayMs / 1000).toFixed(1)}s`, "warn", "player");
    flashNotice(`Connection interrupted. Reconnecting (${attemptIdx + 1}/${RECONNECT_BACKOFF_MS.length})…`, Math.max(delayMs + 1500, 3500));

    const triggerReload = () => {
      cancelReconnectTimer();
      setReloadSeq((n) => n + 1);
    };
    reconnectTimerRef.current = window.setTimeout(triggerReload, delayMs);
    const onOnline = () => {
      logStep("Network back online — reconnecting now", "info", "player");
      triggerReload();
    };
    window.addEventListener("online", onOnline, { once: true });
    reconnectOnlineCleanupRef.current = () => window.removeEventListener("online", onOnline);
    return true;
  };

  const handlers = {
    play: () => {
      setPaused(false);
      setEnded(false);
      // YouTube's bar collapses once it plays, wherever the play came from (#384).
      if (!ytFramed) poke(false, "play");
    },
    pause: () => {
      setPaused(true);
      save();
    },
    waiting: () => {
      setBuffering(true);
      if (!startedRef.current) logStep("Buffering", "info", "player", "buffer");
    },
    playing: () => {
      clearReconnect();
      reconnectAttemptRef.current = 0;
      setError(null);
      setBuffering(false);
      if (!startedRef.current) logStep("Playing", "ok", "player");
      setStarted(true);
    },
    canplay: () => {
      setBuffering(false);
      // When playback starts intentionally paused (Watch Party hold, early pause, or autoplay blocked),
      // its first frame is ready on screen: dismiss the loading overlay and cancel startup failover.
      if (videoRef.current?.paused) {
        clearReconnect();
        reconnectAttemptRef.current = 0;
        setError(null);
        if (!startedRef.current) logStep("Ready, paused", "ok", "player");
        setStarted(true);
      }
    },
    loadedmetadata: () => {
      const v = videoRef.current;
      if (!v) return;
      const start = startPosition(partyPosition(videoId), reached.current, resumePoint(source.resume ?? (local ? recentPosition(videoId) : undefined)));
      if (!resumed.current && start != null) v.currentTime = start;
      resumed.current = true;
      if (!startedRef.current) {
        const length = Number.isFinite(v.duration) ? ` · ${formatTime(v.duration)} long` : " · live or unknown length";
        logStep(`File opened${length}${start != null ? `, starting at ${formatTime(start)}` : ""}`, "ok", "player");
      }
    },
    // The time itself is read where it's shown (useMediaTime), not stored here.
    timeupdate: () => {
      const v = videoRef.current;
      if (!startedRef.current && v && !v.paused) setStarted(true);
      saveIfDue();
    },
    ended: () => {
      const v = videoRef.current;
      if (v && !isMpv(v) && !(v instanceof YouTubeMedia) && isPrematureEof(v.currentTime, v.duration)) {
        const at = v.currentTime;
        if (scheduleMidWatchReconnect("Stream ended unexpectedly", at)) return;
        if (at > 0 && Number.isFinite(at)) reached.current = at;
        recordFail(source.kind);
        if (source.next()) {
          clearReconnect();
          reconnectAttemptRef.current = 0;
          setStarted(false);
          logStep("Stream ended unexpectedly; trying the next source", "warn", "player");
          flashNotice("The stream cut off early. Trying the next best source.", 3500);
        } else {
          setError("Stream ended unexpectedly.");
        }
        return;
      }
      clearReconnect();
      setBuffering(false);
      setEnded(true);
      save();
    },
    seeking: () => {
      // Gone back from the end to watch again: the "up next" countdown must not go on behind it.
      const v = videoRef.current;
      if (v && Number.isFinite(v.duration) && v.currentTime < v.duration - 1) setEnded(false);
    },
    seeked: () => {
      const v = videoRef.current;
      if (!v) return;
      if (v instanceof MpvMedia) {
        if (!v.isBuffering) setBuffering(false);
      } else if (!(v instanceof HTMLVideoElement) || v.readyState >= 3) {
        setBuffering(false);
      }
    },
    error: () => {
      // The torrent engine was stopped in the background (#207): its reason stays on screen.
      if (source.halted()) return;
      // mpv exiting isn't this source's fault: moving on to the next source
      // would just start mpv again (and if it keeps exiting, loop through
      // every source).
      const exited = videoRef.current instanceof MpvMedia && videoRef.current.error?.playerExited;
      const el = videoRef.current;
      if (el instanceof HTMLVideoElement && el.error) {
        const kinds = ["", "loading was stopped", "network error", "couldn't decode it", "format not supported"];
        logStep(`Built-in player: ${kinds[el.error.code] ?? `error ${el.error.code}`}${el.error.message ? ` (${el.error.message})` : ""}`, "fail", "player");
      }
      // Only once a picture was up, and never 0: a source that fails before it starts leaves the last place alone.
      const at = videoRef.current?.currentTime;
      if (startedRef.current && at != null && Number.isFinite(at) && at > 0) reached.current = at;
      if (
        !exited &&
        scheduleMidWatchReconnect(el instanceof MpvMedia && el.error?.prematureEof ? "Stream ended unexpectedly" : "Stream interrupted")
      ) {
        return;
      }
      clearReconnect();
      if (!exited) recordFail(source.kind);
      if (!exited && source.next()) {
        reconnectAttemptRef.current = 0;
        setStarted(false);
        logStep("Trying the next source", "warn");
        flashNotice("That source didn't load. Trying the next best one.", 3500);
      } else {
        const v = videoRef.current;
        setError(
          v instanceof MpvMedia || v instanceof YouTubeMedia
            ? (v.error?.message ?? "This file couldn't be played.")
            : linkError.current
              ? linkError.current
              : isMac
              ? "This file's format needs mpv. Install it (brew install mpv) and Polarity will play it."
              : "This file's format needs mpv. Install mpv and Polarity will play it.",
        );
      }
    },
  };
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;
  useEffect(() => {
    if (!media) return;
    const names = Object.keys(handlersRef.current) as (keyof typeof handlers)[];
    const bound = names.map((n) => [n, () => handlersRef.current[n]()] as const);
    bound.forEach(([n, fn]) => media.addEventListener(n, fn));
    return () => bound.forEach(([n, fn]) => media.removeEventListener(n, fn));
  }, [media]);

  // --- Actions ----------------------------------------------------------------
  const sleepStateRef = useRef({ asleep: sleep.asleep, wake: sleep.wake });
  sleepStateRef.current = { asleep: sleep.asleep, wake: sleep.wake };

  const togglePlay = useCallback(() => {
    const v = videoRef.current;
    if (!v) return;
    if (sleepStateRef.current.asleep) {
      sleepStateRef.current.wake();
      v.play().catch(() => {});
      return;
    }
    if (v.paused) v.play().catch(() => {});
    else v.pause();
  }, []);

  // A seek leaves the stepped frame: the frame number goes with it.
  const { leave: leaveStep } = frameSteps;
  const seekBy = useCallback(
    (delta: number) => {
      const v = videoRef.current;
      if (!v || !Number.isFinite(v.duration) || v.duration <= 0) return;
      watch(`seek by the viewer: ${delta > 0 ? "+" : ""}${delta} s`);
      v.currentTime = Math.min(v.duration - 1, Math.max(0, v.currentTime + delta));
      leaveStep();
    },
    [leaveStep],
  );

  const seekTo = useCallback(
    (t: number, by = "the viewer") => {
      const v = videoRef.current;
      if (!v || !Number.isFinite(t) || !Number.isFinite(v.duration) || v.duration <= 0) return;
      const clamped = Math.min(v.duration, Math.max(0, t));
      watch(`seek by ${by}: to ${formatTime(clamped)}`);
      v.currentTime = clamped;
      leaveStep();
    },
    [leaveStep],
  );

  // Chapters jump straight to the nearest keyframe on mpv so high-bitrate remote streams don't stall on multi-second exact GOP decode.
  const seekChapter = useCallback(
    (t: number, by = "chapter") => {
      const v = videoRef.current;
      if (!v || !Number.isFinite(t) || !Number.isFinite(v.duration) || v.duration <= 0) return;
      const clamped = Math.min(v.duration, Math.max(0, t));
      watch(`seek by ${by}: to ${formatTime(clamped)}`);
      if (isMpv(v)) v.seekFast(clamped);
      else v.currentTime = clamped;
      leaveStep();
    },
    [leaveStep],
  );

  // --- Frame stepping (#243, #273): desktop only, with the keys -----------------
  // The rate frames are counted in: what mpv reads in the file, or what the built-in player measures as it plays.
  const [fps, setFps] = useState<number | null>(null);
  useEffect(() => {
    setFps(null);
    if (!isDesktop || !started || !media) return;
    if (isMpv(media)) {
      let live = true;
      void media.frameRate().then((f) => live && setFps(f));
      return () => void (live = false);
    }
    if (media === videoEl && videoEl) return measureFps(videoEl, setFps);
  }, [media, started, videoEl]);
  const fpsRef = useRef(DEFAULT_FPS);
  fpsRef.current = fps ?? DEFAULT_FPS;
  const { begin: beginStep, end: endStep } = frameSteps;
  const stepper = useMemo(
    () =>
      createFrameStepper(async (direction) => {
        const v = videoRef.current;
        // YouTube's player seeks to whole moments, not frames.
        if (!v?.duration || !startedRef.current || v instanceof YouTubeMedia) return;
        beginStep();
        try {
          await stepFrame(v, direction, fpsRef.current);
        } finally {
          endStep();
        }
      }),
    [beginStep, endStep],
  );

  const skipTo = useCallback((t: number) => seekTo(t, "a skip (intro, recap or credits)"), [seekTo]);
  const onAutoSkipped = useCallback((label: string) => flashNotice(label, 2500), [flashNotice]);
  const preferFileChapters = usePref("preferFileChapters");
  const autoSkipDelay = usePref("autoSkipDelay");
  const autoSkip = useMemo(
    () => ({ intro: !!settings?.autoSkip, recap: settings?.autoSkipRecaps ?? !!settings?.autoSkip }),
    [settings?.autoSkip, settings?.autoSkipRecaps],
  );
  const skip = useSkipSegments({
    videoId,
    started,
    autoSkip,
    autoSkipDelay,
    media,
    preferFile: preferFileChapters,
    seekTo: skipTo,
    onAutoSkipped,
    online: !link && !local,
  });
  const navigableChapters = useMemo(() => buildChapterList(chapters, durationS, skip.segments), [chapters, durationS, skip.segments]);
  const jumpChapter = useCallback(
    (dir: -1 | 1) => {
      const v = videoRef.current;
      if (!v || !navigableChapters.length) return;
      const target = adjacentChapterTime(navigableChapters, v.currentTime, dir);
      if (target === null) return;
      seekChapter(target, dir > 0 ? "next chapter" : "previous chapter");
      const idx = activeChapterIndex(navigableChapters, target);
      const ch = idx >= 0 ? navigableChapters[idx] : undefined;
      showOsdRef.current({
        label: ch?.title ?? (dir > 0 ? "Next chapter" : "Previous chapter"),
        detail: formatTime(target),
        kind: "seek",
      });
    },
    [navigableChapters, seekChapter],
  );
  const onNextChapter = useCallback(() => jumpChapter(1), [jumpChapter]);
  const onPrevChapter = useCallback(() => jumpChapter(-1), [jumpChapter]);

  // Crop mode (#148, #149, #183, #330): Fit, Crop black bars or Fill window, one setting (lib/settings/cropMode.ts)
  // the button, its shortcut, TV's binding and Settings → Advanced share. A phone or tablet has no window to make
  // fullscreen, so its button there does this. Autocrop takes the bars in the video off; Fill then crops what's
  // left to the window's shape (mpv's panscan, which the autocrop loop reads). Without mpv there's no autocrop:
  // the button skips Crop black bars and Fill covers the window with the whole frame. Kept on this device.
  const cropMode = usePref("cropMode");
  const canCrop = engine === "mpv";
  const crop = shownCropMode(cropMode, canCrop);
  const fill = crop === "fill";
  const nextCrop = nextCropMode(cropMode, canCrop);
  useEffect(() => {
    if (engine === "mpv") void mpv.set("panscan", fill ? 1 : 0);
  }, [engine, mpv, fill]);
  // Each press says which mode it is now: the picture alone doesn't always show it.
  const cycleCrop = useCallback(() => {
    const next = nextCropMode(getPrefs().cropMode, canCrop);
    setPrefs({ cropMode: next });
    flashNotice(cropModeLabel(next), 1500);
  }, [canCrop, flashNotice]);
  const pinch = usePinch((direction) => {
    if (!isDesktop) setPrefs({ cropMode: direction === "out" ? "fill" : "fit" });
  });

  // --- Pin window (#266): desktop only, where the system lets an app stay on top ---
  const [canPin, setCanPin] = useState(false);
  useEffect(() => {
    if (!isDesktop || tv) return setCanPin(false);
    let live = true;
    void win.canPin().then((ok) => live && setCanPin(ok));
    return () => void (live = false);
  }, [tv]);
  const [pinned, setPinned] = useState(false);
  const pinner = useMemo(() => createWindowPin(win, setPinned), []);
  // Leaving the player, or switching to TV mode, always unpins: the window is never left on top.
  useEffect(() => {
    if (tv) void pinner.unpin();
  }, [tv, pinner]);
  useEffect(() => () => void pinner.unpin(), [pinner]);
  const togglePin = useCallback(() => {
    const pinning = !pinner.pinned;
    void pinner.toggle().then(() => {
      // Said once, the first time: how to get out of it.
      if (!pinning || !pinner.pinned || pinHintSeen()) return;
      storeLocal(PIN_HINT, "1");
      const key = shortcutText("pinWindow");
      flashNotice(key ? `Window pinned, press ${key} to unpin` : "Window pinned", 3500);
    });
  }, [pinner, flashNotice]);

  // --- Picture in Picture on desktop: the window as a small player in a corner, on top of the others ---
  const canMini = canPin && !tv;
  const [mini, setMini] = useState(false);
  const miniPlayer = useMemo(() => createMiniWindow(win, setMini), []);
  // Leaving the player, or TV mode, puts the window back as it was.
  useEffect(() => {
    if (tv) void miniPlayer.leave();
  }, [tv, miniPlayer]);
  useEffect(() => () => void miniPlayer.leave(), [miniPlayer]);
  // Pin locks the window's size and place: never both at once.
  const toggleMini = useCallback(() => void pinner.unpin().then(() => miniPlayer.toggle()), [pinner, miniPlayer]);

  const fsExitingUntilRef = useRef(0);
  const escapePendingRef = useRef(false);
  const exitingRef = useRef(false);

  const toggleFullscreen = useCallback(async () => {
    if (tv) return;
    // From Picture in Picture, its own size first (fullscreen again if it was), then fullscreen.
    if (miniPlayer.mini) await miniPlayer.leave();
    const next = !(await win.isFullscreen());
    if (!next) fsExitingUntilRef.current = Date.now() + FS_EXIT_GUARD_MS;
    // Going fullscreen unpins first.
    await pinner.setFullscreen(next);
    setFullscreen(next);
  }, [tv, pinner, miniPlayer]);

  // Fade back to the page first, *then* leave fullscreen: resizing the window
  // while mpv's native picture is up is what flickers, so do it once the page
  // is opaque on top.
  const exit = useCallback(async () => {
    if (exitingRef.current) return;
    exitingRef.current = true;
    try {
      void save().finally(() => {
        for (const queryKey of [keys.progress(metaId), keys.continue, keys.history]) queryClient.invalidateQueries({ queryKey });
      });
      // Picture in Picture: the window's own size and place again (and fullscreen if it was, left below).
      if (miniPlayer.mini) await miniPlayer.leave();
      const fs = !tv && (await win.isFullscreen());
      back();
      if (fs) window.setTimeout(() => void win.setFullscreen(false), PLAYER_EXIT_MS);
    } catch {
      exitingRef.current = false;
    }
  }, [back, tv, miniPlayer, save, metaId]);

  /**
   * The Settings page a playback problem names. In TV mode (#435): both Sources and Add-ons stay in TV's own
   * Settings so remote/controller users are never booted into pointer-only desktop UI.
   */
  const openSettingsPage = useCallback(
    (page: "sources" | "addons" | "controls") => {
      if (tv) return tab({ name: "settings", page });
      void exit();
      openSettings(page);
    },
    [tv, tab, exit],
  );
  const onCustomizeShortcuts = useCallback(() => openSettingsPage("controls"), [openSettingsPage]);

  const playVideo = useCallback(
    (id: string, s?: Stream, keepShuffle = true) => {
      save();
      // A shuffle carries on (Next, autoplay, another source) until the viewer picks an episode themselves.
      replace({ name: "player", type, metaId, videoId: id, stream: s, shuffle: (shuffling && keepShuffle) || undefined });
    },
    [save, replace, type, metaId, shuffling],
  );
  // Up Next Play Queue handoff: consume queued items cleanly without regressing empty-queue nextVideo autoplay.
  const playQueue = usePlayQueue();
  const currentQueueKey = videoId || metaId;
  const isCurrentQueueItem = useCallback(
    (it: { metaId: string; videoId?: string }) => queueKeyOf(it) === currentQueueKey || (!it.videoId && it.metaId === metaId),
    [currentQueueKey, metaId],
  );
  useEffect(() => {
    if (!started || local || link) return;
    removeFromQueueByKey(metaId, videoId);
  }, [started, local, link, metaId, videoId]);
  const queuedNext = useMemo(
    () => (!inParty && !ytFramed ? playQueue.find((it) => !isCurrentQueueItem(it)) : undefined),
    [inParty, ytFramed, playQueue, isCurrentQueueItem],
  );
  const playQueuedNext = useCallback(() => {
    let item = consumeNextQueuedItem();
    while (item && isCurrentQueueItem(item)) {
      item = consumeNextQueuedItem();
    }
    if (!item) return false;
    save();
    if (item.videoId || item.type === "movie") {
      replace({ name: "player", type: item.type, metaId: item.metaId, videoId: item.videoId ?? item.metaId });
    } else {
      replace({ name: "detail", type: item.type, id: item.metaId, preview: queueItemToPreview(item) });
    }
    return true;
  }, [isCurrentQueueItem, save, replace]);
  const onPlayNext = useCallback(() => {
    if (queuedNext && playQueuedNext()) return;
    if (next) playVideo(next.id);
  }, [queuedNext, playQueuedNext, next, playVideo]);
  const previous = useMemo(
    () => (meta && type === "series" && !local ? (order ? previousInOrder(order, videoId) : previousVideo(meta, videoId)) : undefined),
    [meta, type, local, order, videoId],
  );
  const onPlayPrevious = useCallback(() => {
    if (previous) playVideo(previous.id);
  }, [previous, playVideo]);
  /** An episode the viewer picked from the list: in the show's order again. */
  const pickEpisode = useCallback((id: string) => playVideo(id, undefined, false), [playVideo]);
  /** Shuffle on (a run starting from this episode) or off; this episode plays on either way. */
  const toggleShuffle = useCallback(() => {
    if (!shuffling) startShuffle(metaId, videoId);
    setShuffling(!shuffling);
    flashNotice(shuffling ? "Shuffle off" : "Shuffle on: episodes in random order, your progress left as it is", 3000);
  }, [shuffling, metaId, videoId, flashNotice]);

  // --- Episodes & sources pickers -------------------------------------------
  // Heavy episode/source lists, filters, readiness probes, and downloads/recentFiles hooks live inside
  // the gated sheet/overlay hosts so closed menus do zero work during playback.
  const { data: progress } = useProgress(metaId);
  const progressById = useMemo(() => progressMap(progress), [progress]);
  const [pickSeason, setPickSeason] = useState<number>();
  const currentKey = source.state.status === "ready" ? streamKey(source.state) : undefined;
  // A source's "i" panel (#229); on TV, the row's menu that leads to it. The playing source adds what the player reports.
  const sourceInfo = useSourceInfo(tv);
  const showSourceInfoRef = useRef<(r: RankedStream, anchor: HTMLElement) => void>(() => {});

  // --- Keyboard: instant, never animated -------------------------------------
  // A panel opened from a key (or a pad button) is there at once; a click keeps the frosted materialize.
  const [optionsByKey, setOptionsByKey] = useState(false);
  useEffect(() => {
    if (!options) setOptionsByKey(false);
  }, [options]);
  const toggleOptions = useCallback((o: OptionsKind) => {
    setOptionsByKey(true);
    setOptions((open) => (open === o ? null : o));
  }, []);
  const openOptions = useCallback((o: OptionsKind) => setOptions(o), []);
  // The page underneath has the keyboard already while the player fades out; the torrent notice has it while it's up.
  const torrentNotice = source.state.status === "notice";
  const powerKeysActive = !leaving && !torrentNotice && !ytFramed && !shortcutsOpen;
  // Track shiftKey in capture phase so Shift+I / Shift+P / Shift+N never collide with bare i/p/n player bindings,
  // and handle b (A-B loop), Shift+B (instant bookmark), and Shift+I (Playback Info stats HUD) cleanly.
  const lastKeyShiftRef = useRef(false);
  useEffect(() => {
    if (!powerKeysActive) {
      lastKeyShiftRef.current = false;
      return;
    }
    const onCaptureKeyDown = (e: KeyboardEvent) => {
      lastKeyShiftRef.current = e.shiftKey && e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey;
      if (e.defaultPrevented || e.repeat || e.isComposing || isSettingsOpen()) return;
      if (e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement) return;
      const target = e.target instanceof Element ? e.target : null;
      if (target instanceof HTMLElement && target.isContentEditable) return;
      if (
        target?.closest?.(
          "[contenteditable='true'], [contenteditable=''], [aria-haspopup=listbox], [role=listbox], .srcf-popover, [role=menu], .party-link-confirm, .source-info, .tv-source-menu",
        )
      ) {
        return;
      }
      if (target?.closest?.(BLOCKED_DIALOG_ANCESTORS) || hasOpenPlayerBlockingDialog()) return;
      const lower = e.key.toLowerCase();
      if (!e.shiftKey && lower === "b") {
        if (actionFor(e, "player")) return;
        e.preventDefault();
        e.stopPropagation();
        abLoopRef.current.cycle();
        return;
      }
      if (e.shiftKey && lower === "b") {
        e.preventDefault();
        e.stopPropagation();
        dropInstantBookmark();
        return;
      }
      if (e.shiftKey && lower === "i") {
        e.preventDefault();
        e.stopPropagation();
        toggleStats();
      }
    };
    window.addEventListener("keydown", onCaptureKeyDown, true);
    return () => window.removeEventListener("keydown", onCaptureKeyDown, true);
  }, [powerKeysActive, dropInstantBookmark, toggleStats]);

  const onSeekPercent = useCallback((seconds: number) => seekTo(seconds, "percentage jump"), [seekTo]);
  const quickKeys = useSubtitleSyncKeys({
    enabled: powerKeysActive,
    speed: rate,
    onSpeedChange: !inParty ? setRate : undefined,
    subDelay,
    onSubDelayChange: changeSubDelay,
    duration: durationS,
    onSeek: onSeekPercent,
    onToggleShortcuts: toggleShortcuts,
    onNextEpisode: queuedNext || next ? onPlayNext : undefined,
    onPrevEpisode: previous ? onPlayPrevious : undefined,
    onNextChapter: navigableChapters.length > 0 ? onNextChapter : undefined,
    onPrevChapter: navigableChapters.length > 0 ? onPrevChapter : undefined,
    tvMode: tv,
  });
  showOsdRef.current = quickKeys.showOsd;

  usePlayerKeyboard(
    !leaving && !torrentNotice && !shortcutsOpen,
    (action) => {
      switch (action) {
        case "playPause":
          togglePlay();
          return true;
        case "seekBack":
          seekBy(-seekStep);
          kick("back");
          return true;
        case "seekForward":
          seekBy(seekStep);
          kick("forward");
          return true;
        case "frameBack":
        case "frameForward":
          if (!isDesktop || !started || ytId) return false;
          stepper.step(action === "frameBack" ? -1 : 1);
          return true;
        case "volumeUp":
          // Where the system sets the volume, its keys are the system's.
          if (systemSound) return false;
          volumeStore.step(0.1, true);
          return true;
        case "volumeDown":
          if (systemSound) return false;
          volumeStore.step(-0.1, false);
          return true;
        case "mute":
          if (systemSound) return false;
          volumeStore.toggleMute();
          return true;
        case "fullscreen":
          void toggleFullscreen();
          return true;
        case "pinWindow":
          if (lastKeyShiftRef.current || !canPin || mini) return false;
          togglePin();
          return true;
        case "miniPlayer":
          if (lastKeyShiftRef.current || !canMini) return false;
          toggleMini();
          return true;
        case "fill":
          if (ytFramed) return false;
          cycleCrop();
          return true;
        case "skip":
          skip.skipActive();
          return true;
        case "nextEpisode":
          if (lastKeyShiftRef.current) return false;
          if (queuedNext || next) onPlayNext();
          return true;
        case "sources":
          if (link || local) return false;
          toggleOptions(action);
          return true;
        case "tracks":
        case "speed":
          // YouTube's player has them in its own controls, and nothing may open over it (#384). A remote
          // can't reach those: TV mode has its own menus, beside the player (#434).
          if (ytFramed && !tv) {
            flashNotice(action === "tracks" ? YT_CAPTIONS : YT_SPEED, 4000);
            return true;
          }
          toggleOptions(action);
          return true;
        case "episodes":
          if (type !== "series") return false;
          toggleOptions(action);
          return true;
        case "screenshot":
          if (!canShoot) return false;
          takeScreenshot();
          return true;
        case "escape":
          if (tv) {
            void exit();
            return true;
          }
          // Picture in Picture goes back to the full window first.
          if (miniPlayer.mini) {
            void miniPlayer.leave();
            return true;
          }
          // Ignore rapid repeat Esc while the window is still animating out of fullscreen.
          if (Date.now() < fsExitingUntilRef.current || escapePendingRef.current) {
            return true;
          }
          // Leave fullscreen first; a deliberate Esc after leaving fullscreen backs out of the player.
          escapePendingRef.current = true;
          void win
            .isFullscreen()
            .then((fs) => {
              if (fs) {
                fsExitingUntilRef.current = Date.now() + FS_EXIT_GUARD_MS;
                void win.setFullscreen(false);
                setFullscreen(false);
              } else {
                void exit();
              }
            })
            .finally(() => {
              escapePendingRef.current = false;
            });
          return true;
      }
      return false;
    },
    // TV: volume keys show only the volume HUD, not the whole player.
    (action) => {
      // YouTube's bar comes back for any of them (#384): there's no HUD or skip button over its player.
      if (tv && !ytFramed && (action === "volumeUp" || action === "volumeDown" || action === "mute")) return;
      // A seek with the controls hidden shows just its skip button and the "+10" (SkipTransport), not the controls.
      if (!chromeVisible && !ytFramed && (action === "seekBack" || action === "seekForward")) return;
      poke(true, `key (${action})`);
    },
    // Any other key brings the controls back too, with the focus ring where the keyboard left it (#329).
    () => poke(true, "key"),
  );

  // Media keys, headset buttons and the system's now-playing controls (Windows' media overlay, macOS's
  // Now Playing, the iPhone's Lock Screen). Previous goes back to the start, or within its first seconds
  // to the episode before, as music players do. Not for YouTube's player, which has its own.
  const mediaSessionMeta = useMemo(
    () =>
      meta || title
        ? {
            title: heading || title,
            subtitle: current ? title : undefined,
            artwork: meta?.poster ?? meta?.background,
            canNext: !!(queuedNext || next),
            canPrevious: true,
          }
        : null,
    [meta, title, heading, current, queuedNext, next],
  );
  useMediaSession(
    started && !ytId && !castingAway ? media : null,
    mediaSessionMeta,
    (key, position) => {
      const v = videoRef.current;
      if (!v) return;
      if (key === "play") {
        if (sleepStateRef.current.asleep) sleepStateRef.current.wake();
        void v.play().catch(() => {});
      } else if (key === "pause") v.pause();
      else if (key === "toggle") togglePlay();
      else if (key === "next" && (queuedNext || next)) onPlayNext();
      else if (key === "seek" && position != null) seekTo(position, "the system's controls");
      else if (key === "previous") {
        if (v.currentTime < PREVIOUS_RESTARTS_S && previous) playVideo(previous.id);
        else seekTo(0, "the system's controls");
      }
    },
  );

  // Warm the next episode's sources within the final 8 minutes (or past 75% for short episodes) so they stay fresh at EOF.
  const prefetchedNext = useRef<string | null>(null);
  const [nextPrefetchTick, setNextPrefetchTick] = useState(0);
  const readyToPrefetchNext = useMediaTime(media, (t) => t.duration > 0 && t.current / t.duration > 0.75 && t.duration - t.current <= 8 * 60);
  useEffect(() => {
    if (!next || !readyToPrefetchNext || prefetchedNext.current === next.id) return;
    const id = next.id;
    prefetchedNext.current = id;
    let alive = true;
    void prefetchStreams(type, id)
      .then(() => { if (alive) setNextPrefetchTick((n) => n + 1); })
      .catch(() => { if (prefetchedNext.current === id) prefetchedNext.current = null; });
    return () => { alive = false; };
  }, [next, readyToPrefetchNext, type]);

  // With IntroDB / chapter credit timings, "Up next" arrives as soon as credits
  // roll (Netflix-style) and counts down immediately unless there's a post-credits
  // scene or the user prefers waiting until the very end.
  const rawCreditsStart = skip.segments?.outro?.start;
  const postCredits = !!skip.segments?.postCredits;
  const atEnd = settings?.nextUpTiming === "end";
  const nearEnd = useMediaTime(media, (t) => {
    if (!(Number.isFinite(t.duration) && t.duration >= 60)) return "unknown";
    const remaining = t.duration - t.current;
    const validCredits = rawCreditsStart != null && rawCreditsStart >= t.duration * 0.7 && rawCreditsStart < t.duration;
    const inCredits = validCredits && t.current >= rawCreditsStart && !postCredits;
    return (atEnd ? remaining <= NEXT_UP_AT_END : inCredits || (!validCredits && remaining <= Math.max(40, t.duration * 0.04))) ? "yes" : "no";
  });
  const creditsStart = useMediaTime(media, (t) =>
    rawCreditsStart != null && Number.isFinite(t.duration) && t.duration >= 60 && rawCreditsStart >= t.duration * 0.7 && rawCreditsStart < t.duration
      ? rawCreditsStart
      : undefined,
  );
  const hasUpNext = !!(queuedNext || next);
  const showNextUp = hasUpNext && !nextDismissed && ((ended && durationS > 0) || nearEnd === "yes");
  const creditsRoll = creditsStart != null && !postCredits && !atEnd && nearEnd === "yes";

  // Autoplay countdown once credits start (when known) or once the episode ends,
  // unless it's time to ask whether anyone's still watching (Settings → Playback).
  // Pauses while playback is paused/buffering before EOF or while a picker/menu is open.
  const askAfter = settings?.stillWatchingAfter ?? 0;
  const stillWatching = askAfter > 0 && autoplayStreak() >= askAfter;
  // A sleep timer set to the end of this episode (or run out) stops here: no next one (#270).
  // In a Watch Party, the room coordinates transitions rather than solo autoplay advancing mid-watch.
  const willAutoplay = !!settings?.autoplayNext && !inParty && !stillWatching && sleep.choice !== "episode" && !sleep.asleep;
  const autoAdvancing = showNextUp && willAutoplay && (ended || creditsRoll);
  const countdownPaused = (paused && !ended) || buffering || reconnecting || !!options || moreOpen || !!sourceMenu || shortcutsOpen;
  const autoplayLeft = useRef(countdown * 1000);
  useEffect(() => {
    autoplayLeft.current = countdown * 1000;
  }, [autoAdvancing, videoId, countdown]);
  useEffect(() => {
    if (!autoAdvancing || !hasUpNext || countdownPaused) return;
    const startedAt = performance.now();
    const wait = autoplayLeft.current;
    const t = window.setTimeout(() => {
      autoplayLeft.current = 0;
      countAutoplay();
      if (queuedNext) {
        if (!playQueuedNext() && next) playVideo(next.id);
      } else if (next) {
        playVideo(next.id);
      }
    }, wait);
    return () => {
      window.clearTimeout(t);
      autoplayLeft.current = Math.max(0, wait - (performance.now() - startedAt));
    };
  }, [autoAdvancing, hasUpNext, queuedNext, next, countdownPaused, playQueuedNext, playVideo]);

  // Hold the screen awake across active playback, buffering, initial load/failover, reconnect, and Up Next autoplay countdown;
  // release immediately on user pause, sleep timer expiry, error, ended without autoplay, casting away, or exit.
  const keepAwake =
    !leaving &&
    !error &&
    !sleep.asleep &&
    !castingAway &&
    ((started && !paused && !ended) ||
      reconnecting ||
      (!started && source.state.status !== "notice" && source.state.status !== "failed") ||
      (autoAdvancing && !countdownPaused));
  useEffect(() => {
    if (!keepAwake) return;
    keepScreenOn(true);
    return () => keepScreenOn(false);
  }, [keepAwake]);

  const sleepEndedRef = useRef<HTMLDivElement>(null);
  useDismiss(showNextUp && hasUpNext && !options, () => setNextDismissed(true));
  useDismiss(sleep.warning && !sleep.asleep && !options, () => sleep.cancel());
  useLayer(sleepEndedRef, sleep.asleep && !options, () => sleep.wake());
  // As Up Next comes: the next episode's first two picks get the request pressing Play makes, so their
  // servers have the file open by the time it starts (its sources were fetched at three quarters).
  const nextId = next?.id;
  useEffect(() => {
    if (!nextId || local || link || nearEnd !== "yes" || buffering) return;
    const raw = cachedStreams(type, nextId);
    if (!raw?.length) return;
    const transformed = applyAnimeStreamsTransform({ streams: raw, failed: [] }, anime, getPrefs().animeNo4k).streams;
    const nextCtx = {
      ...source.match.current,
      aired: airedAt(meta, nextId),
      wantedTitle: wantedTitleOf(meta, nextId),
    };
    return warmLinks(autoPickOrder(transformed, settings, metaId, nextCtx).slice(0, 2));
    // The settings at that moment: a change later doesn't need another look.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nextId, nearEnd, local, link, type, metaId, meta, anime, buffering, nextPrefetchTick]);
  // What Best Match learns from this try (#230): how long it took to start, whether it played through, and
  // what the connection carried (links only: not a file here or the torrent engine's own link on this machine).
  useSourceRecord(source.kind, source.state.status === "resolving", started, ended || nearEnd === "yes", source.attempt);
  const remoteLink = !!playingUrl && /^https?:\/\//i.test(playingUrl.url) && !/^https?:\/\/(127\.|localhost[:/]|\[::1\])/i.test(playingUrl.url);
  useThroughput(media, started && !paused, remoteLink);

  const cycleClock = useCallback(
    () => updateSettingsMutate({ timeDisplay: TIME_DISPLAYS[(TIME_DISPLAYS.indexOf(timeDisplay) + 1) % TIME_DISPLAYS.length] }),
    [timeDisplay, updateSettingsMutate],
  );

  // Screenshots (desktop, mpv): the picture as it is, subtitles included, to Pictures/Polarity.
  const canShoot = isDesktop && engine === "mpv" && started && !castingAway;
  const [shotSaved, setShotSaved] = useState(false);
  const takeScreenshot = useCallback(
    () =>
      void api.screenshot(heading || title, videoRef.current?.currentTime ?? 0).then(
        (name) => {
          setShotSaved(true);
          flashNotice(`Screenshot saved to Pictures › Polarity › ${name}`, 3500);
        },
        (e) => flashNotice(`Couldn't save the screenshot: ${errorMessage(e)}`, 4000),
      ),
    [heading, title, flashNotice],
  );
  const onRevealScreenshot = useCallback(() => void api.revealScreenshot().catch(warnFailed("reveal screenshot")), []);

  // "4K · Dolby Vision · Dolby Atmos · English 5.1" under the title, once it plays (Settings → Playback).
  const playingFormat = usePlayingFormat(started && !castingAway ? media : null, showPlayingFormat && !ytFramed);

  // Play in another player installed here (desktop): deferred until the More menu is opened so OS scanning never stalls mount.
  const externalPlayersQuery = useQuery({
    queryKey: keys.externalPlayers,
    queryFn: async () => (await api.externalPlayers()) ?? [],
    enabled: isDesktop && !tv && moreEverOpened,
    staleTime: Infinity,
  });
  const otherPlayers = externalPlayersQuery.data ?? EMPTY_PLAYERS;
  const canHandOff =
    isDesktop && !tv && !ytId && source.state.status === "ready" && (!externalPlayersQuery.isFetched || otherPlayers.length > 0);
  const handOff = useCallback(
    (player: { id: string; name: string }) => {
      const st = sourceStateRef.current;
      if (st.status !== "ready") return;
      const v = videoRef.current;
      v?.pause();
      void api
        .externalPlay(player.id, st.url, heading || title, v?.currentTime ?? 0, requestHeaders(st.stream))
        .then(
          () => flashNotice(`Playing in ${player.name}. Your place here is kept.`, 4000),
          (e) => flashNotice(errorMessage(e), 4000),
        );
    },
    [heading, title, flashNotice],
  );
  const onCopyWatchLog = useCallback(
    () =>
      void watchLogText(engine ?? "not chosen yet")
        .then((text) => navigator.clipboard.writeText(text))
        .then(
          () => flashNotice("Watch log copied", 2000),
          () => flashNotice("Couldn't copy the watch log", 2500),
        ),
    [engine, flashNotice],
  );
  const onMoreOpenChange = useCallback((open: boolean) => {
    setMoreOpen(open);
    if (open) {
      setMoreEverOpened(true);
      setOptions(null);
    }
  }, []);

  /** On a phone, secondary actions (Sleep Timer, Watch Party) live in the top-right "…" menu so the bottom bar never clips. */
  const phoneMore = !tv && form === "phone";

  const showPin = canPin && !fullscreen && !mini;
  const showFill = !tv && isDesktop;
  // A desktop window (not a phone, a compact window, TV or Picture in Picture): one row of controls under the
  // timeline, and each panel a small menu above its button instead of a layer over the whole picture.
  // The desk layout (src/desk) plays with its own 1:1 Netflix player chrome and edge sheets; so does TV mode, at
  // TV's size, every control reachable with the remote (tv.css, DeskPlayerSheets' TV navigation).
  const desk = useDeskUi();
  const deskPlayer = (desk || tv) && !mini;
  const dock = !tv && form === "desktop" && !mini && !desk;
  // In the desk player, keep mpv subtitles lifted clear of the bottom scrubber/actions bar or Speed sheet while
  // visible — including while tuning subtitle style/lift, so the live subtitle never collides with the timeline.
  const deskSubLift = deskPlayer
    ? options === "speed"
      ? 16
      : chromeVisible && (!options || options === "tracks" || options === "episodes")
        ? 13
        : 0
    : 0;
  const dockZoom = useDockZoom(dock);
  // Zoomed only past 1× (player.css data-zoomed): at 1× nothing carries a zoom, which WebKit doesn't treat as a no-op.
  const zoomed = dock && dockZoom > 1;

  // Stable callbacks for DeskPlayerChrome, DeskPlayerSheets, and classic overlays so React.memo hits.
  const onExit = useCallback(() => void exit(), [exit]);
  const onSeekBack = useCallback(() => {
    seekBy(-seekStep);
    kick("back");
  }, [seekBy, seekStep, kick]);
  const onSeekForward = useCallback(() => {
    seekBy(seekStep);
    kick("forward");
  }, [seekBy, seekStep, kick]);
  const onToggleFullscreen = useCallback(() => void toggleFullscreen(), [toggleFullscreen]);
  const onOpenSheet = useCallback((s: OptionsKind) => setOptions((curr) => (curr === s ? null : s)), []);
  const openPartySheet = useCallback(() => setOptions("party"), []);
  const openSourcesSheet = useCallback(() => setOptions("sources"), []);
  const closeOptions = useCallback(() => {
    setOptions(null);
    setSubSettingsOpen(false);
    setAudioSettingsOpen(false);
  }, []);
  const onToggleAudioSettings = useCallback(() => setAudioSettingsOpen((v) => !v), []);
  const onToggleSubSettings = useCallback(() => setSubSettingsOpen((v) => !v), []);
  const subStyleRef = useRef(subStyle);
  subStyleRef.current = subStyle;
  const onSubStyleChange = useCallback(
    (patch: Partial<SubtitleStyle>) => updateSettingsMutate({ subtitleStyle: { ...subStyleRef.current, ...patch } }),
    [updateSettingsMutate],
  );
  const onSelectPerson = useCallback(
    (person: { tmdbId?: number | null; name: string }) => {
      if (person.tmdbId == null) return;
      void exit().then(() => navigate({ name: "person", id: person.tmdbId!, title: person.name }));
    },
    [exit, navigate],
  );
  const partyBadge = useMemo(() => (inParty ? <PlayerPartyBadge onOpen={openPartySheet} /> : undefined), [inParty, openPartySheet]);

  const currentUnwatched = useMemo(
    () => !!current && !local && !episodeState(current, progressById.get(current.id), watchedFraction()).watched,
    [current, local, progressById],
  );
  const nextUnwatched = useMemo(
    () => !!next && !local && !episodeState(next, progressById.get(next.id), watchedFraction()).watched,
    [next, local, progressById],
  );

  // Presence gates: keep overlays/sheets unmounted when closed so they allocate zero JSX, arrays, or hooks,
  // while staying mounted long enough for their CSS exit transitions (160ms OptionsOverlay, 180ms DeskSheet).
  const ytMenu = ytFramed && tv && (options === "tracks" || options === "speed") ? options : null;
  const deskSheetsMounted = useKeepMounted(deskPlayer && !ytFramed && options !== null, 200);
  const speedMounted = useKeepMounted(!deskPlayer && !ytFramed && options === "speed", 180);
  const sleepMounted = useKeepMounted(!deskPlayer && !ytFramed && options === "sleep", 180);
  const tracksMounted = useKeepMounted(!deskPlayer && !ytFramed && options === "tracks", 180);
  const partyMounted = useKeepMounted((ytFramed || !deskPlayer) && canParty && options === "party", 180);
  const episodesMounted = useKeepMounted(!deskPlayer && !ytFramed && options === "episodes", 180);
  const sourcesMounted = useKeepMounted(!deskPlayer && !ytFramed && options === "sources", 180);
  const classicToolMounted = useKeepMounted(
    !deskPlayer && !ytFramed && (options === "bookmarks" || options === "chapters" || options === "picture"),
    180,
  );
  const ytMenuMounted = useKeepMounted(ytFramed && tv && !!ytMenu, 180);
  const statsSourceInfo = useMemo<StatsSourceInfo>(
    () => ({
      kind: local ? "local" : playingStream?.infoHash ? "torrent" : playingUrl ? "http" : undefined,
      audioDelay,
      subDelay,
      cropMode: cropModeLabel(crop),
    }),
    [local, playingStream?.infoHash, playingUrl, audioDelay, subDelay, crop],
  );

  // A YouTube video in the app (#384): YouTube's player with its own controls, a bar above it and the party panel
  // beside it. Nothing of ours is drawn over the frame; the loading screen only until YouTube's player is up.
  if (ytFramed) {
    return (
      <>
        <PartySummaryBridge onChange={onPartySummary} />
        <PartySyncHost media={media} current={partyMedia} started={started} buffering={buffering} hint={hint} leaving={leaving} asleep={sleep.asleep} />
        <YouTubeFramedView
          ytId={ytId}
          yt={yt}
          ytBridge={ytBridge}
          ytEmbed={ytEmbed}
          setYtEmbed={setYtEmbed}
          ytSpeed={ytSpeed}
          setYtFrame={setYtFrame}
          ytPlayed={ytPlayed}
          ytShown={ytShown}
          ytMenu={ytMenu}
          ytMenuMounted={ytMenuMounted}
          partyMounted={partyMounted}
          options={options}
          setOptions={setOptions}
          toggleOptions={toggleOptions}
          closeOptions={closeOptions}
          setRate={setRate}
          subtitleLanguage={settings?.subtitleLanguage}
          notice={notice}
          ready={ready}
          started={started}
          error={error}
          sourceState={source.state}
          sourceRetry={retryPlayback}
          startLog={startLog}
          title={title}
          videoId={videoId}
          media={media}
          chromeVisible={chrome.visible}
          keyFocus={keyFocus}
          spinner={frameSteps.spinner}
          pinned={pinned}
          fullscreen={fullscreen}
          tv={tv}
          profile={profile}
          local={local}
          startHere={startHere}
          onPoke={onPoke}
          onExit={onExit}
          openSettingsPage={openSettingsPage}
          controlHover={controlHover}
        />
      </>
    );
  }

  const statusEpisode = current && !local ? `${episodeCode(current.season, current.episode)}${current.title ? ` · ${current.title}` : ""}` : undefined;

  return (
    <div
      className="player"
      data-nav-scope=""
      data-engine={engine ?? undefined}
      data-fill={fill || undefined}
      data-fullscreen={fullscreen || tv || undefined}
      data-mini={mini || undefined}
      data-buffering={(frameSteps.spinner || reconnecting) && ready}
      data-chrome={chromeVisible}
      data-instant={chrome.instant}
      data-key-focus={keyFocus || undefined}
      data-options={!!options}
      data-options-instant={optionsByKey}
      data-dock={dock || undefined}
      data-desk-player={deskPlayer || undefined}
      data-tv-player={(deskPlayer && tv) || undefined}
      data-desk-sheet={deskPlayer && options ? options : undefined}
      data-zoomed={zoomed || undefined}
      style={zoomed ? ({ "--pz": dockZoom } as React.CSSProperties) : undefined}
      data-started={started}
      onPointerMove={onPoke}
      onPointerDown={onPoke}
    >
      {/* Headless bridges isolate high-frequency / broad subscriptions (party, mpv tune, tracks) from root Player renders. */}
      <PartySummaryBridge onChange={onPartySummary} />
      <PartySyncHost media={media} current={partyMedia} started={started} buffering={buffering} hint={hint} leaving={leaving} asleep={sleep.asleep} />
      <MpvTuneHost mpv={engine === "mpv" ? mpv : null} fullscreen={fullscreen || tv} />
      <TracksBridge
        store={tracksStore}
        media={media}
        engine={engine}
        mpv={mpv}
        type={type}
        videoId={videoId}
        prefs={tracksPrefs}
        onPrefChange={onTrackPrefChange}
        file={playingFile}
        online={!local}
        memoryKey={memoryKey}
        subStyle={subStyle}
        subDelay={subDelay}
        subLift={deskSubLift}
      />

      {engine === "html" && (
        <video ref={setVideoEl} className="player-video" playsInline style={htmlVideoStyle} />
      )}
      {/* Click target over either engine: tap to play/pause, double-click for
          fullscreen (on touch, a side's double-tap seeks), wheel for volume. */}
      <div
        className="player-surface"
        // Respond immediately; double-click adds fullscreen on top. Settings
        // can make a click only show/hide the controls instead; a tap always
        // does, as on every phone player (Play/Pause is in the controls).
        // A pinch out fills the screen and a pinch in fits the picture, as phone players do (#176).
        // Held down, it plays faster until let go (useHoldSpeed). A finger up or down sets volume or brightness (useSwipeLevels).
        onPointerDown={(e) => {
          chromeAtPress.current = chrome.visible;
          pinch.onPointerDown(e);
          hold.handlers.onPointerDown(e);
          swipe.handlers.onPointerDown(e);
        }}
        onPointerMove={(e) => {
          pinch.onPointerMove(e);
          hold.handlers.onPointerMove(e);
          swipe.handlers.onPointerMove(e);
        }}
        onPointerUp={(e) => {
          pinch.onPointerUp(e);
          hold.handlers.onPointerUp();
          swipe.handlers.onPointerUp(e);
        }}
        onPointerCancel={(e) => {
          pinch.onPointerCancel(e);
          hold.handlers.onPointerCancel();
          swipe.handlers.onPointerCancel(e);
        }}
        onPointerLeave={hold.handlers.onPointerLeave}
        onClick={(e) => {
          // The release of a hold that sped up, or of a swipe: play/pause and the controls stay as they were.
          const held = hold.swallowClick();
          if (swipe.swallowClick() || held) return;
          if (touch) {
            const third = e.currentTarget.clientWidth / 3;
            const x = e.nativeEvent.offsetX;
            const side: "back" | "forward" | null = x < third ? "back" : x > third * 2 ? "forward" : null;
            const now = performance.now();
            const activeChain = touchChain.current && now < touchChain.current.until ? touchChain.current : null;
            if (side && activeChain?.side === side) {
              seekBy((side === "back" ? -1 : 1) * seekStep);
              kick(side);
              touchChain.current = { side, until: now + 900 };
              return;
            }
            if (side && e.detail >= 2) {
              seekBy((side === "back" ? -1 : 1) * seekStep);
              kick(side);
              touchChain.current = { side, until: now + 900 };
              if (chromeBeforeTap.current) poke(true, "double tap");
              else hideChrome("double tap");
              return;
            }
            touchChain.current = null;
            if (e.detail <= 1) chromeBeforeTap.current = chromeAtPress.current;
          }
          if (!touch && settings?.clickAction !== "controls") {
            window.clearTimeout(clickTimer.current);
            clickTimer.current = window.setTimeout(() => {
              clickTimer.current = undefined;
              togglePlay();
            }, CLICK_PAUSE_DELAY_MS);
            return;
          }
          if (chromeAtPress.current) hideChrome("tap");
          else poke(false, "tap");
        }}
        // A finger double-taps the left or right third to skip back or ahead, as phone players do;
        // the middle (and a mouse anywhere) toggles fullscreen without first pausing on click 1.
        onDoubleClick={(e) => {
          window.clearTimeout(clickTimer.current);
          clickTimer.current = undefined;
          const third = e.currentTarget.clientWidth / 3;
          const x = e.nativeEvent.offsetX;
          if (touch && (x < third || x > third * 2)) {
            const side = x < third ? "back" : "forward";
            const now = performance.now();
            if (touchChain.current && now < touchChain.current.until && touchChain.current.side === side) return;
            seekBy((side === "back" ? -1 : 1) * seekStep);
            kick(side);
            touchChain.current = { side, until: now + 900 };
            return;
          }
          if (!isDesktop) return cycleCrop();
          // Pinned, the window stays as it is (#266).
          if (pinner.pinned) return;
          // Picture in Picture: back to the full window, as the mini players of phones and browsers do.
          if (miniPlayer.mini) return void miniPlayer.leave();
          void toggleFullscreen();
        }}
        onWheel={(e) => {
          const wheel = settings?.wheelAction ?? "volume";
          if (wheel === "none" || (wheel === "volume" && systemSound)) return;
          if (wheel === "seek") seekBy(-Math.sign(e.deltaY) * seekStep);
          else volumeStore.step(-Math.sign(e.deltaY) * 0.05, true);
          poke(true, "wheel");
        }}
      />

      {/* Status: finding / loading / failed */}
      {/* Fades off the first frame instead of cutting to it. */}
      <AnimatePresence>
        {!(ready && started) && (
          <PlayerStatusHost
            key="status"
            store={startLog}
            state={source.state}
            error={ytOutside ? "On Android, YouTube videos play in YouTube." : error}
            rawError={error}
            logo={art.logo}
            logos={art.logos}
            artPending={art.pending}
            name={link ? title : meta?.name}
            episode={statusEpisode}
            background={art.background}
            engine={engine}
            forceHtml={forceHtml}
            hasNextSource={!link && !local}
            allowFix={!ytOutside}
            appliedFixes={appliedFixes}
            onApplyFix={runPlaybackFix}
            backend={engine === "html" ? "built-in" : engine === "youtube" ? "YouTube's embedded player" : (engine ?? "not chosen yet")}
            onSources={link || local ? undefined : openSourcesSheet}
            onSettings={openSettingsPage}
            onRetry={ytOutside ? undefined : retryPlayback}
            onYouTube={ytOutside ? () => void api.openExternal(youtubeUrl(ytOutside)) : undefined}
          />
        )}
      </AnimatePresence>

      {torrentNotice && !leaving && (
        <Suspense fallback={null}>
          <TorrentNotice
            onPlay={() => source.answerNotice(true)}
            onCancel={() => {
              source.answerNotice(false);
              void exit();
            }}
            onSettings={
              tv
                ? undefined
                : () => {
                    source.answerNotice(false);
                    openSettingsPage("sources");
                  }
            }
          />
        </Suspense>
      )}

      {airplay.casting && (
        <CastingPanel
          art={meta?.background}
          icon={<Tv size={40} />}
          title="Playing on AirPlay"
          hint="To watch here again, choose this computer in the AirPlay list."
          action={
            <Button variant="glass" onClick={stableAirplayPick}>
              AirPlay
            </Button>
          }
        />
      )}
      {chromecast.casting && (
        <CastingPanel
          art={meta?.background}
          icon={<Cast size={40} />}
          title={`Playing on ${chromecast.casting.name}`}
          hint="The controls here play, pause and skip on the TV."
          action={
            <Button variant="glass" onClick={stableCastStop}>
              Stop Casting
            </Button>
          }
        />
      )}
      <div className="player-top-stack">
        {hold.held && (
          <div className="player-hold-speed t-callout tabular" role="status">
            <HoldChevrons /> {holdSpeed}x
          </div>
        )}
        {inParty && ready && started && <PlayerPartyHold videoId={videoId} />}
        {notice && <div className="player-notice t-callout">{notice}</div>}
      </div>
      {stallPrompt && !notice && (
        <div className="stall-prompt" role="status">
          <Spinner className="stall-prompt-spinner" size={16} />
          <span className="stall-prompt-text">Stream is buffering</span>
          <span className="stall-prompt-actions">
            <button type="button" className="stall-prompt-btn" data-primary onClick={switchStalledSource}>
              Try Next Source
            </button>
            <button type="button" className="stall-prompt-btn" onClick={openSourcesSheet}>
              Sources
            </button>
            <button
              type="button"
              className="stall-prompt-dismiss"
              aria-label="Dismiss"
              onClick={() => {
                setStallDismissed(true);
                setStallPrompt(false);
              }}
            >
              <Close size={14} />
            </button>
          </span>
        </div>
      )}
      {inParty && <PlayerPartyNotes />}

      {deskPlayer ? (
        <DeskPlayerChromeHost
          sleepStore={sleep.store}
          volumeStore={volumeStore}
          type={type}
          metaId={metaId}
          title={title}
          current={current}
          local={local}
          link={link}
          ytId={ytId}
          tv={tv}
          pad={pad}
          skipActive={!!skip.active}
          pinned={pinned}
          fullscreen={fullscreen || tv}
          isDesktop={isDesktop && !tv}
          ready={ready}
          started={started}
          paused={paused}
          spinner={frameSteps.spinner || reconnecting}
          chromeVisible={chromeVisible}
          options={options}
          onExit={onExit}
          onTogglePlay={togglePlay}
          seekStep={seekStep}
          kicks={kicks}
          onSeekBack={onSeekBack}
          onSeekForward={onSeekForward}
          media={media}
          seekTrack={seekTrack}
          livePreview={livePreview}
          segments={skip.segments}
          abLoop={abLoop.loop}
          onClearAbLoop={abLoop.clear}
          bookmarks={bookmarks}
          chaptersCount={navigableChapters.length}
          pictureModified={pictureModified}
          statsOpen={statsOpen}
          onToggleStats={toggleStats}
          onOpenShortcuts={toggleShortcuts}
          queuedNextTitle={queuedNext?.name}
          onSeekTo={seekTo}
          onScrubChange={onScrubChange}
          timeDisplay={timeDisplay}
          playRate={playRate}
          onCycleClock={cycleClock}
          steppingFps={frameSteps.stepping ? (fps ?? DEFAULT_FPS) : null}
          systemVolume={systemSound}
          volumeTop={volumeTop}
          brightnessAvailable={brightness.available}
          brightnessLevel={brightness.level}
          onBrightness={onBrightness}
          airplay={stableAirplay}
          chromecast={stableChromecast}
          canMini={canMini}
          mini={mini}
          onToggleMini={toggleMini}
          canPin={canPin}
          onTogglePin={togglePin}
          showFill={showFill}
          crop={crop}
          onCycleCrop={cycleCrop}
          touchLockAvailable={touchLock.available}
          onTouchLock={onTouchLock}
          onToggleFullscreen={onToggleFullscreen}
          canShoot={canShoot}
          shotSaved={shotSaved}
          onScreenshot={takeScreenshot}
          onRevealScreenshot={onRevealScreenshot}
          canHandOff={canHandOff}
          otherPlayers={otherPlayers}
          onHandOff={handOff}
          watchLog={!!watchLog}
          onCopyWatchLog={onCopyWatchLog}
          onMoreOpenChange={onMoreOpenChange}
          rate={rate}
          inParty={inParty}
          canParty={canParty}
          castingAway={castingAway}
          partyMembers={partyMembers}
          partyBadge={partyBadge}
          next={next}
          onPlayNext={onPlayNext}
          onOpenSheet={onOpenSheet}
          controlHover={controlHover}
        />
      ) : (
        <ClassicPlayerChrome
          sleepStore={sleep.store}
          volumeStore={volumeStore}
          type={type}
          title={title}
          heading={heading}
          current={current}
          playingFormat={playingFormat}
          local={local}
          link={link}
          ytId={ytId}
          tv={tv}
          pad={pad}
          touch={touch}
          form={form}
          compact={compact}
          dock={dock}
          zoomed={zoomed}
          dockZoom={dockZoom}
          skipActive={!!skip.active}
          pinned={pinned}
          fullscreen={fullscreen}
          showPin={showPin}
          showFill={showFill}
          crop={crop}
          nextCrop={nextCrop}
          fill={fill}
          ready={ready}
          started={started}
          paused={paused}
          spinner={frameSteps.spinner || reconnecting}
          stepping={frameSteps.stepping}
          fps={fps ?? DEFAULT_FPS}
          chromeVisible={chromeVisible}
          options={options}
          phoneMore={phoneMore}
          onMoreOpenChange={onMoreOpenChange}
          onExit={onExit}
          onTogglePlay={togglePlay}
          seekStep={seekStep}
          kicks={kicks}
          onSeekBack={onSeekBack}
          onSeekForward={onSeekForward}
          media={media}
          seekTrack={seekTrack}
          livePreview={livePreview}
          segments={skip.segments}
          abLoop={abLoop.loop}
          onClearAbLoop={abLoop.clear}
          bookmarks={bookmarks}
          chaptersCount={navigableChapters.length}
          pictureModified={pictureModified}
          statsOpen={statsOpen}
          onToggleStats={toggleStats}
          onOpenShortcuts={toggleShortcuts}
          queuedNextTitle={queuedNext?.name}
          onSeekTo={seekTo}
          onScrubChange={onScrubChange}
          timeDisplay={timeDisplay}
          playRate={playRate}
          rate={rate}
          onCycleClock={cycleClock}
          systemSound={systemSound}
          volumeTop={volumeTop}
          airplay={stableAirplay}
          chromecast={stableChromecast}
          canMini={canMini}
          mini={mini}
          onToggleMini={toggleMini}
          onTogglePin={togglePin}
          onCycleCrop={cycleCrop}
          touchLockAvailable={touchLock.available}
          onTouchLock={onTouchLock}
          onToggleFullscreen={onToggleFullscreen}
          canShoot={canShoot}
          shotSaved={shotSaved}
          onScreenshot={takeScreenshot}
          onRevealScreenshot={onRevealScreenshot}
          canHandOff={canHandOff}
          otherPlayers={otherPlayers}
          onHandOff={handOff}
          onCopyWatchLog={onCopyWatchLog}
          inParty={inParty}
          canParty={canParty}
          castingAway={castingAway}
          partyMembers={partyMembers}
          partyBadge={partyBadge}
          next={next}
          onPlayNext={onPlayNext}
          setOptions={setOptions}
          openOptions={openOptions}
          controlHover={controlHover}
        />
      )}

      {/* Paused on a stepped frame: once the controls hide, its number stays where the clock was (#346). */}
      {deskPlayer && frameSteps.stepping && <FrameLabel media={media} fps={fps ?? DEFAULT_FPS} />}

      {/* The sleep timer's last minute: more time, or no timer (#270). */}
      {sleep.warning && !sleep.asleep && (
        <SleepWarningPrompt store={sleep.store} onExtend={sleep.extend} onCancel={sleep.cancel} />
      )}
      {sleep.asleep && (
        <div ref={sleepEndedRef} className="sleep-ended" role="dialog" aria-modal="true" aria-label="Sleep timer ended" tabIndex={-1} data-layer="">
          <Moon size={32} />
          <p className="sleep-ended-title">Sleep timer ended</p>
          <Button
            variant="primary"
            autoFocus
            onClick={() => {
              sleep.wake();
              void videoRef.current?.play();
            }}
          >
            <Play size={17} fill="currentColor" /> Resume
          </Button>
        </div>
      )}

      {deskSheetsMounted && (
        <DeskPlayerSheetsHost
          media={media}
          options={options}
          instant={optionsByKey}
          onClose={closeOptions}
          rate={rate}
          onRate={setRate}
          type={type}
          metaId={metaId}
          videoId={videoId}
          meta={meta}
          settings={settings}
          order={order}
          current={current}
          progressById={progressById}
          pickSeason={pickSeason}
          onSeason={setPickSeason}
          sleepChoice={sleep.choice}
          onSleepChoice={sleep.set}
          tracksStore={tracksStore}
          engine={engine}
          castingAway={castingAway}
          canPickSubtitle={canPickSubtitle}
          audioSettingsOpen={audioSettingsOpen}
          onToggleAudioSettings={onToggleAudioSettings}
          audioDelay={audioDelay}
          onAudioDelay={changeAudioDelay}
          subSettingsOpen={subSettingsOpen}
          onToggleSubSettings={onToggleSubSettings}
          subStyle={subStyle}
          onSubStyleChange={onSubStyleChange}
          subDelay={subDelay}
          onSubDelay={changeSubDelay}
          stepLine={stepLine}
          secondSubtitles={secondSubtitles}
          local={local}
          shuffling={shuffling}
          onToggleShuffle={toggleShuffle}
          playVideo={playVideo}
          pickEpisode={pickEpisode}
          currentKey={currentKey}
          savedProgress={source.savedProgress}
          tv={tv}
          sourceInfoShow={sourceInfo.show}
          showSourceInfoRef={showSourceInfoRef}
          setSourceMenu={setSourceMenu}
          flashNotice={flashNotice}
          canParty={canParty}
          profile={profile}
          startHere={startHere}
          abLoop={abLoop.loop}
          onSetAbA={abLoop.setA}
          onSetAbB={abLoop.setB}
          onClearAbLoop={abLoop.clear}
          onSeekTo={seekTo}
          onSeekChapter={seekChapter}
          onBookmarkAdded={onBookmarkAdded}
          chapters={chapters}
          segments={skip.segments}
          videoAdjust={videoAdjust}
          onVideoAdjustChange={onVideoAdjustChange}
          videoAdjustRemember={videoAdjustRemember}
          onVideoAdjustRememberChange={onVideoAdjustRememberChange}
        />
      )}

      {speedMounted && (
        <ClassicSpeedOverlay
          open={options === "speed"}
          dock={dock}
          media={media}
          rate={rate}
          setRate={setRate}
          canPin={canPin}
          pinned={pinned}
          pinner={pinner}
          togglePin={togglePin}
          onClose={closeOptions}
        />
      )}
      {sleepMounted && (
        <ClassicSleepOverlay
          open={options === "sleep"}
          dock={dock}
          media={media}
          type={type}
          choice={sleep.choice}
          onSelect={sleep.set}
          onClose={closeOptions}
        />
      )}
      {tracksMounted && (
        <ClassicTracksOverlay
          open={options === "tracks"}
          dock={dock}
          form={form}
          media={media}
          engine={engine}
          castingAway={castingAway}
          canPickSubtitle={canPickSubtitle}
          tracksStore={tracksStore}
          audioSettingsOpen={audioSettingsOpen}
          setAudioSettingsOpen={setAudioSettingsOpen}
          audioDelay={audioDelay}
          changeAudioDelay={changeAudioDelay}
          subSettingsOpen={subSettingsOpen}
          setSubSettingsOpen={setSubSettingsOpen}
          subStyle={subStyle}
          onSubStyleChange={onSubStyleChange}
          subDelay={subDelay}
          changeSubDelay={changeSubDelay}
          stepLine={stepLine}
          secondSubtitles={secondSubtitles}
          flashNotice={flashNotice}
          onClose={closeOptions}
        />
      )}

      {/* Phones and tablets: the swipes' levels, each at the edge of its half. */}
      {touch && !tv && (
        <TouchVolumeHud store={volumeStore} volumeTop={volumeTop} media={media} held={swipe.active === "right"} />
      )}
      {brightness.available && <BrightnessHud level={brightness.level ?? 0} held={swipe.active === "left"} media={media} />}

      <SkipButton
        active={started ? skip.active : null}
        onSkip={skip.skipActive}
        onCancel={skip.cancelCountdown}
        chromeVisible={chromeVisible}
        countdown={skip.countdown}
        paused={paused}
        onCountdownEnd={skip.finishCountdown}
        glyph={showNextUp ? null : pad("skipOrNext", "nextEpisode")}
      />

      <AnimatePresence>
        {showNextUp && (queuedNext || next) && (
          <motion.div
            className="next-up"
            initial={{ opacity: 0, transform: "translateX(24px)" }}
            animate={{ opacity: 1, transform: "translateX(0px)" }}
            // Arrives at drawer pace; leaves faster — a dismissal shouldn't linger.
            exit={{ opacity: 0, transform: "translateX(24px)", transition: { duration: 0.18, ease: ease.out } }}
            transition={{ duration: 0.3, ease: ease.drawer }}
          >
            {queuedNext ? (
              <>
                <div className="next-up-still">
                  <Img src={queuedNext.background ?? queuedNext.poster} alt="" />
                </div>
                <div className="next-up-text">
                  <span className="next-up-kicker">
                    {(ended || creditsRoll) && stillWatching
                      ? "Are you still watching?"
                      : queueEpisodeBadge(queuedNext)
                        ? `Up Next in Queue · ${queueEpisodeBadge(queuedNext)}`
                        : "Up Next in Queue"}
                  </span>
                  <span className="next-up-title">{queuedNext.name}</span>
                  <div className="next-up-actions">
                    <Button
                      variant="primary"
                      className="next-up-play"
                      title={withShortcut("Play next in queue", "nextEpisode")}
                      onClick={() => {
                        resetAutoplay();
                        if (!playQueuedNext() && next) playVideo(next.id);
                      }}
                    >
                      {autoAdvancing && (
                        <span className="next-up-countdown" data-paused={countdownPaused} style={{ animationDuration: `${countdown}s` }} />
                      )}
                      {pad("skipOrNext", "nextEpisode") ?? <Play size={16} fill="currentColor" />}{" "}
                      {(ended || creditsRoll) && stillWatching ? "Keep Watching" : "Play Now"}
                    </Button>
                    <IconButton variant="glass" className="next-up-dismiss" onClick={() => setNextDismissed(true)} label="Dismiss">
                      <Close size={16} />
                    </IconButton>
                  </div>
                </div>
              </>
            ) : (
              next && (
                <>
                  <div className="next-up-still" data-unwatched={nextUnwatched || undefined}>
                    <Img src={stillFor(next.id) ?? next.thumbnail ?? meta?.background} alt="" />
                  </div>
                  <div className="next-up-text">
                    <span className="next-up-kicker">
                      {(ended || creditsRoll) && stillWatching
                        ? "Are you still watching?"
                        : local
                          ? "Up Next"
                          : `Up Next · ${episodeCode(next.season, next.episode)}`}
                    </span>
                    {skipped.length > 0 && !((ended || creditsRoll) && stillWatching) && (
                      <span className="next-up-skipping">
                        Skipping filler: {skipped.length === 1 ? `episode ${skipped[0].episode}` : `episodes ${skipped[0].episode}–${skipped[skipped.length - 1].episode}`}
                      </span>
                    )}
                    <span className="next-up-title">{next.title}</span>
                    <div className="next-up-actions">
                      <Button
                        variant="primary"
                        className="next-up-play"
                        title={withShortcut("Play next episode", "nextEpisode")}
                        onClick={() => {
                          resetAutoplay();
                          playVideo(next.id);
                        }}
                      >
                        {autoAdvancing && (
                          <span className="next-up-countdown" data-paused={countdownPaused} style={{ animationDuration: `${countdown}s` }} />
                        )}
                        {pad("skipOrNext", "nextEpisode") ?? <Play size={16} fill="currentColor" />}{" "}
                        {(ended || creditsRoll) && stillWatching ? "Keep Watching" : "Play Now"}
                      </Button>
                      <IconButton variant="glass" className="next-up-dismiss" onClick={() => setNextDismissed(true)} label="Dismiss">
                        <Close size={16} />
                      </IconButton>
                    </div>
                  </div>
                </>
              )
            )}
          </motion.div>
        )}
      </AnimatePresence>

      {/* Finished a movie or series finale: offer Replay and Back to Title instead of freezing on a black frame. */}
      {ended && !showNextUp && !castingAway && !sleep.asleep && !ytFramed && (
        <div className="player-ended-card" role="region" aria-label="Playback finished">
          <span className="player-ended-kicker">Finished</span>
          <span className="player-ended-title">{heading || title}</span>
          <div className="player-ended-actions">
            <Button
              variant="primary"
              size="sm"
              onClick={() => {
                setEnded(false);
                seekTo(0);
                void videoRef.current?.play().catch(() => {});
              }}
            >
              <Reset size={15} /> Replay
            </Button>
            <Button variant="glass" size="sm" onClick={onExit}>
              Back to Title
            </Button>
          </div>
        </div>
      )}

      <PauseScreenHost
        meta={meta}
        videoId={videoId}
        media={media}
        unwatched={currentUnwatched}
        onSelectPerson={onSelectPerson}
        inParty={inParty}
        engine={engine}
        playing={ready && started}
        paused={paused}
        ended={ended}
        buffering={buffering}
        controls={chromeVisible}
        layer={!!options || moreOpen || !!sourceMenu || torrentNotice || sleep.warning || sleep.asleep || shortcutsOpen}
        nextUp={showNextUp}
        hasNotice={!!notice}
        casting={castingAway}
        stepping={frameSteps.stepping}
      />
      <RatingPromptHost
        meta={meta}
        type={type}
        metaId={metaId}
        videoId={videoId}
        inParty={inParty}
        ended={ended}
        nextUp={showNextUp}
        local={local}
        link={isLinkId(metaId)}
        shuffle={shuffled || shuffling}
      />

      {inParty && <PlayerPartyReactions />}

      {partyMounted && profile && (
        <ClassicPartyOverlay
          open={options === "party"}
          dockedTo={dock ? "party" : undefined}
          media={media}
          tv={tv}
          profile={profile}
          local={local}
          startHere={startHere}
          onClose={closeOptions}
        />
      )}

      {episodesMounted && (
        <ClassicEpisodesOverlay
          open={options === "episodes"}
          dock={dock}
          media={media}
          type={type}
          local={local}
          meta={meta}
          order={order}
          current={current}
          videoId={videoId}
          progressById={progressById}
          pickSeason={pickSeason}
          setPickSeason={setPickSeason}
          shuffling={shuffling}
          toggleShuffle={toggleShuffle}
          playVideo={playVideo}
          pickEpisode={pickEpisode}
          onClose={closeOptions}
        />
      )}

      {sourcesMounted && (
        <ClassicSourcesOverlay
          open={options === "sources"}
          dock={dock}
          media={media}
          type={type}
          metaId={metaId}
          videoId={videoId}
          meta={meta}
          settings={settings}
          currentKey={currentKey}
          savedProgress={source.savedProgress}
          tv={tv}
          playVideo={playVideo}
          sourceInfoShow={sourceInfo.show}
          showSourceInfoRef={showSourceInfoRef}
          setSourceMenu={setSourceMenu}
          onClose={closeOptions}
        />
      )}

      {classicToolMounted && (
        <ClassicPowerToolOverlay
          open={options === "bookmarks" || options === "chapters" || options === "picture"}
          kind={options === "bookmarks" || options === "chapters" || options === "picture" ? options : null}
          dock={dock}
          media={media}
          videoId={videoId}
          abLoop={abLoop.loop}
          onSetAbA={abLoop.setA}
          onSetAbB={abLoop.setB}
          onClearAbLoop={abLoop.clear}
          onSeekTo={seekTo}
          onSeekChapter={seekChapter}
          onBookmarkAdded={onBookmarkAdded}
          chapters={chapters}
          segments={skip.segments}
          videoAdjust={videoAdjust}
          onVideoAdjustChange={onVideoAdjustChange}
          videoAdjustRemember={videoAdjustRemember}
          onVideoAdjustRememberChange={onVideoAdjustRememberChange}
          onClose={closeOptions}
        />
      )}

      <StatsOverlay open={statsOpen} media={media} sourceInfo={statsSourceInfo} onClose={closeStats} />
      <PlayerOsdPill message={quickKeys.osd} onDismiss={quickKeys.clearOsd} />
      <ShortcutsHud open={shortcutsOpen} onClose={closeShortcuts} onCustomize={onCustomizeShortcuts} surface="dark" inPlayer />

      {sourceMenu && (
        <TvSourceMenu
          anchor={sourceMenu.anchor}
          onClose={() => {
            setSourceMenu(null);
            sourceMenu.anchor.focus({ preventScroll: true });
          }}
          onInfo={() => {
            setSourceMenu(null);
            showSourceInfoRef.current(sourceMenu.r, sourceMenu.anchor);
          }}
          onPlay={() => {
            setSourceMenu(null);
            if (streamKey(sourceMenu.r) !== currentKey) playVideo(videoId, sourceMenu.r.stream);
          }}
        />
      )}
      {sourceInfo.panel}
      {/* Over everything while locked: touches go nowhere but its Unlock chip; playback carries on. */}
      {touchLock.locked && (
        <TouchLockLayer
          onUnlock={() => {
            touchLock.unlock();
            poke(false, "unlocked");
          }}
        />
      )}
    </div>
  );
}

/** The Sources row of this video's finished download (#23); the others are indexes into the ranked list. */
const DOWNLOADED = "downloaded";

/**
 * Playing on a TV (AirPlay, Chromecast): the show's art, what plays where above the centre controls, which drive
 * the TV, and the way back below them, so the two never overlap (player.css).
 */
function CastingPanel({ art, icon, title, hint, action }: { art?: string; icon: React.ReactNode; title: string; hint: string; action: React.ReactNode }) {
  return (
    <div className="player-casting">
      {art && <Img className="player-status-bg" src={art} alt="" />}
      <div className="player-casting-content">
        <div className="player-casting-head">
          {icon}
          <p className="t-title2">{title}</p>
          <p className="t-callout player-casting-hint">{hint}</p>
        </div>
        <div className="player-casting-gap" aria-hidden />
        <div className="player-casting-action">{action}</div>
      </div>
    </div>
  );
}

function ActionButton({
  icon,
  label,
  glyph,
  onClick,
}: {
  icon: React.ReactNode;
  label: string;
  /** The controller button that does the same (TV mode with a controller). */
  glyph?: React.ReactNode;
  /** Gets the button, for a menu that opens from it. */
  onClick: (el: HTMLButtonElement) => void;
}) {
  return (
    // Named by its label even where the label isn't drawn (a phone held upright shows the glyphs alone).
    <button className="player-action pressable" onClick={(e) => onClick(e.currentTarget)} aria-label={label} title={label}>
      {icon}
      <span aria-hidden>{label}</span>
      {glyph}
    </button>
  );
}

/**
 * A button in the desktop dock that opens one of the player's panels above itself (OptionsOverlay's `dockedTo`
 * finds it by `data-panel`). Pressed again, it closes the panel.
 */
function DockPanelButton({
  panel,
  open,
  label,
  title,
  shortcut,
  onOpen,
  onClose,
  children,
}: {
  panel: string;
  /** The panel open now, if any. */
  open: string | null;
  label: string;
  title: string;
  shortcut?: string | null;
  onOpen: (el: HTMLButtonElement) => void;
  onClose: () => void;
  children: React.ReactNode;
}) {
  const isOpen = open === panel;
  return (
    <Tip content={title} shortcut={shortcut} side="top" disabled={isOpen}>
      <IconButton
        variant="player"
        data-panel={panel}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        label={label}
        onClick={(e) => (isOpen ? onClose() : onOpen(e.currentTarget))}
      >
        {children}
      </IconButton>
    </Tip>
  );
}

/** Whether "Window pinned, press P to unpin" (#266) has been shown on this device. */
const PIN_HINT = "polar.pinHint";
function pinHintSeen() {
  try {
    return !!localStorage.getItem(PIN_HINT);
  } catch {
    return false;
  }
}

/**
 * Android and iOS phones and tablets (#179, #460): their volume buttons and the system's volume
 * panel or Control Centre set the volume, so the player has no volume button or slider and plays
 * at full volume itself (a level or mute set before can't be left stuck with nothing to undo it).
 * TV mode leaves it to the system too (Player's `systemSound`).
 */
const systemVolume = (os === "android" || os === "ios") && !isTvDevice;

/** The volume last set, 0–1 (1 when none was, or it isn't a number; always 1 where the system sets it). */
function savedVolume() {
  if (systemVolume) return 1;
  const v = Number(localStorage.getItem("polar.volume") ?? 1);
  return Number.isFinite(v) ? Math.min(Math.max(...MAX_VOLUMES), Math.max(0, v)) : 1;
}

/** `value` once it has stayed the same for `ms`, else null: a blip never shows. */
function useLasting<T>(value: T | null, ms: number): T | null {
  const [lasting, setLasting] = useState<T | null>(null);
  useEffect(() => {
    if (value == null) return setLasting(null);
    const t = window.setTimeout(() => setLasting(value), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return value == null ? null : lasting === value ? lasting : null;
}

/** Crisp double fast-forward chevrons for the Hold-for-2x pill. */
function HoldChevrons() {
  return (
    <svg className="player-hold-chevrons" width={16} height={16} viewBox="0 0 16 16" fill="none" aria-hidden>
      <path className="player-hold-c1" d="M3.25 3.75 7.75 8l-4.5 4.25" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
      <path className="player-hold-c2" d="M8.5 3.75 13 8l-4.5 4.25" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

/** A short message over the player (a source skipped, an intro skipped) that clears itself. */
function useNotice() {
  const [notice, setNotice] = useState<string | null>(null);
  const timer = useRef<number>(undefined);
  const flash = useCallback((text: string, ms: number) => {
    window.clearTimeout(timer.current);
    setNotice(text);
    timer.current = window.setTimeout(() => setNotice(null), ms);
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return [notice, flash] as const;
}

/** Keeps an overlay or sheet mounted just long enough for its CSS exit transition, then unmounts it completely. */
function useKeepMounted(open: boolean, exitMs: number): boolean {
  const [mounted, setMounted] = useState(open);
  useEffect(() => {
    if (open) {
      setMounted(true);
      return;
    }
    if (!mounted) return;
    const t = window.setTimeout(() => setMounted(false), exitMs);
    return () => window.clearTimeout(t);
  }, [open, mounted, exitMs]);
  return open || mounted;
}

// --- Isolated external stores (keep high-frequency updates out of root Player) ---

interface StartLogStore {
  add: LogStep;
  subscribe: (listener: () => void) => () => void;
  getSteps: () => StartStep[];
}

function useStartLogStore(): StartLogStore {
  return useMemo(() => {
    const t0 = performance.now();
    let keyOfLast: string | undefined;
    const lastSaid = new Map<string, number>();
    let steps: StartStep[] = [];
    const listeners = new Set<() => void>();
    const notify = () => listeners.forEach((l) => l());

    const add: LogStep = (text, tone: StepTone = "info", stage?: StartStage, key?: string) => {
      const now = performance.now();
      const said = `${tone}|${stage}|${text}`;
      const before = lastSaid.get(said);
      lastSaid.set(said, now);
      if (key == null && before !== undefined && now - before < START_LOG_SAME_STEP_MS) return;
      const step: StartStep = { at: now - t0, text: redact(text), tone, stage };
      const replace = key != null && keyOfLast === key;
      keyOfLast = key;
      if (replace) steps = [...steps.slice(0, -1), step];
      else if (steps.length < START_LOG_MAX_STEPS) steps = [...steps, step];
      else return;
      notify();
    };

    return {
      add,
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      getSteps: () => steps,
    };
  }, []);
}

interface VolumeLevelSnapshot {
  volume: number;
  muted: boolean;
}

interface VolumeHudSnapshot extends VolumeLevelSnapshot {
  ping: VolumePing;
}

interface VolumeStore {
  subscribe: (listener: () => void) => () => void;
  getLevelSnapshot: () => VolumeLevelSnapshot;
  getHudSnapshot: () => VolumeHudSnapshot;
  setVolumeUnmuted: (next: number) => void;
  setFromSwipe: (level: number) => void;
  step: (by: number, unmute?: boolean) => void;
  toggleMute: () => void;
  setSleepGain: (gain: number) => void;
  syncEnv: (media: MediaLike | null, volumeTop: number, systemSound: boolean) => void;
  applyToMedia: () => void;
  flushPersist: () => void;
}

function useVolumeStore(): VolumeStore {
  return useMemo(() => {
    const initialVolume = savedVolume();
    let levelSnap: VolumeLevelSnapshot = { volume: initialVolume, muted: false };
    let hudSnap: VolumeHudSnapshot = { volume: initialVolume, muted: false, ping: { n: 0, dir: "up" } };
    let media: MediaLike | null = null;
    let volumeTop = 1;
    let systemSound = systemVolume;
    let sleepGainVal = 1;
    let persistTimer: number | undefined;
    let dirty = false;
    const listeners = new Set<() => void>();
    const notify = () => listeners.forEach((l) => l());

    const applyToMedia = () => {
      if (!media) return;
      media.volume = sliderAmplitude(systemSound ? 1 : levelSnap.volume, volumeTop) * sleepGainVal;
      media.muted = !systemSound && levelSnap.muted;
    };

    const schedulePersist = () => {
      if (systemSound) return;
      dirty = true;
      window.clearTimeout(persistTimer);
      persistTimer = window.setTimeout(() => {
        persistTimer = undefined;
        dirty = false;
        storeLocal("polar.volume", String(levelSnap.volume));
      }, VOLUME_PERSIST_DEBOUNCE_MS);
    };

    const flushPersist = () => {
      if (persistTimer !== undefined) {
        window.clearTimeout(persistTimer);
        persistTimer = undefined;
      }
      if (dirty && !systemSound) {
        dirty = false;
        storeLocal("polar.volume", String(levelSnap.volume));
      }
    };

    const commit = (nextVolume: number, nextMuted: boolean, nextPing?: VolumePing) => {
      const volumeChanged = nextVolume !== levelSnap.volume;
      const levelChanged = volumeChanged || nextMuted !== levelSnap.muted;
      const pingChanged = nextPing !== undefined && nextPing !== hudSnap.ping;
      if (!levelChanged && !pingChanged) return;
      if (levelChanged) levelSnap = { volume: nextVolume, muted: nextMuted };
      hudSnap = { volume: nextVolume, muted: nextMuted, ping: nextPing ?? hudSnap.ping };
      applyToMedia();
      if (volumeChanged) schedulePersist();
      notify();
    };

    return {
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      getLevelSnapshot: () => levelSnap,
      getHudSnapshot: () => hudSnap,
      setVolumeUnmuted(next: number) {
        commit(next, false);
      },
      setFromSwipe(level: number) {
        const before = levelSnap.muted ? 0 : Math.min(levelSnap.volume, volumeTop);
        if (level === before) return;
        commit(level, false, { n: hudSnap.ping.n + 1, dir: level > before ? "up" : "down" });
      },
      step(by: number, unmute = false) {
        const next = Math.min(volumeTop, Math.max(0, +(Math.min(levelSnap.volume, volumeTop) + by).toFixed(2)));
        commit(next, unmute ? false : levelSnap.muted);
      },
      toggleMute() {
        commit(levelSnap.volume, !levelSnap.muted);
      },
      setSleepGain(gain: number) {
        if (gain === sleepGainVal) return;
        sleepGainVal = gain;
        applyToMedia();
      },
      syncEnv(nextMedia: MediaLike | null, nextTop: number, nextSystem: boolean) {
        media = nextMedia;
        volumeTop = nextTop;
        systemSound = nextSystem;
      },
      applyToMedia,
      flushPersist,
    };
  }, []);
}

interface SleepStore {
  subscribe: (listener: () => void) => () => void;
  getShownLeft: () => number | null;
  getGain: () => number;
}

/**
 * Sleep timer controller (#270): ticks at 1 Hz (4 Hz during the final 30 s fade) internally without
 * re-rendering root Player. Volume fade is applied imperatively via `onGainChange`, and leaf countdown
 * displays subscribe to `store` quantized to whole seconds (max 1 Hz).
 */
function useSleepController(media: MediaLike | null, onGainChange: (gain: number) => void) {
  const [choice, setChoice] = useState<SleepChoice>("off");
  const [timer, setTimer] = useState<SleepTimer | null>(null);
  const [asleep, setAsleep] = useState(false);
  const [warning, setWarning] = useState(false);

  const timerRef = useRef<SleepTimer | null>(timer);
  timerRef.current = timer;
  const mediaRef = useRef<MediaLike | null>(media);
  mediaRef.current = media;
  const asleepRef = useRef(asleep);
  asleepRef.current = asleep;
  const onGainRef = useRef(onGainChange);
  onGainRef.current = onGainChange;

  const internal = useMemo(() => {
    let left: number | null = null;
    let shownLeft: number | null = null;
    let gain = 1;
    const listeners = new Set<() => void>();
    const notify = () => listeners.forEach((l) => l());
    const store: SleepStore = {
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      getShownLeft: () => shownLeft,
      getGain: () => gain,
    };
    return {
      store,
      getLeft: () => left,
      update(nextLeft: number | null, nextGain: number) {
        left = nextLeft;
        const nextShown = nextLeft == null ? null : Math.max(0, Math.ceil(nextLeft / 1000)) * 1000;
        if (nextGain !== gain) {
          gain = nextGain;
          onGainRef.current(nextGain);
        }
        if (nextShown !== shownLeft) {
          shownLeft = nextShown;
          notify();
        }
      },
      reset(keepMuted = false) {
        left = null;
        const targetGain = keepMuted ? 0 : 1;
        if (gain !== targetGain) {
          gain = targetGain;
          onGainRef.current(targetGain);
        }
        if (shownLeft !== null) {
          shownLeft = null;
          notify();
        }
      },
    };
  }, []);

  const fallAsleep = useCallback(() => {
    // Pause synchronously and hold gain at 0 until wake/set/cancel so audio never spikes back to 100% before pause settles.
    mediaRef.current?.pause();
    asleepRef.current = true;
    internal.reset(true);
    setTimer(null);
    setChoice("off");
    setWarning(false);
    setAsleep(true);
  }, [internal]);

  useEffect(() => {
    if (!timer) {
      internal.reset(asleepRef.current);
      setWarning(false);
      return;
    }
    let handle: number | undefined;
    const tick = () => {
      const now = Date.now();
      const left = media ? sleepLeft(timer, now, media.duration - media.currentTime, media.playbackRate) : null;
      if (sleepDone(left)) {
        fallAsleep();
        return;
      }
      const gain = sleepGain(left);
      internal.update(left, gain);
      const warn = sleepWarns(left);
      setWarning((w) => (w === warn ? w : warn));
      const fading = left != null && left < FADE_MS + 1000;
      handle = window.setTimeout(tick, fading ? 250 : 1000);
    };
    tick();
    return () => window.clearTimeout(handle);
  }, [timer, media, internal, fallAsleep]);

  useEffect(() => {
    if (!media || timer?.kind !== "episode") return;
    return bindMediaEvents(media, ["ended"], fallAsleep);
  }, [media, timer, fallAsleep]);

  const set = useCallback(
    (next: SleepChoice) => {
      asleepRef.current = false;
      internal.reset(false);
      setChoice(next);
      setTimer(startSleep(next, Date.now()));
      setAsleep(false);
    },
    [internal],
  );

  const extend = useCallback(() => {
    const t = timerRef.current;
    if (!t) return;
    const now = Date.now();
    setTimer(extendSleep(t, now, internal.getLeft()));
    if (t.kind === "episode") setChoice("15");
  }, [internal]);

  const cancel = useCallback(() => {
    asleepRef.current = false;
    internal.reset(false);
    setTimer(null);
    setChoice("off");
    setWarning(false);
  }, [internal]);

  const wake = useCallback(() => {
    asleepRef.current = false;
    internal.reset(false);
    setAsleep(false);
  }, [internal]);

  return {
    choice,
    warning,
    asleep,
    store: internal.store,
    set,
    extend,
    cancel,
    wake,
  };
}

interface TracksSnapshot {
  audio: TrackOption[];
  audioId: string | undefined;
  selectAudio: (id: string) => void;
  subtitles: TrackOption[];
  subId: string;
  selectSubtitle: (id: string) => void | Promise<void>;
  secondId: string;
  selectSecond: (id: string) => void | Promise<void>;
  subtitlesLoading: boolean;
}

interface TracksStore {
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => TracksSnapshot;
  publish: (next: TracksSnapshot) => void;
}

const INITIAL_TRACKS_SNAPSHOT: TracksSnapshot = {
  audio: [],
  audioId: undefined,
  selectAudio: NOOP,
  subtitles: [{ id: "off", label: "Off" }],
  subId: "off",
  selectSubtitle: NOOP,
  secondId: "off",
  selectSecond: NOOP,
  subtitlesLoading: false,
};

function useTracksStore(): TracksStore {
  return useMemo(() => {
    let snap = INITIAL_TRACKS_SNAPSHOT;
    const listeners = new Set<() => void>();
    return {
      subscribe(listener) {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      getSnapshot: () => snap,
      publish(next: TracksSnapshot) {
        if (
          snap.audio === next.audio &&
          snap.audioId === next.audioId &&
          snap.selectAudio === next.selectAudio &&
          snap.subtitles === next.subtitles &&
          snap.subId === next.subId &&
          snap.selectSubtitle === next.selectSubtitle &&
          snap.secondId === next.secondId &&
          snap.selectSecond === next.selectSecond &&
          snap.subtitlesLoading === next.subtitlesLoading
        ) {
          return;
        }
        snap = next;
        listeners.forEach((l) => l());
      },
    };
  }, []);
}

function useStableTrackOptions(list: TrackOption[]): TrackOption[] {
  const ref = useRef(list);
  const prev = ref.current;
  if (
    prev.length === list.length &&
    prev.every((a, i) => a.id === list[i].id && a.label === list[i].label && a.detail === list[i].detail)
  ) {
    return prev;
  }
  ref.current = list;
  return list;
}

/** Runs `useTracks` and mpv subtitle styling outside root `Player` so track/addon/pref ticks don't re-render the whole screen. */
const TracksBridge = memo(function TracksBridge({
  store,
  media,
  engine,
  mpv,
  type,
  videoId,
  prefs,
  onPrefChange,
  file,
  online,
  memoryKey,
  subStyle,
  subDelay,
  subLift,
}: {
  store: TracksStore;
  media: MediaLike | null;
  engine: "mpv" | "html" | "youtube" | null;
  mpv: MpvMedia;
  type: ContentType;
  videoId: string;
  prefs: { audio: string; subtitle: string; subtitleMode: "always" | "foreign" };
  onPrefChange: (patch: { audioLanguage?: string; subtitleLanguage?: string }) => void;
  file: VideoFile;
  online: boolean;
  memoryKey?: string;
  subStyle: SubtitleStyle;
  subDelay: number;
  subLift: number;
}) {
  const tracks = useTracks(media, type, videoId, prefs, onPrefChange, file, online, memoryKey);
  const stableAudio = useStableTrackOptions(tracks.audio);
  const stableSubtitles = useStableTrackOptions(tracks.subtitles);
  const actionsRef = useRef({
    selectAudio: tracks.selectAudio,
    selectSubtitle: tracks.selectSubtitle,
    selectSecond: tracks.selectSecond,
  });
  actionsRef.current = {
    selectAudio: tracks.selectAudio,
    selectSubtitle: tracks.selectSubtitle,
    selectSecond: tracks.selectSecond,
  };
  const selectAudio = useCallback((id: string) => actionsRef.current.selectAudio(id), []);
  const selectSubtitle = useCallback((id: string) => actionsRef.current.selectSubtitle(id), []);
  const selectSecond = useCallback((id: string) => actionsRef.current.selectSecond(id), []);

  useLayoutEffect(() => {
    store.publish({
      audio: stableAudio,
      audioId: tracks.audioId,
      selectAudio,
      subtitles: stableSubtitles,
      subId: tracks.subId,
      selectSubtitle,
      secondId: tracks.secondId,
      selectSecond,
      subtitlesLoading: tracks.subtitlesLoading,
    });
  }, [
    store,
    stableAudio,
    tracks.audioId,
    selectAudio,
    stableSubtitles,
    tracks.subId,
    selectSubtitle,
    tracks.secondId,
    selectSecond,
    tracks.subtitlesLoading,
  ]);

  useEffect(() => {
    if (engine !== "mpv") return;
    applySubtitleStyleToMpv(mpv, subStyle, subDelay, subLift);
    const onTracks = () => applySubtitleStyleToMpv(mpv, subStyle, subDelay, subLift);
    const onLoaded = () => {
      forgetAssOverride(mpv);
      onTracks();
    };
    mpv.addEventListener("loadedmetadata", onLoaded);
    mpv.addEventListener("tracks", onTracks);
    return () => {
      mpv.removeEventListener("loadedmetadata", onLoaded);
      mpv.removeEventListener("tracks", onTracks);
    };
  }, [engine, mpv, subStyle, subDelay, subLift, tracks.subId]);

  return null;
});

/** Headless bridge forwarding only `(inParty, memberCount)` to root Player so party ticks stay isolated. */
const PartySummaryBridge = memo(function PartySummaryBridge({
  onChange,
}: {
  onChange: (inParty: boolean, members: number) => void;
}) {
  const party = useParty();
  const inParty = !!party;
  const members = party?.members.length ?? 0;
  useEffect(() => {
    onChange(inParty, members);
  }, [inParty, members, onChange]);
  return null;
});

/** Runs `usePartySync` in a null leaf so Watch Party state ticks never re-render root Player. */
const PartySyncHost = memo(function PartySyncHost(props: Parameters<typeof usePartySync>[0]) {
  usePartySync(props);
  return null;
});

/** Runs `useMpvTune` in a null leaf so unrelated pref changes never re-render root Player. */
const MpvTuneHost = memo(function MpvTuneHost({ mpv, fullscreen }: { mpv: MpvMedia | null; fullscreen: boolean }) {
  useMpvTune(mpv, fullscreen);
  return null;
});

// --- Isolated leaf components ---

function PlayerStatusHost({
  store,
  state,
  error,
  rawError,
  logo,
  logos,
  artPending,
  name,
  episode,
  background,
  engine,
  forceHtml,
  hasNextSource,
  allowFix,
  appliedFixes,
  onApplyFix,
  backend,
  onSources,
  onSettings,
  onRetry,
  onYouTube,
}: {
  store: StartLogStore;
  state: ReturnType<typeof useSource>["state"];
  error: string | null;
  rawError: string | null;
  logo?: string;
  logos?: string[];
  artPending?: boolean;
  name?: string;
  episode?: string;
  background?: string;
  engine: "mpv" | "html" | "youtube" | null;
  forceHtml: boolean;
  hasNextSource: boolean;
  allowFix: boolean;
  appliedFixes: string[];
  onApplyFix?: (fix: FixAction) => void;
  backend: string;
  onSources?: () => void;
  onSettings?: (page: "sources" | "addons") => void;
  onRetry?: () => void;
  onYouTube?: () => void;
}) {
  const steps = useSyncExternalStore(store.subscribe, store.getSteps);
  const failedNow = state.status === "failed" || !!rawError;
  const activeErrorText = rawError ?? (state.status === "failed" ? state.reason : null);
  const diagnosis = useMemo(
    () => (allowFix && failedNow ? classifyPlaybackError(steps, activeErrorText) : null),
    [allowFix, failedNow, steps, activeErrorText],
  );
  const nextFix = useMemo(() => {
    if (!diagnosis) return undefined;
    return buildFixPlan(diagnosis, getPrefs(), {
      engine,
      hasNextSource,
      canHtmlFallback: engine === "mpv" && !forceHtml && state.status === "ready",
    }).find((a) => !appliedFixes.includes(a.id));
  }, [diagnosis, engine, hasNextSource, forceHtml, appliedFixes, state.status]);

  return (
    <PlayerStatus
      state={state}
      error={error}
      logo={logo}
      logos={logos}
      artPending={artPending}
      name={name}
      episode={episode}
      background={background}
      steps={steps}
      backend={backend}
      onSources={onSources}
      onSettings={onSettings}
      onRetry={onRetry}
      onFix={allowFix && nextFix && onApplyFix ? () => onApplyFix(nextFix) : undefined}
      fixDetail={nextFix?.label}
      diagnosisNote={diagnosis && diagnosis.kind !== "unknown" ? diagnosis.summary : undefined}
      onYouTube={onYouTube}
    />
  );
}

const PlayerPartyHold = memo(function PlayerPartyHold({ videoId }: { videoId: string }) {
  const party = useParty();
  if (!party) return null;
  return <PartyHold party={party} videoId={videoId} />;
});

const PlayerPartyNotes = memo(function PlayerPartyNotes() {
  const party = useParty();
  if (!party) return null;
  return <PartyNotes party={party} />;
});

const PlayerPartyBadge = memo(function PlayerPartyBadge({ onOpen }: { onOpen: () => void }) {
  const party = useParty();
  if (!party) return null;
  return <PartyBadge party={party} onOpen={onOpen} />;
});

const PlayerPartyReactions = memo(function PlayerPartyReactions() {
  const party = useParty();
  if (!party || (party.reactions?.length ?? 0) === 0) return null;
  return (
    <div className="party-reactions-stage" aria-live="polite" aria-label="Party reactions">
      {(party.reactions ?? []).map((r) => (
        <span key={r.id} className="party-reaction-float">
          <span className="party-reaction-emoji" aria-hidden>
            {r.emoji}
          </span>
          {r.who?.name && <span className="party-reaction-who">{r.who.name}</span>}
        </span>
      ))}
    </div>
  );
});

const DeskPartyPanelHost = memo(function DeskPartyPanelHost({
  me,
  onStart,
  link,
  onClose,
}: {
  me: NonNullable<ReturnType<typeof useAccount>["profile"]>;
  onStart?: () => void;
  link: boolean;
  onClose: () => void;
}) {
  const party = useParty();
  return <DeskPartyPanel party={party} me={me} onStart={onStart} link={link} onClose={onClose} />;
});

const SleepTimelineBadge = memo(function SleepTimelineBadge({ store }: { store: SleepStore }) {
  const left = useSyncExternalStore(store.subscribe, store.getShownLeft);
  if (left == null) return null;
  return (
    <span className="player-sleep tabular" role="timer" aria-label={`Sleep timer: ${sleepLabel(left)} left`}>
      <Moon size={16} />
      {sleepLabel(left)}
    </span>
  );
});

const SleepMoreMenuItem = memo(function SleepMoreMenuItem({ store, onOpen }: { store: SleepStore; onOpen: () => void }) {
  const left = useSyncExternalStore(store.subscribe, store.getShownLeft);
  return (
    <MenuItem onClick={onOpen} meta={left != null ? sleepLabel(left) : undefined}>
      Sleep Timer
    </MenuItem>
  );
});

const SleepWarningPrompt = memo(function SleepWarningPrompt({
  store,
  onExtend,
  onCancel,
}: {
  store: SleepStore;
  onExtend: () => void;
  onCancel: () => void;
}) {
  const left = useSyncExternalStore(store.subscribe, store.getShownLeft);
  return (
    <div className="sleep-prompt" role="alertdialog" aria-label="Sleep timer">
      <span className="sleep-prompt-text">
        <Moon size={18} /> Stopping in {sleepLabel(left ?? 0)}
      </span>
      <Button size="sm" variant="primary" onClick={onExtend}>
        +15 min
      </Button>
      <Button size="sm" variant="glass" onClick={onCancel}>
        Cancel
      </Button>
    </div>
  );
});

const ClassicVolumeControl = memo(function ClassicVolumeControl({
  store,
  volumeTop,
  sliderFolded,
  volumeOpen,
  setVolumeOpen,
  dock,
  touch,
}: {
  store: VolumeStore;
  volumeTop: number;
  sliderFolded: boolean;
  volumeOpen: boolean;
  setVolumeOpen: React.Dispatch<React.SetStateAction<boolean>>;
  dock: boolean;
  touch: boolean;
}) {
  const { volume, muted } = useSyncExternalStore(store.subscribe, store.getLevelSnapshot);
  const shown = muted ? 0 : Math.min(volume, volumeTop);
  const VolumeIcon = muted || volume === 0 ? VolumeMuted : Volume;
  return (
    <div className="player-volume" data-folded={sliderFolded || undefined} data-open={volumeOpen || undefined}>
      <Tip content={muted ? "Unmute" : "Mute"} shortcut={shortcutText("mute")} side={dock ? "top" : "bottom"}>
        <IconButton
          variant="player"
          onClick={() => (sliderFolded && touch ? setVolumeOpen((o) => !o) : store.toggleMute())}
          label={sliderFolded && touch ? "Volume" : muted ? "Unmute" : "Mute"}
          aria-expanded={sliderFolded && touch ? volumeOpen : undefined}
        >
          <VolumeIcon size={22} />
        </IconButton>
      </Tip>
      <span className="player-volume-slider">
        <input
          type="range"
          min={0}
          max={volumeTop}
          step={0.01}
          value={shown}
          data-boost={volumeTop > 1 || undefined}
          onChange={(e) => store.setVolumeUnmuted(Number(e.target.value))}
          aria-label="Volume"
          aria-valuetext={`${Math.round(shown * 100)}%`}
          style={
            {
              "--value": `${(shown / volumeTop) * 100}%`,
              "--unity-frac": volumeTop > 1 ? 1 / volumeTop : undefined,
            } as React.CSSProperties
          }
        />
      </span>
    </div>
  );
});

const TouchVolumeHud = memo(function TouchVolumeHud({
  store,
  volumeTop,
  media,
  held,
}: {
  store: VolumeStore;
  volumeTop: number;
  media: MediaLike | null;
  held: boolean;
}) {
  const { volume, muted, ping } = useSyncExternalStore(store.subscribe, store.getHudSnapshot);
  return <VolumeHud volume={Math.min(volume, volumeTop)} max={volumeTop} muted={muted} ping={ping} media={media} side="right" held={held} />;
});

/** Subscribes to SleepStore (1 Hz max) and VolumeStore (60 Hz drag) so root Player stays completely idle. */
const DeskPlayerChromeHost = memo(function DeskPlayerChromeHost({
  sleepStore,
  volumeStore,
  ...rest
}: Omit<DeskPlayerChromeProps, "sleepLeft" | "volume" | "muted" | "onVolume" | "onToggleMute"> & {
  sleepStore: SleepStore;
  volumeStore: VolumeStore;
}) {
  const sleepLeft = useSyncExternalStore(sleepStore.subscribe, sleepStore.getShownLeft);
  const { volume, muted } = useSyncExternalStore(volumeStore.subscribe, volumeStore.getLevelSnapshot);
  return (
    <DeskPlayerChrome
      {...rest}
      sleepLeft={sleepLeft}
      volume={volume}
      muted={muted}
      onVolume={volumeStore.setVolumeUnmuted}
      onToggleMute={volumeStore.toggleMute}
    />
  );
});

// --- Shared picker hooks (only mounted when an overlay/sheet is open) ---

function useEpisodePickerData(
  meta: Meta | undefined,
  order: ReturnType<typeof useEpisodeOrders>["view"],
  current: Video | undefined,
  pickSeason: number | undefined,
) {
  const seasons = useMemo(() => (meta?.videos ? seasonsOf(meta) : []), [meta]);
  const seasonGroups = useMemo(() => (meta ? shelfGroups(meta.videos ?? EMPTY_VIDEOS, seasons, order) : []), [meta, seasons, order]);
  const shownSeason =
    (seasonGroups.some((g) => g.id === pickSeason) ? pickSeason : undefined) ?? (current && shelfGroupOf(current, order)) ?? seasonGroups[0]?.id;
  const shownEpisodes = useMemo(() => seasonGroups.find((g) => g.id === shownSeason)?.videos ?? EMPTY_VIDEOS, [seasonGroups, shownSeason]);
  return { seasonGroups, shownSeason, shownEpisodes };
}

function useLocalFolderItems(local: boolean, meta: Meta | undefined): OptionItem[] {
  const { data: recentFiles } = useRecentFiles();
  return useMemo<OptionItem[]>(() => {
    if (!local) return EMPTY_OPTIONS;
    const recent = new Map((recentFiles ?? []).map((r) => [fileId(r.path), r]));
    return (meta?.videos ?? []).map((v) => {
      const { length, stopped } = filePlace(recent.get(v.id));
      return {
        id: v.id,
        label: v.title,
        detail: length === undefined ? undefined : stopped === undefined ? formatTime(length) : formatRemaining(stopped, length),
        progress: length && stopped !== undefined ? stopped / length : undefined,
      };
    });
  }, [local, meta, recentFiles]);
}

function usePlayerSources({
  active,
  type,
  metaId,
  videoId,
  meta,
  settings,
  currentKey,
  savedProgress,
  media,
  tv,
  playVideo,
  sourceInfoShow,
  showSourceInfoRef,
  setSourceMenu,
}: {
  active: boolean;
  type: ContentType;
  metaId: string;
  videoId: string;
  meta: Meta | undefined;
  settings: Settings | undefined;
  currentKey: string | undefined;
  savedProgress: readonly Progress[] | undefined;
  media: MediaLike | null;
  tv: boolean;
  playVideo: (id: string, s?: Stream, keepShuffle?: boolean) => void;
  sourceInfoShow: ReturnType<typeof useSourceInfo>["show"];
  showSourceInfoRef: React.MutableRefObject<(r: RankedStream, anchor: HTMLElement) => void>;
  setSourceMenu: React.Dispatch<React.SetStateAction<{ r: RankedStream; anchor: HTMLElement } | null>>;
}) {
  const tr = useT();
  const { locale } = useLocale();
  const streams = useStreams(type, active ? videoId : undefined);
  const partial = usePartialStreams(type, active ? videoId : undefined);
  const staleRefetch = streams.isFetching && (streams.isStale || !streams.data?.streams.length);
  const freshWhole = staleRefetch ? undefined : streams.data;
  const effectiveStreams = freshWhole ?? (streams.isFetching && partial?.streams.length ? partial : undefined);
  const rankedStreams = useMemo(() => effectiveStreams?.streams ?? EMPTY_RANKED, [effectiveStreams]);
  const { data: downloads } = useDownloads();
  const downloaded = useMemo(() => downloadedStream(downloads, videoId), [downloads, videoId]);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const sourceFilters = useSourceFilters(
    active ? effectiveStreams?.streams : undefined,
    settings,
    metaId,
    runtimeSeconds(meta?.runtime),
    airedAt(meta, videoId),
    meta?.details?.originalLanguage,
    wantedTitle,
  );
  const orderedView = useMemo(() => sourceFilters.view.map((x) => x.r), [sourceFilters.view]);
  const lastUsed = useMemo(
    () => lastUsedSource(savedProgress, { type, metaId, videoId }, orderedView, (r) => !r.otherEpisode && !sourceFilters.wrongTitle(r)),
    [savedProgress, type, metaId, videoId, orderedView, sourceFilters.wrongTitle],
  );
  const lastUsedText = useMemo(() => (lastUsed ? lastUsedLabel(lastUsed, videoId) : undefined), [lastUsed, videoId, locale]);
  const hiddenSources = effectiveStreams?.hidden ?? 0;
  const readinessTargets = useMemo(
    () => (active ? sourceFilters.view.slice(0, Math.min(sourceFilters.matched, READY_CHECKS)).map(({ r }) => r) : EMPTY_RANKED),
    [active, sourceFilters.view, sourceFilters.matched],
  );
  const readiness = useReadiness(readinessTargets, active);

  showSourceInfoRef.current = (r, anchor) => {
    const playing = currentKey !== undefined && streamKey(r) === currentKey;
    const matchedLastUsed = lastUsed && !r.otherEpisode && !sourceFilters.wrongTitle(r) && streamKey(r) === lastUsed.key ? lastUsed : undefined;
    void (playing ? playingReport(media) : Promise.resolve(undefined)).then((report) =>
      sourceInfoShow(
        r,
        sourceRow(r).title,
        {
          filter: sourceFilters.filter,
          sort: sourceFilters.sort,
          match: sourceFilters.match(r),
          wrongTitle: sourceFilters.wrongTitle(r),
          best: sourceFilters.bestMatch,
          playing: report,
          ...(matchedLastUsed ? { lastUsed: { label: tr("player.sources.lastUsed"), value: lastUsedInfoValue(matchedLastUsed, videoId) } } : {}),
        },
        anchor,
      ),
    );
  };

  const sourceItems = useMemo<OptionItem[]>(() => {
    if (!active && !rankedStreams.length) return EMPTY_OPTIONS;
    const rank = new Map(rankedStreams.map((r, i) => [r, i]));
    const tail = sourceFilters.view.slice(sourceFilters.otherEpisodes);
    const tailHasEp = tail.some(({ r }) => r.otherEpisode);
    const tailHasTitle = tail.some(({ r }) => !!sourceFilters.wrongTitle(r));
    const tailHeading = tailHasEp && tailHasTitle ? "Other episodes & titles" : tailHasTitle ? "Other titles" : "Other episodes";

    let displayView = sourceFilters.view;
    if (sourceFilters.sort === "best" && lastUsed && sourceFilters.matched > 1) {
      const luIdx = displayView.findIndex(
        (entry, i) =>
          i > 0 &&
          i < sourceFilters.matched &&
          streamKey(entry.r) === lastUsed.key &&
          !(entry.r.stream.infoHash && !torrentsPlayHere) &&
          readiness.get(lastUsed.key)?.state !== "notReady",
      );
      if (luIdx > 1) {
        const copy = displayView.slice();
        const [lifted] = copy.splice(luIdx, 1);
        copy.splice(1, 0, lifted);
        displayView = copy;
      }
    }

    let markedLastUsed = false;
    return displayView.map(({ r, match }, n) => {
      const row = sourceRow(r);
      const key = streamKey(r);
      const ready = readiness.get(key);
      const note = ready && readinessNote(ready);
      const wrong = sourceFilters.wrongTitle(r);
      const eligible = !r.otherEpisode && !wrong;
      const isLastUsed = eligible && !markedLastUsed && !!lastUsed && key === lastUsed.key;
      if (isLastUsed) markedLastUsed = true;
      return {
        id: String(rank.get(r) ?? -1),
        label: n === 0 && match && !r.otherEpisode && !wrong && sourceFilters.sort === "best" ? `${row.title} · Best Match` : row.title,
        heading:
          n === sourceFilters.otherEpisodes ? tailHeading : n === sourceFilters.matched && n < sourceFilters.otherEpisodes ? "Other sources" : undefined,
        lastUsed: isLastUsed && key !== currentKey ? lastUsedText : undefined,
        detail: [note?.short, row.size, r.otherEpisode ? r.fileEpisode : null, wrong, row.detail].filter(Boolean).join(" · "),
        badge: r.quality.lowQualitySource ? { text: "CAM", tone: "bad" as const } : undefined,
        ready: ready?.state === "ready" ? "yes" : ready?.state === "notReady" ? "no" : undefined,
        note: note?.long,
        onInfo: (anchor: HTMLElement) => showSourceInfoRef.current(r, anchor),
        onMenu: tv ? (anchor: HTMLElement) => setSourceMenu({ r, anchor }) : undefined,
      };
    });
  }, [active, rankedStreams, sourceFilters.view, sourceFilters.matched, sourceFilters.otherEpisodes, sourceFilters.sort, sourceFilters.wrongTitle, readiness, tv, showSourceInfoRef, setSourceMenu, lastUsed, lastUsedText, currentKey]);

  const savedForVideo = useMemo(
    () => savedProgress?.find((p) => p.metaId === metaId && p.videoId === videoId),
    [savedProgress, metaId, videoId],
  );
  const downloadedWasLastUsed = useMemo(
    () => !!downloaded && !!savedDownload(savedForVideo, { metaId, videoId }, downloaded) && currentKey !== downloaded.url,
    [downloaded, savedForVideo, metaId, videoId, currentKey],
  );

  const sourceOptions = useMemo<OptionItem[]>(
    () =>
      downloaded
        ? [
            {
              id: DOWNLOADED,
              label: "Downloaded copy",
              lastUsed: downloadedWasLastUsed ? tr("player.sources.lastUsed") : undefined,
              detail: [downloaded.title, "On this device"].filter(Boolean).join(" · "),
              badge: { text: "Downloaded", tone: "good" },
            },
            ...sourceItems,
          ]
        : sourceItems,
    [downloaded, downloadedWasLastUsed, sourceItems, tr],
  );
  const currentSourceIndex = useMemo(() => rankedStreams.findIndex((r) => streamKey(r) === currentKey), [rankedStreams, currentKey]);
  const currentSource = downloaded && currentKey === downloaded.url ? DOWNLOADED : currentSourceIndex >= 0 ? String(currentSourceIndex) : undefined;
  const sourcesLoading = (streams.isLoading || staleRefetch) && !effectiveStreams;
  const sourcesEmpty = sourcesLoading
    ? "Finding sources…"
    : streams.isError
      ? "Couldn't load sources."
      : sourceFilters.total > 0
        ? "No sources match these filters."
        : hiddenSources > 0
          ? `All ${hiddenSources} sources are hidden by your filters in Settings → Sources.`
          : "No sources found.";

  const onSelectSource = useCallback(
    (id: string) => {
      if (id === currentSource) return;
      if (id === DOWNLOADED) return downloaded && playVideo(videoId, downloaded);
      const pick = rankedStreams[Number(id)];
      if (pick) playVideo(videoId, pick.stream);
    },
    [currentSource, downloaded, playVideo, videoId, rankedStreams],
  );

  return { sourceFilters, hiddenSources, sourceOptions, currentSource, sourcesEmpty, onSelectSource };
}

/** Mounted ONLY while a Desk sheet is open (or exiting), with 100% stable props so `memo(DeskPlayerSheets)` hits. */
const DeskPlayerSheetsHost = memo(function DeskPlayerSheetsHost({
  media,
  options,
  instant,
  onClose,
  rate,
  onRate,
  type,
  metaId,
  videoId,
  meta,
  settings,
  order,
  current,
  progressById,
  pickSeason,
  onSeason,
  sleepChoice,
  onSleepChoice,
  tracksStore,
  engine,
  castingAway,
  canPickSubtitle,
  audioSettingsOpen,
  onToggleAudioSettings,
  audioDelay,
  onAudioDelay,
  subSettingsOpen,
  onToggleSubSettings,
  subStyle,
  onSubStyleChange,
  subDelay,
  onSubDelay,
  stepLine,
  secondSubtitles,
  local,
  shuffling,
  onToggleShuffle,
  playVideo,
  pickEpisode,
  currentKey,
  savedProgress,
  tv,
  sourceInfoShow,
  showSourceInfoRef,
  setSourceMenu,
  flashNotice,
  canParty,
  profile,
  startHere,
  abLoop,
  onSetAbA,
  onSetAbB,
  onClearAbLoop,
  onSeekTo,
  onSeekChapter,
  onBookmarkAdded,
  chapters,
  segments,
  videoAdjust,
  onVideoAdjustChange,
  videoAdjustRemember,
  onVideoAdjustRememberChange,
}: {
  media: MediaLike | null;
  options: OptionsKind | null;
  instant: boolean;
  onClose: () => void;
  rate: number;
  onRate: (r: number) => void;
  type: ContentType;
  metaId: string;
  videoId: string;
  meta: Meta | undefined;
  settings: Settings | undefined;
  order: ReturnType<typeof useEpisodeOrders>["view"];
  current: Video | undefined;
  progressById: Map<string, Progress>;
  pickSeason: number | undefined;
  onSeason: (id: number) => void;
  sleepChoice: SleepChoice;
  onSleepChoice: (c: SleepChoice) => void;
  tracksStore: TracksStore;
  engine: "mpv" | "html" | "youtube" | null;
  castingAway: boolean;
  canPickSubtitle: boolean;
  audioSettingsOpen: boolean;
  onToggleAudioSettings: () => void;
  audioDelay: number;
  onAudioDelay: (seconds: number) => void;
  subSettingsOpen: boolean;
  onToggleSubSettings: () => void;
  subStyle: SubtitleStyle;
  onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number;
  onSubDelay: (seconds: number) => void;
  stepLine: (by: 1 | -1) => Promise<void>;
  secondSubtitles: boolean;
  local: boolean;
  shuffling: boolean;
  onToggleShuffle: () => void;
  playVideo: (id: string, s?: Stream, keepShuffle?: boolean) => void;
  pickEpisode: (id: string) => void;
  currentKey: string | undefined;
  savedProgress: readonly Progress[] | undefined;
  tv: boolean;
  sourceInfoShow: ReturnType<typeof useSourceInfo>["show"];
  showSourceInfoRef: React.MutableRefObject<(r: RankedStream, anchor: HTMLElement) => void>;
  setSourceMenu: React.Dispatch<React.SetStateAction<{ r: RankedStream; anchor: HTMLElement } | null>>;
  flashNotice: (text: string, ms: number) => void;
  canParty: boolean;
  profile: ReturnType<typeof useAccount>["profile"];
  startHere: () => void;
  abLoop: AbLoopState;
  onSetAbA: (time?: number) => void;
  onSetAbB: (time?: number) => void;
  onClearAbLoop: () => void;
  onSeekTo: (t: number) => void;
  onSeekChapter?: (t: number) => void;
  onBookmarkAdded: (bookmark: VideoBookmark) => void;
  chapters: readonly MpvChapter[];
  segments?: DeskPlayerSheetsProps["segments"];
  videoAdjust: VideoAdjust;
  onVideoAdjustChange: (next: VideoAdjust) => void;
  videoAdjustRemember: boolean;
  onVideoAdjustRememberChange: (remember: boolean) => void;
}) {
  const tracks = useSyncExternalStore(tracksStore.subscribe, tracksStore.getSnapshot);
  const { seasonGroups, shownSeason, shownEpisodes } = useEpisodePickerData(meta, order, current, pickSeason);
  const folderItems = useLocalFolderItems(local, meta);
  const sources = usePlayerSources({
    active: options === "sources",
    type,
    metaId,
    videoId,
    meta,
    settings,
    currentKey,
    savedProgress,
    media,
    tv,
    playVideo,
    sourceInfoShow,
    showSourceInfoRef,
    setSourceMenu,
  });

  const mpvDirect = engine === "mpv" && !castingAway;
  const audioOptions = tracks.audio.length ? tracks.audio : DEFAULT_AUDIO_OPTIONS;
  const subOptions = useMemo(
    () => (canPickSubtitle ? [...tracks.subtitles, PICK_SUBTITLE_OPTION] : tracks.subtitles),
    [canPickSubtitle, tracks.subtitles],
  );
  const onSelectSub = useCallback(
    (id: string) =>
      id === PICK_SUBTITLE
        ? void api.pickSubtitleFile().catch((e: unknown) => flashNotice(`Couldn't add the subtitle: ${errorMessage(e)}`, 4000))
        : void tracks.selectSubtitle(id),
    [flashNotice, tracks.selectSubtitle],
  );
  const onStepLine = useMemo(() => (mpvDirect ? (by: 1 | -1) => void stepLine(by) : undefined), [mpvDirect, stepLine]);
  const onSecondSubtitlesChange = useMemo(
    () => (mpvDirect ? (on: boolean) => setPrefs({ secondSubtitles: on }) : undefined),
    [mpvDirect],
  );
  const onSelectSecondSub = useMemo(
    () => (mpvDirect ? (id: string) => void tracks.selectSecond(id) : undefined),
    [mpvDirect, tracks.selectSecond],
  );
  const seasonOptions = useMemo(
    () => seasonGroups.map((g) => ({ id: g.id, label: g.label, count: g.videos.length })),
    [seasonGroups],
  );
  const onPlayEpisode = useCallback((id: string) => (local ? playVideo(id) : pickEpisode(id)), [local, playVideo, pickEpisode]);
  const partyPanel = useMemo(
    () =>
      canParty && profile ? (
        <DeskPartyPanelHost me={profile} onStart={local ? undefined : startHere} link={!tv} onClose={onClose} />
      ) : null,
    [canParty, profile, local, startHere, tv, onClose],
  );

  const sheetProps: DeskPlayerSheetsProps = {
    media,
    options,
    instant,
    onClose,
    speeds: SPEEDS,
    rate,
    onRate,
    speedLabel,
    type,
    sleepChoice,
    onSleepChoice,
    audioOptions,
    audioValue: tracks.audio.length ? tracks.audioId : "default",
    onSelectAudio: tracks.selectAudio,
    canAudioSettings: mpvDirect,
    audioSettingsOpen,
    onToggleAudioSettings,
    audioDelay,
    onAudioDelay,
    subOptions,
    subValue: tracks.subId,
    onSelectSub,
    subsLoading: tracks.subtitlesLoading,
    subSettingsOpen,
    onToggleSubSettings,
    subStyle,
    onSubStyleChange,
    subDelay,
    onSubDelay,
    onStepLine,
    secondSubtitles: mpvDirect && secondSubtitles,
    onSecondSubtitlesChange,
    secondSubValue: tracks.secondId,
    onSelectSecondSub,
    canPosition: engine === "mpv",
    local,
    meta,
    seasonGroups: seasonOptions,
    shownSeason,
    onSeason,
    episodes: shownEpisodes,
    numbers: order?.number,
    playing: videoId,
    progress: progressById,
    still: episodeStill,
    onPlayEpisode,
    folderItems,
    shuffling,
    onToggleShuffle,
    sourceFilters: sources.sourceFilters,
    hiddenSources: sources.hiddenSources,
    sourceOptions: sources.sourceOptions,
    currentSource: sources.currentSource,
    sourcesEmpty: sources.sourcesEmpty,
    onSelectSource: sources.onSelectSource,
    canParty,
    partyPanel,
    videoId,
    abLoop,
    onSetAbA,
    onSetAbB,
    onClearAbLoop,
    onSeekTo,
    onSeekChapter,
    onBookmarkAdded,
    chapters,
    segments,
    videoAdjust,
    onVideoAdjustChange,
    videoAdjustRemember,
    onVideoAdjustRememberChange,
  };

  return <DeskPlayerSheets {...sheetProps} />;
});

// --- Classic (non-desk) player chrome: only mounted when !deskPlayer ---

const ClassicPlayerChrome = memo(function ClassicPlayerChrome({
  sleepStore,
  volumeStore,
  type,
  title,
  heading,
  current,
  playingFormat,
  local,
  link,
  ytId,
  tv,
  pad,
  touch,
  form,
  compact,
  dock,
  zoomed,
  dockZoom,
  skipActive,
  pinned,
  fullscreen,
  showPin,
  showFill,
  crop,
  nextCrop,
  fill,
  ready,
  started,
  paused,
  spinner,
  stepping,
  fps,
  chromeVisible,
  options,
  phoneMore,
  onMoreOpenChange,
  onExit,
  onTogglePlay,
  seekStep,
  kicks,
  onSeekBack,
  onSeekForward,
  media,
  seekTrack,
  livePreview,
  segments,
  abLoop,
  onClearAbLoop,
  bookmarks,
  chaptersCount,
  pictureModified,
  statsOpen,
  onToggleStats,
  onOpenShortcuts,
  queuedNextTitle,
  onSeekTo,
  onScrubChange,
  timeDisplay,
  playRate,
  rate,
  onCycleClock,
  systemSound,
  volumeTop,
  airplay,
  chromecast,
  canMini,
  mini,
  onToggleMini,
  onTogglePin,
  onCycleCrop,
  touchLockAvailable,
  onTouchLock,
  onToggleFullscreen,
  canShoot,
  shotSaved,
  onScreenshot,
  onRevealScreenshot,
  canHandOff,
  otherPlayers,
  onHandOff,
  onCopyWatchLog,
  inParty,
  canParty,
  castingAway,
  partyMembers,
  partyBadge,
  next,
  onPlayNext,
  setOptions,
  openOptions,
  controlHover,
}: {
  sleepStore: SleepStore;
  volumeStore: VolumeStore;
  type: ContentType;
  title: string;
  heading: string;
  current?: Video;
  playingFormat?: string;
  local: boolean;
  link?: string;
  ytId?: string;
  tv: boolean;
  pad: ReturnType<typeof usePadGlyph>;
  touch: boolean;
  form: ReturnType<typeof useFormFactor>["form"];
  compact: boolean;
  dock: boolean;
  zoomed: boolean;
  dockZoom: number;
  skipActive: boolean;
  pinned: boolean;
  fullscreen: boolean;
  showPin: boolean;
  showFill: boolean;
  crop: ReturnType<typeof shownCropMode>;
  nextCrop: ReturnType<typeof nextCropMode>;
  fill: boolean;
  ready: boolean;
  started: boolean;
  paused: boolean;
  spinner: boolean;
  stepping: boolean;
  fps: number;
  chromeVisible: boolean;
  options: OptionsKind | null;
  phoneMore: boolean;
  onMoreOpenChange: (open: boolean) => void;
  onExit: () => void;
  onTogglePlay: () => void;
  seekStep: number;
  kicks: { back: number; forward: number };
  onSeekBack: () => void;
  onSeekForward: () => void;
  media: MediaLike | null;
  seekTrack: DeskPlayerChromeProps["seekTrack"];
  livePreview: DeskPlayerChromeProps["livePreview"];
  segments: DeskPlayerChromeProps["segments"];
  abLoop?: AbLoopState | null;
  onClearAbLoop?: () => void;
  bookmarks?: readonly VideoBookmark[] | null;
  chaptersCount?: number;
  pictureModified?: boolean;
  statsOpen?: boolean;
  onToggleStats?: () => void;
  onOpenShortcuts?: () => void;
  queuedNextTitle?: string;
  onSeekTo: (t: number) => void;
  onScrubChange: (active: boolean) => void;
  timeDisplay: DeskPlayerChromeProps["timeDisplay"];
  playRate: number;
  rate: number;
  onCycleClock: () => void;
  systemSound: boolean;
  volumeTop: number;
  airplay: DeskPlayerChromeProps["airplay"];
  chromecast: DeskPlayerChromeProps["chromecast"];
  canMini: boolean;
  mini: boolean;
  onToggleMini: () => void;
  onTogglePin: () => void;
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
  onCopyWatchLog: () => void;
  inParty: boolean;
  canParty: boolean;
  castingAway: boolean;
  partyMembers: number;
  partyBadge?: React.ReactNode;
  next?: Video;
  onPlayNext: () => void;
  setOptions: React.Dispatch<React.SetStateAction<OptionsKind | null>>;
  openOptions: (o: OptionsKind, from: Element) => void;
  controlHover: DeskPlayerChromeProps["controlHover"];
}) {
  const topBar = useRef<HTMLDivElement>(null);
  const actionRow = useRef<HTMLDivElement>(null);
  const moreItems = canShoot || canMini || canHandOff || phoneMore;
  const barFit = useBarFit(
    topBar,
    actionRow,
    Number(showPin) + Number(showFill),
    !tv && form !== "phone" && !compact && !dock,
    [heading, title, rate, partyMembers, next?.id, airplay.available, chromecast.available, showPin, showFill, fullscreen, canParty, ytId, link, local, moreItems, phoneMore].join("|"),
    !!watchLog || moreItems,
    !tv && !dock,
  );
  const more = barFit.more;
  const [volumeOpen, setVolumeOpen] = useState(false);
  const sliderFolded = !barFit.slider && !systemSound;
  useEffect(() => {
    if (!chromeVisible || !sliderFolded) setVolumeOpen(false);
  }, [chromeVisible, sliderFolded]);

  const dockMenu = useMemo(
    () =>
      dock
        ? {
            className: zoomed ? "scheme-dark menu-dock menu-dock-zoomed" : "scheme-dark menu-dock",
            style: zoomed ? ({ "--pz": dockZoom } as React.CSSProperties) : undefined,
            backdrop: <VideoBackdrop media={media} className="options-frost" crop cropSize={DOCK_CROP_SIZE} fade />,
          }
        : { className: "scheme-dark" },
    [dock, zoomed, dockZoom, media],
  );
  const openSleep = useCallback(() => setOptions("sleep"), [setOptions]);
  const closePanel = useCallback(() => setOptions(null), [setOptions]);

  const volumeControl = !systemSound && (
    <ClassicVolumeControl
      store={volumeStore}
      volumeTop={volumeTop}
      sliderFolded={sliderFolded}
      volumeOpen={volumeOpen}
      setVolumeOpen={setVolumeOpen}
      dock={dock}
      touch={touch}
    />
  );

  const tipSide = dock ? "top" : "bottom";
  const castControls = (
    <>
      {airplay.available && (
        <Tip content="AirPlay" side={tipSide}>
          <IconButton variant="player" onClick={airplay.pick} label="AirPlay" aria-pressed={airplay.casting}>
            <Tv size={22} />
          </IconButton>
        </Tip>
      )}
      {chromecast.available && (
        <PlayerMenuButton
          label="Cast to a TV"
          tipSide={tipSide}
          triggerClass={iconButtonClass("player")}
          pressed={!!chromecast.casting}
          icon={<Cast size={22} />}
          onOpenChange={onMoreOpenChange}
          sideOffset={dock ? 12 : 6}
          popupProps={dockMenu}
        >
          <CastMenuItems chromecast={chromecast} />
        </PlayerMenuButton>
      )}
    </>
  );

  const abLoopActive = isAbLoopActive(abLoop);
  const abLabel = abLoopStatusLabel(abLoop);
  const hasAbLoop = Boolean(abLabel);
  const bookmarksMeta = abLoopActive ? "A-B" : (bookmarks?.length ?? 0) > 0 ? `${bookmarks!.length}` : "B";
  const moreActiveDot = Boolean(pictureModified || statsOpen);
  const showPowerMore = !ytId || !!onToggleStats || !!onOpenShortcuts;

  const moreMenu = (more || dock || watchLog || moreItems || showPowerMore) && (
    <PlayerMenuButton
      label="More"
      tipSide={tipSide}
      triggerClass={iconButtonClass("player", "player-more")}
      triggerDataPanel="more"
      activeDot={moreActiveDot}
      icon={<More size={22} />}
      onOpenChange={onMoreOpenChange}
      sideOffset={dock ? 12 : 6}
      popupProps={dockMenu}
    >
      {!ytId && (
        <MenuItem onClick={() => setOptions("bookmarks")} meta={bookmarksMeta}>
          Bookmarks &amp; A-B Loop
        </MenuItem>
      )}
      {(chaptersCount ?? 0) > 0 && (
        <MenuItem onClick={() => setOptions("chapters")} meta={`${chaptersCount}`}>
          Chapters
        </MenuItem>
      )}
      {!ytId && (
        <MenuItem onClick={() => setOptions("picture")} meta={pictureModified ? "Adjusted" : undefined}>
          Picture Adjustments
        </MenuItem>
      )}
      {!ytId && <MenuSeparator />}
      {(more || dock) && showPin && (
        <MenuCheckItem checked={pinned} onCheckedChange={onTogglePin} meta={shortcutText("pinWindow")}>
          Pin window on top
        </MenuCheckItem>
      )}
      {(more || dock) && showFill && (
        <MenuCheckItem checked={crop !== "fit"} onCheckedChange={onCycleCrop} meta={shortcutText("fill")}>
          {`Crop: ${cropModeLabel(crop)}`}
        </MenuCheckItem>
      )}
      {(dock || phoneMore) && <SleepMoreMenuItem store={sleepStore} onOpen={openSleep} />}
      {phoneMore && canParty && !castingAway && (
        <MenuItem onClick={() => setOptions("party")} meta={inParty ? `${partyMembers}` : undefined}>
          Watch Party
        </MenuItem>
      )}
      {canMini && (
        <MenuCheckItem checked={mini} onCheckedChange={onToggleMini} meta={shortcutText("miniPlayer")}>
          Picture in Picture
        </MenuCheckItem>
      )}
      {canShoot && (
        <MenuItem onClick={onScreenshot} meta={shortcutText("screenshot")}>
          Save Screenshot
        </MenuItem>
      )}
      {canShoot && shotSaved && <MenuItem onClick={onRevealScreenshot}>Show Last Screenshot</MenuItem>}
      {canHandOff &&
        otherPlayers.map((p) => (
          <MenuItem key={p.id} onClick={() => onHandOff(p)}>
            {`Play in ${p.name}`}
          </MenuItem>
        ))}
      {(onToggleStats || onOpenShortcuts || watchLog) && <MenuSeparator />}
      {onToggleStats && (
        <MenuCheckItem checked={!!statsOpen} onCheckedChange={onToggleStats} meta="Shift+I">
          Playback Info
        </MenuCheckItem>
      )}
      {onOpenShortcuts && (
        <MenuItem onClick={onOpenShortcuts} meta="?">
          Keyboard Shortcuts
        </MenuItem>
      )}
      {watchLog && <MenuItem onClick={onCopyWatchLog}>Copy Watch Log</MenuItem>}
    </PlayerMenuButton>
  );

  const fullscreenButton = !tv && isDesktop && (
    <Tip content={fullscreen ? "Exit Full Screen" : "Full Screen"} shortcut={shortcutText("fullscreen")} side={dock ? "top" : "bottom"}>
      <IconButton variant="player" onClick={onToggleFullscreen} label="Fullscreen">
        {fullscreen ? <ExitFullscreen size={22} /> : <Fullscreen size={22} />}
      </IconButton>
    </Tip>
  );

  return (
    <>
      <div ref={topBar} className="player-top" data-tauri-drag-region={pinned ? undefined : true} {...controlHover}>
        <BackButton className="player-back" onClick={onExit} />
        <div className="player-heading" data-tauri-drag-region={pinned ? undefined : true}>
          {!dock && (
            <>
              <span className="player-heading-title">{heading}</span>
              {current && <span className="player-heading-show">{title}</span>}
              {playingFormat && <span className="player-heading-format">{playingFormat}</span>}
            </>
          )}
        </div>
        <div className="player-top-end">
          <div className="player-top-actions">
            {partyBadge}
            {!dock && volumeControl}
            {!dock && castControls}
            {showPin && !more && !dock && (
              <Tip content={pinned ? "Unpin window" : "Pin window on top"} shortcut={shortcutText("pinWindow")} side="bottom">
                <IconButton variant="player" onClick={onTogglePin} label="Pin window" aria-pressed={pinned}>
                  {pinned ? <Pinned size={22} /> : <Pin size={22} />}
                </IconButton>
              </Tip>
            )}
            {showFill && !more && !dock && (
              <Tip content={`${cropModeLabel(crop)} (next: ${cropModeLabel(nextCrop)})`} shortcut={shortcutText("fill")} side="bottom">
                <IconButton variant="player" onClick={onCycleCrop} label={`Crop: ${cropModeLabel(crop)}`} data-crop={crop}>
                  {crop === "fit" ? <CropFit size={22} /> : crop === "bars" ? <CropBars size={22} /> : <CropFill size={22} />}
                </IconButton>
              </Tip>
            )}
            {!dock && moreMenu}
            {!dock && fullscreenButton}
            {touchLockAvailable && (
              <Tip content="Lock screen" side="bottom">
                <IconButton variant="player" onClick={onTouchLock} label="Lock screen">
                  <Lock size={22} />
                </IconButton>
              </Tip>
            )}
            {!tv && !isDesktop && (
              <IconButton
                variant="player"
                onClick={onCycleCrop}
                label={`Crop: ${cropModeLabel(crop)}`}
                data-crop={crop}
                title={`${cropModeLabel(crop)} (next: ${cropModeLabel(nextCrop)})`}
              >
                {fill ? <ExitFullscreen size={22} /> : <Fullscreen size={22} />}
              </IconButton>
            )}
          </div>
          {!fullscreen && !tv && <WindowControls pinned={pinned} />}
        </div>
      </div>

      {ready && started && dock && (
        <div className="player-center">
          <SkipTransport
            direction="back"
            seconds={seekStep}
            kick={kicks.back}
            onSkip={onSeekBack}
            label={`Back ${seekStep} seconds`}
            title={`Back ${seekStep}s`}
            shortcut={shortcutText("seekBack")}
          />
          <span className="player-center-gap">{spinner && <Spinner className="player-spinner" size="52px" label="Buffering" />}</span>
          <SkipTransport
            direction="forward"
            seconds={seekStep}
            kick={kicks.forward}
            onSkip={onSeekForward}
            label={`Forward ${seekStep} seconds`}
            title={`Forward ${seekStep}s`}
            shortcut={shortcutText("seekForward")}
          />
        </div>
      )}
      {ready && started && !dock && (
        <div className="player-center">
          <SkipTransport
            direction="back"
            seconds={seekStep}
            kick={kicks.back}
            onSkip={onSeekBack}
            label={`Back ${seekStep} seconds`}
            title={`Back ${seekStep}s`}
            shortcut={shortcutText("seekBack")}
            {...controlHover}
          />
          <Tip content={paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top" sideOffset={10}>
            <IconButton
              variant="transport"
              className="player-transport-main"
              onClick={onTogglePlay}
              label={paused ? "Play" : "Pause"}
              {...controlHover}
            >
              {spinner ? (
                <Spinner className="player-spinner" size="52px" label="Buffering" />
              ) : (
                <SwapIcon state={paused ? "play" : "pause"}>
                  {paused ? (
                    <Play className="player-play-glyph" size="64px" fill="currentColor" strokeWidth={0} />
                  ) : (
                    <Pause size="64px" fill="currentColor" strokeWidth={0} />
                  )}
                </SwapIcon>
              )}
            </IconButton>
          </Tip>
          <SkipTransport
            direction="forward"
            seconds={seekStep}
            kick={kicks.forward}
            onSkip={onSeekForward}
            label={`Forward ${seekStep} seconds`}
            title={`Forward ${seekStep}s`}
            shortcut={shortcutText("seekForward")}
            {...controlHover}
          />
        </div>
      )}

      {stepping && <FrameLabel media={media} fps={fps} />}

      <div className="player-bottom" {...controlHover}>
        {dock && (
          <div className="player-title">
            {current && <span className="player-title-episode">{heading}</span>}
            <span className="player-title-name">{current ? title : heading}</span>
          </div>
        )}
        <div className="player-timeline" inert={!started || undefined}>
          <Scrubber
            media={media}
            previews={seekTrack}
            livePreview={livePreview}
            span={segments?.intro}
            segments={segments}
            abLoop={abLoop}
            bookmarks={bookmarks}
            active={chromeVisible && (!options || dock)}
            onSeek={onSeekTo}
            onScrubChange={onScrubChange}
          />
          {hasAbLoop && (
            <div className="dk-pl-loop-pill tabular" role="status" data-active={abLoopActive || undefined} aria-label={`Loop ${abLabel}`}>
              <button type="button" className="dk-pl-loop-pill-main" onClick={() => setOptions("bookmarks")} aria-label={`Loop ${abLabel}, open loop and bookmarks`}>
                <IconLoop size={13} />
                <span>{`Loop ${abLabel}`}</span>
              </button>
              {onClearAbLoop && (
                <>
                  <span className="dk-pl-loop-pill-sep" aria-hidden>·</span>
                  <button type="button" className="dk-pl-loop-pill-clear" onClick={onClearAbLoop} aria-label="Clear A-B loop">
                    Clear
                  </button>
                </>
              )}
            </div>
          )}
          <SleepTimelineBadge store={sleepStore} />
          <PlayerClock
            media={media}
            display={timeDisplay}
            rate={inParty ? 1 : playRate}
            onCycle={onCycleClock}
            fps={stepping ? fps : null}
            active={chromeVisible && (!options || dock)}
          />
        </div>
        {dock ? (
          <div ref={actionRow} className="player-dock">
            <div className="player-dock-group">
              <Tip content={paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top">
                <IconButton variant="player" onClick={onTogglePlay} label={paused ? "Play" : "Pause"}>
                  <SwapIcon state={paused ? "play" : "pause"}>
                    {paused ? <Play size={24} fill="currentColor" strokeWidth={0} /> : <Pause size={24} fill="currentColor" strokeWidth={0} />}
                  </SwapIcon>
                </IconButton>
              </Tip>
              {volumeControl}
            </div>
            <div className="player-dock-group">
              {(next || queuedNextTitle) && (
                <Tip content={queuedNextTitle ? `Up Next: ${queuedNextTitle}` : local ? "Next video" : "Next episode"} shortcut={shortcutText("nextEpisode")} side="top">
                  <IconButton variant="player" onClick={onPlayNext} label={queuedNextTitle ? "Play Next" : local ? "Next video" : "Next Episode"}>
                    <SkipForward size={22} fill="currentColor" />
                  </IconButton>
                </Tip>
              )}
              {type === "series" && (
                <DockPanelButton
                  panel="episodes"
                  open={options}
                  label={local ? "In this folder" : "Episodes"}
                  title={local ? "In this folder" : "Episodes"}
                  shortcut={shortcutText("episodes")}
                  onOpen={() => setOptions("episodes")}
                  onClose={closePanel}
                >
                  <Episodes size={22} />
                </DockPanelButton>
              )}
              {!ytId && (
                <DockPanelButton
                  panel="tracks"
                  open={options}
                  label="Subtitles & Audio"
                  title="Subtitles & audio"
                  shortcut={shortcutText("tracks")}
                  onOpen={(el) => openOptions("tracks", el)}
                  onClose={closePanel}
                >
                  <Captions size={22} />
                </DockPanelButton>
              )}
              {!inParty && (
                <DockPanelButton
                  panel="speed"
                  open={options}
                  label={`Speed (${rate}x)`}
                  title={`Speed (${rate}x)`}
                  shortcut={shortcutText("speed")}
                  onOpen={(el) => openOptions("speed", el)}
                  onClose={closePanel}
                >
                  <Speed size={22} />
                </DockPanelButton>
              )}
              {!link && !local && (
                <DockPanelButton
                  panel="sources"
                  open={options}
                  label="Sources"
                  title="Sources"
                  shortcut={shortcutText("sources")}
                  onOpen={() => setOptions("sources")}
                  onClose={closePanel}
                >
                  <Sources size={22} />
                </DockPanelButton>
              )}
              {canParty && !castingAway && (
                <DockPanelButton
                  panel="party"
                  open={options}
                  label={inParty ? `Watch Party (${partyMembers})` : "Watch Party"}
                  title={inParty ? `Watch Party (${partyMembers})` : "Watch Party"}
                  onOpen={() => setOptions("party")}
                  onClose={closePanel}
                >
                  <WatchParty size={22} />
                </DockPanelButton>
              )}
              {castControls}
              {moreMenu}
              {fullscreenButton}
            </div>
          </div>
        ) : (
          <div ref={actionRow} className="player-actions" data-labels={barFit.labels}>
            {!inParty && (
              <ActionButton icon={<Speed size={22} />} label={`Speed (${rate}x)`} glyph={pad("speed")} onClick={(el) => openOptions("speed", el)} />
            )}
            {!phoneMore && <ActionButton icon={<Moon size={22} />} label="Sleep Timer" onClick={() => setOptions("sleep")} />}
            {type === "series" && (
              <ActionButton
                icon={<Episodes size={22} />}
                label={local ? "In this folder" : "Episodes"}
                glyph={pad("episodes")}
                onClick={() => setOptions("episodes")}
              />
            )}
            {!ytId && <ActionButton icon={<Captions size={22} />} label="Subtitles & Audio" glyph={pad("tracks")} onClick={(el) => openOptions("tracks", el)} />}
            {!link && !local && <ActionButton icon={<Sources size={22} />} label="Sources" glyph={pad("sources")} onClick={() => setOptions("sources")} />}
            {!phoneMore && canParty && !castingAway && (
              <ActionButton
                icon={<WatchParty size={22} />}
                label={inParty ? `Watch Party (${partyMembers})` : "Watch Party"}
                onClick={() => setOptions("party")}
              />
            )}
            {(next || queuedNextTitle) && (
              <ActionButton
                icon={<SkipForward size={22} fill="currentColor" />}
                label={queuedNextTitle ? "Play Next" : local ? "Next video" : "Next Episode"}
                glyph={skipActive ? null : pad("skipOrNext", "nextEpisode")}
                onClick={onPlayNext}
              />
            )}
          </div>
        )}
      </div>
    </>
  );
});

// --- Gated classic OptionsOverlays (zero allocations when closed) ---

function ClassicSpeedOverlay({
  open,
  dock,
  media,
  rate,
  setRate,
  canPin,
  pinned,
  pinner,
  togglePin,
  onClose,
}: {
  open: boolean;
  dock: boolean;
  media: MediaLike | null;
  rate: number;
  setRate: (r: number) => void;
  canPin: boolean;
  pinned: boolean;
  pinner: ReturnType<typeof createWindowPin>;
  togglePin: () => void;
  onClose: () => void;
}) {
  return (
    <OptionsOverlay
      open={open}
      dockedTo={dock ? "speed" : undefined}
      onClose={onClose}
      media={media}
      columns={[
        {
          title: "Playback Speed",
          value: String(rate),
          options: SPEED_OPTIONS,
          onSelect: (id: string) => {
            setRate(Number(id));
            if (!dock) onClose();
          },
          ...(dock
            ? {
                header: <span className="options-value tabular">{speedLabel(rate)}</span>,
                content: <SpeedLine speeds={SPEEDS} value={rate} onChange={setRate} label={speedLabel} />,
              }
            : {}),
        },
        ...(canPin && !dock
          ? [
              {
                title: "Window",
                value: pinned ? "pinned" : "normal",
                options: WINDOW_OPTIONS,
                onSelect: (id: string) => {
                  if ((id === "pinned") !== pinner.pinned) togglePin();
                },
              },
            ]
          : []),
      ]}
    />
  );
}

function ClassicSleepOverlay({
  open,
  dock,
  media,
  type,
  choice,
  onSelect,
  onClose,
}: {
  open: boolean;
  dock: boolean;
  media: MediaLike | null;
  type: ContentType;
  choice: SleepChoice;
  onSelect: (c: SleepChoice) => void;
  onClose: () => void;
}) {
  return (
    <OptionsOverlay
      open={open}
      dockedTo={dock ? "more" : undefined}
      onClose={onClose}
      media={media}
      columns={[
        {
          title: "Sleep Timer",
          value: choice,
          options: type !== "series" ? SLEEP_OPTIONS_VIDEO : SLEEP_CHOICES,
          onSelect: (id: string) => {
            onSelect(id as SleepChoice);
            onClose();
          },
        },
      ]}
    />
  );
}

function ClassicTracksOverlay({
  open,
  dock,
  form,
  media,
  engine,
  castingAway,
  canPickSubtitle,
  tracksStore,
  audioSettingsOpen,
  setAudioSettingsOpen,
  audioDelay,
  changeAudioDelay,
  subSettingsOpen,
  setSubSettingsOpen,
  subStyle,
  onSubStyleChange,
  subDelay,
  changeSubDelay,
  stepLine,
  secondSubtitles,
  flashNotice,
  onClose,
}: {
  open: boolean;
  dock: boolean;
  form: ReturnType<typeof useFormFactor>["form"];
  media: MediaLike | null;
  engine: "mpv" | "html" | "youtube" | null;
  castingAway: boolean;
  canPickSubtitle: boolean;
  tracksStore: TracksStore;
  audioSettingsOpen: boolean;
  setAudioSettingsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  audioDelay: number;
  changeAudioDelay: (seconds: number) => void;
  subSettingsOpen: boolean;
  setSubSettingsOpen: React.Dispatch<React.SetStateAction<boolean>>;
  subStyle: SubtitleStyle;
  onSubStyleChange: (patch: Partial<SubtitleStyle>) => void;
  subDelay: number;
  changeSubDelay: (delay: number) => void;
  stepLine: (by: 1 | -1) => Promise<void>;
  secondSubtitles: boolean;
  flashNotice: (text: string, ms: number) => void;
  onClose: () => void;
}) {
  const tracks = useSyncExternalStore(tracksStore.subscribe, tracksStore.getSnapshot);
  const subOptions = useMemo(
    () => (canPickSubtitle ? [...tracks.subtitles, PICK_SUBTITLE_OPTION] : tracks.subtitles),
    [canPickSubtitle, tracks.subtitles],
  );
  return (
    <OptionsOverlay
      open={open}
      dockedTo={dock ? "tracks" : undefined}
      live={form !== "phone" && (audioSettingsOpen || subSettingsOpen)}
      onClose={onClose}
      foreground={subSettingsOpen ? <SubtitlePreview style={subStyle} media={media} /> : undefined}
      media={media}
      columns={[
        {
          title: "Audio",
          size: audioSettingsOpen ? "medium" : "narrow",
          header:
            engine === "mpv" && !castingAway ? (
              dock ? (
                <Segmented
                  label="Audio view"
                  value={audioSettingsOpen ? 1 : 0}
                  onChange={(v) => setAudioSettingsOpen(v === 1)}
                  options={[
                    { id: 0, label: "Tracks" },
                    { id: 1, label: "Sound" },
                  ]}
                />
              ) : (
                <Tip content="Audio settings" side="top">
                  <IconButton variant="panel" aria-pressed={audioSettingsOpen} label="Audio settings" onClick={() => setAudioSettingsOpen((v) => !v)}>
                    <Cog size={19} strokeWidth={2.1} />
                  </IconButton>
                </Tip>
              )
            ) : undefined,
          content: audioSettingsOpen ? <AudioSettings delay={audioDelay} onDelay={changeAudioDelay} /> : undefined,
          value: tracks.audio.length ? tracks.audioId : "default",
          options: tracks.audio.length ? tracks.audio : DEFAULT_AUDIO_OPTIONS,
          onSelect: tracks.selectAudio,
        },
        {
          title: "Subtitles",
          size: subSettingsOpen ? "medium" : "narrow",
          header: dock ? (
            <Segmented
              label="Subtitles view"
              value={subSettingsOpen ? 1 : 0}
              onChange={(v) => setSubSettingsOpen(v === 1)}
              options={[
                { id: 0, label: "Tracks" },
                { id: 1, label: "Style" },
              ]}
            />
          ) : (
            <Tip content="Subtitle settings" side="top">
              <IconButton variant="panel" aria-pressed={subSettingsOpen} label="Subtitle settings" onClick={() => setSubSettingsOpen((v) => !v)}>
                <Cog size={19} strokeWidth={2.1} />
              </IconButton>
            </Tip>
          ),
          content: subSettingsOpen ? (
            <SubtitleSettings
              style={subStyle}
              onChange={onSubStyleChange}
              delay={subDelay}
              onDelay={changeSubDelay}
              onStepLine={engine === "mpv" && !castingAway ? (by) => void stepLine(by) : undefined}
              second={engine === "mpv" && !castingAway ? { on: secondSubtitles, onChange: (on) => setPrefs({ secondSubtitles: on }) } : undefined}
              canPosition={engine === "mpv"}
              look={dock ? "studio" : "rows"}
            />
          ) : undefined,
          value: tracks.subId,
          options: subOptions,
          onSelect: (id) =>
            id === PICK_SUBTITLE
              ? void api.pickSubtitleFile().catch((e: unknown) => flashNotice(`Couldn't add the subtitle: ${errorMessage(e)}`, 4000))
              : void tracks.selectSubtitle(id),
          empty: tracks.subtitlesLoading ? "Loading…" : undefined,
        },
        ...(engine === "mpv" && secondSubtitles && !castingAway
          ? [
              {
                title: "Second Subtitles",
                size: "narrow" as const,
                value: tracks.secondId,
                options: tracks.subtitles,
                onSelect: (id: string) => void tracks.selectSecond(id),
                empty: tracks.subtitlesLoading ? "Loading…" : undefined,
              },
            ]
          : []),
      ]}
    />
  );
}

function ClassicPartyOverlay({
  open,
  beside = false,
  dockedTo,
  media,
  tv,
  profile,
  local,
  startHere,
  onClose,
}: {
  open: boolean;
  beside?: boolean;
  dockedTo?: string;
  media: MediaLike | null;
  tv: boolean;
  profile: NonNullable<ReturnType<typeof useAccount>["profile"]>;
  local: boolean;
  startHere: () => void;
  onClose: () => void;
}) {
  const party = useParty();
  const columns: OptionColumn[] = party
    ? [
        {
          title: "Watch Party",
          size: "medium" as const,
          options: EMPTY_OPTIONS,
          onSelect: NOOP,
          content: <PartyRoomPane party={party} onGo={onClose} autoFocus />,
        },
        {
          title: "Settings",
          size: "medium" as const,
          options: EMPTY_OPTIONS,
          onSelect: NOOP,
          content: <PartySettingsPane party={party} link={tv ? undefined : <LinkForm me={profile} onDone={onClose} />} />,
        },
      ]
    : [
        {
          title: "Watch Party",
          titleHidden: true,
          size: "medium" as const,
          options: EMPTY_OPTIONS,
          onSelect: NOOP,
          content: (
            <PartyStart
              me={profile}
              onStart={local ? undefined : startHere}
              link={tv ? undefined : <LinkForm me={profile} onDone={onClose} />}
            />
          ),
        },
      ];
  return <OptionsOverlay open={open} beside={beside} dockedTo={dockedTo} onClose={onClose} media={media} columns={columns} />;
}

function ClassicEpisodesOverlay({
  open,
  dock,
  media,
  type,
  local,
  meta,
  order,
  current,
  videoId,
  progressById,
  pickSeason,
  setPickSeason,
  shuffling,
  toggleShuffle,
  playVideo,
  pickEpisode,
  onClose,
}: {
  open: boolean;
  dock: boolean;
  media: MediaLike | null;
  type: ContentType;
  local: boolean;
  meta: Meta | undefined;
  order: ReturnType<typeof useEpisodeOrders>["view"];
  current: Video | undefined;
  videoId: string;
  progressById: Map<string, Progress>;
  pickSeason: number | undefined;
  setPickSeason: (id: number) => void;
  shuffling: boolean;
  toggleShuffle: () => void;
  playVideo: (id: string, s?: Stream, keepShuffle?: boolean) => void;
  pickEpisode: (id: string) => void;
  onClose: () => void;
}) {
  const { seasonGroups, shownSeason, shownEpisodes } = useEpisodePickerData(meta, order, current, pickSeason);
  const folderItems = useLocalFolderItems(local, meta);
  const [episodeLayout, setEpisodeLayout] = useEpisodeLayout();

  const episodeItems = useMemo<OptionItem[]>(
    () =>
      shownEpisodes.map((v) => {
        const p = progressById.get(v.id);
        const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
        return {
          id: v.id,
          label: `${order?.number.get(v.id) ?? v.episode}. ${v.title}`,
          detail: released && inProgress && p ? formatRemaining(p.position, p.duration) : airLabel(v),
          thumbnail: stillFor(v.id) ?? v.thumbnail ?? "",
          unwatched: !watched,
          progress: watched ? undefined : fraction,
          badge: watched ? { text: "Watched" } : undefined,
          disabled: !openable,
        };
      }),
    [shownEpisodes, order, progressById],
  );

  const shuffleButton = type === "series" && !local && (
    <IconButton
      variant="panel"
      aria-pressed={shuffling}
      label="Shuffle"
      title={shuffling ? "Shuffle is on: episodes in random order. Your progress is left as it is" : "Shuffle episodes"}
      onClick={toggleShuffle}
    >
      <Shuffle size={19} strokeWidth={2.1} />
    </IconButton>
  );
  const layoutSwitch = (
    <Segmented
      label="Episode layout"
      value={episodeLayout === "list" ? "list" : "row"}
      onChange={setEpisodeLayout}
      options={[
        { id: "row", label: "Row", icon: <LayoutRow size={18} /> },
        { id: "list", label: "List", icon: <LayoutList size={18} /> },
      ]}
    />
  );

  return (
    <OptionsOverlay
      open={open}
      dockedTo={dock ? "episodes" : undefined}
      onClose={onClose}
      media={media}
      columns={
        local
          ? [
              {
                title: "In this folder",
                size: "wide",
                value: videoId,
                options: folderItems,
                onSelect: (id) => {
                  if (id === videoId) return;
                  onClose();
                  playVideo(id);
                },
              },
            ]
          : dock && meta
            ? [
                {
                  title: "Episodes",
                  size: "wide",
                  titleHidden: true,
                  options: EMPTY_OPTIONS,
                  onSelect: NOOP,
                  content: (
                    <EpisodeMenu
                      meta={meta}
                      seasons={seasonGroups.map((g) => ({ id: g.id, label: g.label }))}
                      season={shownSeason}
                      onSeason={setPickSeason}
                      episodes={shownEpisodes}
                      numbers={order?.number}
                      playing={videoId}
                      progress={progressById}
                      still={episodeStill}
                      header={shuffleButton}
                      onPlay={(id) => {
                        onClose();
                        pickEpisode(id);
                      }}
                    />
                  ),
                },
              ]
            : episodeLayout === "list" || !meta
              ? [
                  {
                    title: "Seasons",
                    value: String(shownSeason),
                    options: seasonGroups.map((g) => ({ id: String(g.id), label: g.label })),
                    onSelect: (id) => setPickSeason(Number(id)),
                  },
                  {
                    title: "Episodes",
                    size: "wide",
                    header: meta && (
                      <>
                        {layoutSwitch}
                        {shuffleButton}
                      </>
                    ),
                    value: videoId,
                    options: episodeItems,
                    onSelect: (id) => id !== videoId && pickEpisode(id),
                  },
                ]
              : [
                  {
                    title: "Episodes",
                    size: "full",
                    titleHidden: true,
                    header: (
                      <div className="episode-rail-head">
                        <Dropdown
                          label="Season"
                          size="large"
                          value={String(shownSeason)}
                          onChange={(id) => setPickSeason(Number(id))}
                          options={seasonGroups.map((g) => ({ value: String(g.id), label: g.label }))}
                        />
                        {layoutSwitch}
                        {shuffleButton}
                      </div>
                    ),
                    options: EMPTY_OPTIONS,
                    onSelect: NOOP,
                    content: (
                      <EpisodeRail
                        meta={meta}
                        episodes={shownEpisodes}
                        numbers={order?.number}
                        playing={videoId}
                        progress={progressById}
                        still={episodeStill}
                        onPlay={(id) => {
                          onClose();
                          pickEpisode(id);
                        }}
                      />
                    ),
                  },
                ]
      }
    />
  );
}

function ClassicSourcesOverlay({
  open,
  dock,
  media,
  type,
  metaId,
  videoId,
  meta,
  settings,
  currentKey,
  savedProgress,
  tv,
  playVideo,
  sourceInfoShow,
  showSourceInfoRef,
  setSourceMenu,
  onClose,
}: {
  open: boolean;
  dock: boolean;
  media: MediaLike | null;
  type: ContentType;
  metaId: string;
  videoId: string;
  meta: Meta | undefined;
  settings: Settings | undefined;
  currentKey: string | undefined;
  savedProgress: readonly Progress[] | undefined;
  tv: boolean;
  playVideo: (id: string, s?: Stream, keepShuffle?: boolean) => void;
  sourceInfoShow: ReturnType<typeof useSourceInfo>["show"];
  showSourceInfoRef: React.MutableRefObject<(r: RankedStream, anchor: HTMLElement) => void>;
  setSourceMenu: React.Dispatch<React.SetStateAction<{ r: RankedStream; anchor: HTMLElement } | null>>;
  onClose: () => void;
}) {
  const sources = usePlayerSources({
    active: open,
    type,
    metaId,
    videoId,
    meta,
    settings,
    currentKey,
    savedProgress,
    media,
    tv,
    playVideo,
    sourceInfoShow,
    showSourceInfoRef,
    setSourceMenu,
  });
  return (
    <OptionsOverlay
      open={open}
      dockedTo={dock ? "sources" : undefined}
      onClose={onClose}
      media={media}
      columns={[
        {
          title: "Sources",
          size: "wide",
          header: (
            <div className="source-controls">
              <SourceFilterBar
                f={sources.sourceFilters}
                tv={tv}
                note={sources.hiddenSources > 0 ? `${sources.hiddenSources} more hidden by Settings → Sources` : undefined}
              />
            </div>
          ),
          value: sources.currentSource,
          options: sources.sourceOptions,
          empty: sources.sourcesEmpty,
          onSelect: sources.onSelectSource,
        },
      ]}
    />
  );
}

function ClassicPowerToolOverlay({
  open,
  kind,
  dock,
  media,
  videoId,
  abLoop,
  onSetAbA,
  onSetAbB,
  onClearAbLoop,
  onSeekTo,
  onSeekChapter,
  onBookmarkAdded,
  chapters,
  segments,
  videoAdjust,
  onVideoAdjustChange,
  videoAdjustRemember,
  onVideoAdjustRememberChange,
  onClose,
}: {
  open: boolean;
  kind: "bookmarks" | "chapters" | "picture" | null;
  dock: boolean;
  media: MediaLike | null;
  videoId: string;
  abLoop: AbLoopState;
  onSetAbA: (time?: number) => void;
  onSetAbB: (time?: number) => void;
  onClearAbLoop: () => void;
  onSeekTo: (t: number) => void;
  onSeekChapter?: (t: number) => void;
  onBookmarkAdded: (bm: VideoBookmark) => void;
  chapters: readonly MpvChapter[];
  segments?: DeskPlayerSheetsProps["segments"];
  videoAdjust: VideoAdjust;
  onVideoAdjustChange: (next: VideoAdjust) => void;
  videoAdjustRemember: boolean;
  onVideoAdjustRememberChange: (remember: boolean) => void;
  onClose: () => void;
}) {
  const [kept, setKept] = useState<"bookmarks" | "chapters" | "picture" | null>(kind);
  if (kind && kept !== kind) setKept(kind);
  const shown = kind ?? kept;
  const [pickedChapter, setPickedChapter] = useState<{ id: string; time: number } | null>(null);
  const seekingOwnChapterRef = useRef(false);
  const duration = useMediaTime(media, (t) => (Number.isFinite(t.duration) && t.duration > 0 ? Math.floor(t.duration) : 0));
  const chapterItems = useMemo(() => buildChapterList(chapters, duration, segments), [chapters, duration, segments]);
  const chapterOptions = useMemo<OptionItem[]>(
    () => chapterItems.map((ch) => ({ id: ch.id, label: ch.title, detail: formatChapterDetail(ch) })),
    [chapterItems],
  );
  const currentTime = useMediaTime(media, (t) => (shown === "bookmarks" ? Math.floor(t.current) : 0));
  const activeChapterId = useMediaTime(media, (t) => (shown === "chapters" ? resolveActiveChapterId(chapterItems, t.current, pickedChapter) : undefined));
  const getCurrentTime = useCallback(() => media?.currentTime ?? 0, [media]);

  useEffect(() => {
    if (!open || shown !== "chapters") setPickedChapter(null);
  }, [open, shown]);

  useEffect(() => {
    if (!media || shown !== "chapters") return;
    const onSeeking = () => {
      if (!seekingOwnChapterRef.current) setPickedChapter(null);
    };
    media.addEventListener("seeking", onSeeking);
    return () => media.removeEventListener("seeking", onSeeking);
  }, [media, shown]);

  const onSelectChapter = useCallback(
    (id: string) => {
      const ch = chapterItems.find((item) => item.id === id);
      if (!ch) return;
      setPickedChapter({ id: ch.id, time: ch.time });
      seekingOwnChapterRef.current = true;
      try {
        (onSeekChapter ?? onSeekTo)(ch.time);
      } finally {
        seekingOwnChapterRef.current = false;
      }
    },
    [chapterItems, onSeekChapter, onSeekTo],
  );

  if (!shown) return null;

  const column: OptionColumn =
    shown === "bookmarks"
      ? {
          title: "Loop & Bookmarks",
          titleHidden: true,
          size: "medium",
          options: EMPTY_OPTIONS,
          onSelect: NOOP,
          content: (
            <BookmarksPopover
              className="dk-pl-bm-popover"
              videoId={videoId}
              currentTime={currentTime}
              getCurrentTime={getCurrentTime}
              duration={duration}
              abLoop={abLoop}
              onSetA={onSetAbA}
              onSetB={onSetAbB}
              onClearLoop={onClearAbLoop}
              onSeek={onSeekTo}
              onBookmarkAdded={onBookmarkAdded}
            />
          ),
        }
      : shown === "chapters"
        ? {
            title: "Chapters",
            size: "medium",
            options: chapterOptions,
            value: activeChapterId,
            empty: "No chapters available.",
            onSelect: onSelectChapter,
          }
        : {
            title: "Picture Adjustments",
            size: "medium",
            options: EMPTY_OPTIONS,
            onSelect: NOOP,
            content: (
              <VideoAdjustSettings
                value={videoAdjust}
                onChange={onVideoAdjustChange}
                remember={videoAdjustRemember}
                onRememberChange={onVideoAdjustRememberChange}
              />
            ),
          };

  return <OptionsOverlay open={open} dockedTo={dock ? "more" : undefined} live={shown === "picture"} onClose={onClose} media={media} columns={[column]} />;
}

// --- Party-isolated hosts for PauseScreen, RatingPrompt, and YouTube framed view ---

interface PauseScreenHostProps {
  meta: Meta | undefined;
  videoId: string;
  media: MediaLike | null;
  unwatched: boolean;
  onSelectPerson: (person: { tmdbId?: number | null; name: string }) => void;
  inParty: boolean;
  engine: "mpv" | "html" | "youtube" | null;
  playing: boolean;
  paused: boolean;
  ended: boolean;
  buffering: boolean;
  controls: boolean;
  layer: boolean;
  nextUp: boolean;
  hasNotice: boolean;
  casting: boolean;
  stepping: boolean;
}

const PauseScreenWithParty = memo(function PauseScreenWithParty(p: Omit<PauseScreenHostProps, "inParty">) {
  const party = useParty();
  const partyNotice = !!party && (party.notes.length > 0 || party.knockers.length > 0 || !!partyHoldText(party, p.videoId));
  const state = useMemo(
    () => ({
      engine: p.engine,
      playing: p.playing,
      paused: p.paused,
      ended: p.ended,
      buffering: p.buffering,
      controls: p.controls,
      layer: p.layer,
      nextUp: p.nextUp,
      notice: p.hasNotice || partyNotice,
      casting: p.casting,
      stepping: p.stepping,
    }),
    [p.engine, p.playing, p.paused, p.ended, p.buffering, p.controls, p.layer, p.nextUp, p.hasNotice, partyNotice, p.casting, p.stepping],
  );
  return <PlayerPauseScreen meta={p.meta} videoId={p.videoId} media={p.media} unwatched={p.unwatched} onSelectPerson={p.onSelectPerson} state={state} />;
});

const PauseScreenHost = memo(function PauseScreenHost({ inParty, ...p }: PauseScreenHostProps) {
  const state = useMemo(
    () => ({
      engine: p.engine,
      playing: p.playing,
      paused: p.paused,
      ended: p.ended,
      buffering: p.buffering,
      controls: p.controls,
      layer: p.layer,
      nextUp: p.nextUp,
      notice: p.hasNotice,
      casting: p.casting,
      stepping: p.stepping,
    }),
    [p.engine, p.playing, p.paused, p.ended, p.buffering, p.controls, p.layer, p.nextUp, p.hasNotice, p.casting, p.stepping],
  );
  if (inParty) return <PauseScreenWithParty {...p} />;
  return <PlayerPauseScreen meta={p.meta} videoId={p.videoId} media={p.media} unwatched={p.unwatched} onSelectPerson={p.onSelectPerson} state={state} />;
});

interface RatingPromptHostProps {
  meta: Meta | undefined;
  type: ContentType;
  metaId: string;
  videoId: string;
  inParty: boolean;
  ended: boolean;
  nextUp: boolean;
  local: boolean;
  link: boolean;
  shuffle: boolean;
}

const RatingPromptWithParty = memo(function RatingPromptWithParty(p: Omit<RatingPromptHostProps, "inParty">) {
  const party = useParty();
  const follower = !!party && party.hostId !== party.me;
  const state = useMemo(
    () => ({ ended: p.ended, nextUp: p.nextUp, follower, local: p.local, link: p.link, shuffle: p.shuffle }),
    [p.ended, p.nextUp, follower, p.local, p.link, p.shuffle],
  );
  return <PlayerRatingPrompt meta={p.meta} type={p.type} metaId={p.metaId} videoId={p.videoId} state={state} />;
});

const RatingPromptHost = memo(function RatingPromptHost({ inParty, ...p }: RatingPromptHostProps) {
  const state = useMemo(
    () => ({ ended: p.ended, nextUp: p.nextUp, follower: false, local: p.local, link: p.link, shuffle: p.shuffle }),
    [p.ended, p.nextUp, p.local, p.link, p.shuffle],
  );
  if (inParty) return <RatingPromptWithParty {...p} />;
  return <PlayerRatingPrompt meta={p.meta} type={p.type} metaId={p.metaId} videoId={p.videoId} state={state} />;
});

function YouTubeFramedView({
  ytId,
  yt,
  ytBridge,
  ytEmbed,
  setYtEmbed,
  ytSpeed,
  setYtFrame,
  ytPlayed,
  ytShown,
  ytMenu,
  ytMenuMounted,
  partyMounted,
  options,
  setOptions,
  toggleOptions,
  closeOptions,
  setRate,
  subtitleLanguage,
  notice,
  ready,
  started,
  error,
  sourceState,
  sourceRetry,
  startLog,
  title,
  videoId,
  media,
  chromeVisible,
  keyFocus,
  spinner,
  pinned,
  fullscreen,
  tv,
  profile,
  local,
  startHere,
  onPoke,
  onExit,
  openSettingsPage,
  controlHover,
}: {
  ytId: string;
  yt: YouTubeMedia;
  ytBridge: ReturnType<typeof useYouTubeEmbedBridge>;
  ytEmbed: { captions: string | null; autoplay: boolean };
  setYtEmbed: React.Dispatch<React.SetStateAction<{ captions: string | null; autoplay: boolean }>>;
  ytSpeed: ReturnType<typeof useYouTubeSpeed>;
  setYtFrame: React.Dispatch<React.SetStateAction<HTMLIFrameElement | null>>;
  ytPlayed: boolean;
  ytShown: boolean;
  ytMenu: "tracks" | "speed" | null;
  ytMenuMounted: boolean;
  partyMounted: boolean;
  options: OptionsKind | null;
  setOptions: React.Dispatch<React.SetStateAction<OptionsKind | null>>;
  toggleOptions: (o: OptionsKind) => void;
  closeOptions: () => void;
  setRate: (r: number) => void;
  subtitleLanguage?: string;
  notice: string | null;
  ready: boolean;
  started: boolean;
  error: string | null;
  sourceState: ReturnType<typeof useSource>["state"];
  sourceRetry: () => void;
  startLog: StartLogStore;
  title: string;
  videoId: string;
  media: MediaLike | null;
  chromeVisible: boolean;
  keyFocus: boolean;
  spinner: boolean;
  pinned: boolean;
  fullscreen: boolean;
  tv: boolean;
  profile: ReturnType<typeof useAccount>["profile"];
  local: boolean;
  startHere: () => void;
  onPoke: () => void;
  onExit: () => void;
  openSettingsPage: (page: "sources" | "addons") => void;
  controlHover: DeskPlayerChromeProps["controlHover"];
}) {
  const party = useParty();
  const partyHold = useLasting(party && ready && started ? partyHoldText(party, videoId) : null, HOLD_SHOWS_MS);
  const latestNote = party?.notes.at(-1);
  const message =
    notice ??
    partyHold ??
    (latestNote ? (latestNote.system || !latestNote.who ? latestNote.text : `${latestNote.who.name} ${latestNote.text}`) : null);
  const barShown = !ytPlayed || chromeVisible || options === "party" || !!ytMenu || !!message;
  const failed = !ready && (!!error || sourceState.status === "failed");

  const ytMenuColumns: OptionColumn[] = ytMenuMounted
    ? ytMenu === "tracks"
      ? [
          { title: "What stays in YouTube's player", titleHidden: true, size: "medium", options: EMPTY_OPTIONS, onSelect: NOOP, content: <p className="party-lede">{CAPTIONS_NOTE}</p> },
          {
            title: "Captions",
            value: ytEmbed.captions ?? CAPTIONS_OFF,
            options: captionChoices(subtitleLanguage),
            onSelect: (id) => {
              const captions = id === CAPTIONS_OFF ? null : id;
              if (captions === ytEmbed.captions) return;
              const autoplay = !yt.paused;
              yt.reload();
              setYtEmbed({ captions, autoplay });
            },
          },
        ]
      : (() => {
          const ytSpeeds = speedChoices(ytSpeed.speeds, SPEEDS);
          return [
            {
              title: "Playback Speed",
              value: String(ytSpeed.rate),
              options: party || ytSpeeds.length < 2 ? EMPTY_OPTIONS : ytSpeeds.map((r) => ({ id: String(r), label: speedLabel(r) })),
              empty: party ? SPEED_PARTY_NOTE : SPEED_ONE_NOTE,
              onSelect: (id) => setRate(Number(id)),
            },
          ];
        })()
    : [];

  return (
    <div
      className="player player-yt"
      data-nav-scope=""
      data-engine="youtube"
      data-chrome={barShown}
      data-key-focus={keyFocus || undefined}
      data-options={options === "party" || !!ytMenu}
      data-started={started}
      data-buffering={spinner && ready}
      onPointerMove={onPoke}
      onPointerDown={onPoke}
    >
      <div className="player-yt-main">
        <div
          className="player-yt-bar"
          data-shown={barShown}
          data-tauri-drag-region={pinned ? undefined : true}
          {...controlHover}
        >
          <BackButton className="player-back" onClick={onExit} />
          <p className="player-yt-message t-callout" role="status" aria-live="polite" data-tauri-drag-region={pinned ? undefined : true}>
            {message}
          </p>
          {tv && (
            <>
              <IconButton variant="player" label="Captions" title="Captions" aria-pressed={ytMenu === "tracks"} onClick={() => toggleOptions("tracks")}>
                <Captions size={22} />
              </IconButton>
              {!party && (
                <IconButton variant="player" label={`Speed (${ytSpeed.rate}x)`} title="Speed" aria-pressed={ytMenu === "speed"} onClick={() => toggleOptions("speed")}>
                  <Speed size={22} />
                </IconButton>
              )}
            </>
          )}
          {party && <PartyBadge party={party} onOpen={() => setOptions((o) => (o === "party" ? null : "party"))} />}
          {!fullscreen && !tv && <WindowControls pinned={pinned} />}
        </div>
        {ytBridge.ready && (
          <iframe
            ref={setYtFrame}
            className="player-youtube"
            data-hidden={failed || undefined}
            src={youtubeEmbed(ytId, { api: true, ...ytEmbed, bridgeOrigin: ytBridge.origin })}
            title={title}
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            sandbox="allow-scripts allow-same-origin allow-presentation"
            referrerPolicy="strict-origin-when-cross-origin"
          />
        )}
        <AnimatePresence>
          {!(ready && (started || ytShown)) && (
            <PlayerStatusHost
              key="status"
              store={startLog}
              state={sourceState}
              error={error}
              rawError={error}
              name={title}
              engine="youtube"
              forceHtml={false}
              hasNextSource={false}
              allowFix={false}
              appliedFixes={[]}
              backend="YouTube's embedded player"
              onSettings={openSettingsPage}
              onRetry={sourceRetry}
            />
          )}
        </AnimatePresence>
      </div>
      {partyMounted && profile && (
        <ClassicPartyOverlay
          open={options === "party"}
          beside
          media={media}
          tv={tv}
          profile={profile}
          local={local}
          startHere={startHere}
          onClose={closeOptions}
        />
      )}
      {ytMenuMounted && <OptionsOverlay beside open={!!ytMenu} onClose={closeOptions} media={media} columns={ytMenuColumns} />}
    </div>
  );
}
