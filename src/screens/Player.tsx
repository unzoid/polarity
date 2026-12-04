import "../styles/player.css";
import { useQuery } from "@tanstack/react-query";
import { AnimatePresence, motion } from "motion/react";
import { Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { BackButton } from "../components/BackButton";
import { Dropdown } from "../components/Dropdown";
import {
  Captions, Cast, Close, CropBars, CropFill, CropFit, Episodes, ExitFullscreen, Fullscreen, LayoutList, LayoutRow, Lock, Moon, More,
  Pause, Pin, Pinned, Play, Reset, Settings as Cog, Shuffle, SkipForward, Sources, Speed, Tv, Volume, VolumeMuted, WatchParty,
} from "../components/icons";
import { Img } from "../components/Img";
import { PartyRoomPane, PartySettingsPane } from "../components/party/PartyMenu";
import { LinkForm, PartyBadge, PartyHold, partyHoldText, PartyNotes, PartyStart } from "../components/party/PartyUI";
import { AudioSettings } from "../components/player/AudioSettings";
import { BrightnessHud } from "../components/player/BrightnessHud";
import { EpisodeMenu } from "../components/player/EpisodeMenu";
import { EpisodeRail } from "../components/player/EpisodeRail";
import { createFrameStepper, DEFAULT_FPS, measureFps, stepFrame } from "../components/player/frameStep";
import { createMiniWindow } from "../components/player/miniWindow";
import { isMpv, MpvMedia, type MediaLike, type StepDetail } from "../components/player/mpvMedia";
import { pickedSpeed, speedLabel, speedMenu } from "../components/player/nativeMenus";
import { OptionsOverlay, type OptionColumn, type OptionItem } from "../components/player/OptionsOverlay";
import { PlayerPauseScreen } from "../components/player/PauseScreen";
import { FrameLabel, PlayerClock, TIME_DISPLAYS } from "../components/player/PlayerClock";
import { PlayerStatus } from "../components/player/PlayerStatus";
import { playingReport } from "../components/player/playingReport";
import { PlayerRatingPrompt } from "../components/player/RatingPrompt";
import { Scrubber } from "../components/player/Scrubber";
import { SkipButton, useSkipSegments } from "../components/player/SkipSegments";
import { SkipTransport } from "../components/player/SkipTransport";
import { SpeedLine } from "../components/player/SpeedLine";
import { applySubtitleStyleToMpv, DEFAULT_SUBTITLE_STYLE, forgetAssOverride, subtitleCueVars, SubtitlePreview, SubtitleSettings } from "../components/player/SubtitleSettings";
import { TouchLockLayer, useTouchLock } from "../components/player/TouchLock";
import { useAirPlay } from "../components/player/useAirPlay";
import { useBarFit } from "../components/player/useBarFit";
import { useChromecast } from "../components/player/useChromecast";
import { useDiscordPresence } from "../components/player/useDiscordPresence";
import { useDockZoom } from "../components/player/useDockZoom";
import { useHoldSpeed } from "../components/player/useHoldSpeed";
import { useKeyboardFocus } from "../components/player/useKeyboardFocus";
import { useLiveThumbs } from "../components/player/useLiveThumbs";
import { useLoadingArt } from "../components/player/useLoadingArt";
import { useMediaSession } from "../components/player/useMediaSession";
import { useMediaTime } from "../components/player/useMediaTime";
import { useMpvTune } from "../components/player/useMpvTune";
import { useNowPlaying } from "../components/player/useNowPlaying";
import { usePartySync } from "../components/player/usePartySync";
import { usePinch } from "../components/player/usePinch";
import { usePlayerChrome } from "../components/player/usePlayerChrome";
import { usePlayerKeyboard } from "../components/player/usePlayerKeyboard";
import { usePlayingFormat } from "../components/player/usePlayingFormat";
import { useProgressSaver } from "../components/player/useProgressSaver";
import { useScreenBrightness } from "../components/player/useScreenBrightness";
import { useSimklScrobble } from "../components/player/useSimklScrobble";
import { useSleepTimer } from "../components/player/useSleepTimer";
import { useSource } from "../components/player/useSource";
import { useSourceRecord, useThroughput } from "../components/player/useSourceRecord";
import { listenProbe, nextProbeId, probeStep, useStartLog } from "../components/player/useStartLog";
import { useStepping } from "../components/player/useStepping";
import { useSwipeLevels } from "../components/player/useSwipeLevels";
import { useTracks } from "../components/player/useTracks";
import { useTraktScrobble } from "../components/player/useTraktScrobble";
import { useWatchLog, watchLogText } from "../components/player/useWatchLog";
import { useYouTubeSpeed } from "../components/player/useYouTubeSpeed";
import { VideoBackdrop } from "../components/player/VideoBackdrop";
import { VolumeHud, type VolumePing } from "../components/player/VolumeHud";
import { createWindowPin } from "../components/player/windowPin";
import { YouTubeMedia } from "../components/player/youtubeMedia";
import { PLAYER_EXIT_MS } from "../components/PlayerLayer";
import { Segmented } from "../components/Segmented";
import { bindMediaEvents, CastMenuItems, MoreMenuItems, PlayerMenuButton } from "../components/shared/player/playerUi";
import { SourceFilterBar } from "../components/SourceFilters";
import { TvSourceMenu, useSourceInfo } from "../components/SourceInfo";
import { Spinner } from "../components/Spinner";
import { streamKey } from "../components/StreamList";
import { SwapIcon } from "../components/SwapIcon";
import { useYouTubeEmbedBridge, youtubeEmbed, youtubeUrl } from "../components/Trailer";
import { Button, IconButton, iconButtonClass } from "../components/ui/Button";
import { Tip } from "../components/ui/Tooltip";
import { WindowControls } from "../components/WindowControls";
import { DeskPartyPanel } from "../desk/DeskParty";
import { DeskPlayerChrome } from "../desk/DeskPlayerChrome";
import { DeskPlayerSheets } from "../desk/DeskPlayerSheets";
import { useDeskUi } from "../desk/mode";
import { useAccount } from "../lib/account";
import { playContext, stillFor } from "../lib/anime";
import { api } from "../lib/api";
import { watchPage } from "../lib/deepLink";
import { errorMessage, storeLocal, warnFailed } from "../lib/errors";
import { airLabel, episodeCode, formatRemaining, formatTime, runtimeSeconds } from "../lib/format";
import { setWatching } from "../lib/friends";
import {
  downloadedStream, episodeState, isLocalFile, nextInOrder, nextVideo, previousInOrder, previousVideo,
  progressMap, seasonsOf, shelfGroupOf, shelfGroups, useDownloads, useEpisodeOrders, watchedFraction,
} from "../lib/library";
import { fileId, filePlace, fileStream, isFileId, recentPosition, useRecentFiles } from "../lib/localFiles";
import { cachedStreams, keys, loadCoordinator, prefetchStreams, useMeta, useProgress, useStreams, useUpdateSettings } from "../lib/net";
import {
  closePartySurface, getParty, isLinkId, linkLabel, linkMedia, openPartySurface, partyAvailable,
  partyPosition, startParty, streamHint, useJoinDesk, useParty, usePartySurface, youtubeId,
} from "../lib/party";
import { anchorOf, appWindow, canEmbedOtherSites, isDesktop, isMac, isTvDevice, keepScreenOn, nativeDialogsAvailable, os, setImmersive, showNativeDialog } from "../lib/platform";
import {
  airedAt, autoPickOrder, autoplayStreak, buildFixPlan, captionChoices, CAPTIONS_NOTE, CAPTIONS_OFF, classifyPlaybackError,
  countAutoplay, describeStream, MAX_VOLUMES, readinessNote, READY_CHECKS, recallTracks, recordFail, rememberLanguage, rememberTracks,
  requestHeaders, resetAutoplay, resumeFrom, sliderAmplitude, sourceRow, SPEED_ONE_NOTE, SPEED_PARTY_NOTE, speedChoices,
  startPosition, trackMemoryKey, useReadiness, useResetAutoplayOnInput, useSourceFilters, useTitleSettings, videoFile, wantedTitleOf, warmLinks,
} from "../lib/playback";
import { noteShuffled, shuffledNext, startShuffle } from "../lib/playback/shuffle";
import { SLEEP_CHOICES, sleepLabel, type SleepChoice } from "../lib/playback/sleepTimer";
import { watch, watchLog } from "../lib/playback/watchLog";
import { useNavigation } from "../lib/router";
import { cropModeLabel, getPrefs, nextCropMode, openSettings, setPrefs, shortcutText, shownCropMode, useEpisodeLayout, usePrefs, withShortcut } from "../lib/settings";
import type { ContentType, Meta, Progress, RankedStream, Stream, SubtitleStyle, Video } from "../lib/types";
import { ease, lazyNamed, useDismiss, useFormFactor, useLayer } from "../lib/ui";
import { usePadGlyph } from "../tv/TvChrome";
import { useTvMode } from "../tv/tvMode";

const TorrentNotice = lazyNamed(() => import("../components/player/TorrentNotice"), "TorrentNotice");

const win = appWindow;
const PARTY_START_MS = 20_000, SOLO_START_MS = 15_000, TORRENT_START_MS = 45_000, STALL_PROMPT_MS = 12_000;
const CLICK_PAUSE_DELAY_MS = 200, HOLD_SHOWS_MS = 1200, NEXT_UP_AT_END = 12, PREVIOUS_RESTARTS_S = 5;
const SPEEDS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3];
const YT_CAPTIONS = "Captions for a YouTube video are in YouTube's player: its CC button and settings.";
const YT_SPEED = "Speed for a YouTube video is in YouTube's player settings.";
const PICK_SUBTITLE = "pick-file", DOWNLOADED = "downloaded", PIN_HINT = "polar.pinHint";
const systemVolume = (os === "android" || os === "ios") && !isTvDevice;

type OptionsPanel = "speed" | "sleep" | "tracks" | "episodes" | "sources" | "party";

export function Player({
  type, metaId, videoId, stream, shuffle = false, startParty: autoParty = false, leaving = false,
}: {
  type: ContentType; metaId: string; videoId: string; stream?: Stream; shuffle?: boolean; startParty?: boolean; leaving?: boolean;
}) {
  const { back, navigate, replace, tab } = useNavigation();
  const tv = useTvMode();
  const pad = usePadGlyph(tv);
  useEffect(() => { setImmersive(true); return () => setImmersive(false); }, []);

  const link = isLinkId(metaId) ? stream?.url : undefined;
  const ytId = link ? youtubeId(link) : undefined;
  const ytOutside = ytId && !canEmbedOtherSites() ? ytId : undefined;
  const ytFramed = !!ytId && !ytOutside;
  const local = isFileId(metaId);
  const { data: meta, isPending: metaPending } = useMeta(type, metaId, !isLinkId(metaId) && !local);
  const art = useLoadingArt(meta, metaPending && !isLinkId(metaId) && !local, videoId);
  const { settings, anime, original } = useTitleSettings(type, videoId);
  const { touch, form, compact } = useFormFactor();

  const [forceHtml, setForceHtml] = useState(false);
  const engineQuery = useQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity });
  const engine: "mpv" | "html" | "youtube" | null = ytId ? "youtube" : forceHtml ? "html" : engineQuery.isFetched ? (engineQuery.data ? "mpv" : "html") : null;
  const mpv = useMemo(() => new MpvMedia(), []);
  const yt = useMemo(() => new YouTubeMedia(), []);
  const ytBridge = useYouTubeEmbedBridge(engine === "youtube");
  const [ytFrame, setYtFrame] = useState<HTMLIFrameElement | null>(null);
  useEffect(() => (ytFrame ? yt.attach(ytFrame) : undefined), [yt, ytFrame]);
  const [ytEmbed, setYtEmbed] = useState<{ captions: string | null; autoplay: boolean }>({ captions: null, autoplay: true });
  const ytSpeed = useYouTubeSpeed(yt);

  const { profile } = useAccount();
  const canParty = partyAvailable() && !!profile;
  const [roomHint] = useState(() => { const p = getParty()?.playback; return p?.media.videoId === videoId ? p.media.hint : undefined; });
  const { steps, add: logStep } = useStartLog();
  useEffect(() => {
    const msg = engine === "mpv" ? "Player: mpv" : engine === "youtube" ? "Player: YouTube's embedded player"
      : engine === "html" ? "Player: built-in (mpv isn't installed, so some files may not play: AC3/DTS audio, HEVC where the system can't decode it)" : null;
    if (msg) logStep(msg, "info", "player");
  }, [engine, logStep]);

  const startedRef = useRef(false);
  const source = useSource(type, metaId, videoId, stream ?? (local ? fileStream(videoId) : undefined), roomHint, logStep, () => startedRef.current);
  const [videoEl, setVideoEl] = useState<HTMLVideoElement | null>(null);
  const baseMedia: MediaLike | null = engine === "mpv" ? mpv : engine === "youtube" ? yt : videoEl;
  const baseRef = useRef<MediaLike | null>(null); baseRef.current = baseMedia;
  const videoRef = useRef<MediaLike | null>(null);
  const [paused, setPaused] = useState(true), [buffering, setBuffering] = useState(true), [started, setStarted] = useState(false);
  startedRef.current = started;
  const party = useParty();

  const current = meta?.videos.find((v) => v.id === videoId);
  const shuffled = shuffle && type === "series";
  const [shuffling, setShuffling] = useState(shuffled);
  useEffect(() => setShuffling(shuffled), [shuffled, videoId]);
  const { save, saveIfDue } = useProgressSaver({ media: videoRef, meta, type, metaId, videoId, current, state: source.state, keep: !shuffled });
  useTraktScrobble({ media: videoRef, videoId, type, playing: started && !paused, enabled: !local && !shuffled });
  useSimklScrobble({ media: videoRef, videoId, type, playing: started && !paused, enabled: !local && !shuffled });
  const playingNow = started && !paused;
  useEffect(() => { if (!playingNow) return; keepScreenOn(true); return () => keepScreenOn(false); }, [playingNow]);

  const playingUrl = source.state.status === "ready" && started ? source.state : undefined;
  const playingHeaders = playingUrl ? requestHeaders(playingUrl.stream) : null;
  const airplay = useAirPlay({ media: baseMedia, video: engine === "html" ? videoEl : null, url: playingUrl?.url, headers: playingHeaders, enabled: !party && engine !== "youtube" });
  const [notice, flashNotice] = useNotice();
  const chromecast = useChromecast({
    media: baseMedia, url: playingUrl?.url, headers: playingHeaders,
    title: current ? `${episodeCode(current.season, current.episode)} · ${current.title}` : (meta?.name ?? stream?.name ?? ""),
    subtitle: current ? meta?.name : undefined, artwork: meta?.background ?? meta?.poster,
    enabled: !party && engine !== "youtube" && !airplay.casting, onProblem: (text) => flashNotice(text, 5000),
  });
  const castingAway = airplay.casting || !!chromecast.casting;
  const media: MediaLike | null = airplay.media ?? chromecast.media ?? baseMedia;
  useWatchLog(media, videoId);
  videoRef.current = media;

  const sleep = useSleepTimer(media);
  useEffect(() => { if (sleep.asleep) { videoRef.current?.pause(); save(); } /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [sleep.asleep]);

  const linkError = useRef<string | null>(null);
  const [volume, setVolume] = useState(savedVolume);
  const currentPrefs = usePrefs();
  const { maxVolume, holdSpeed, pauseShowsControls, showPlayingFormat, secondSubtitles, animeSkipFiller, swipeGestures, pauseOnMinimize, discordPresence, discordJoin, preferFileChapters, autoSkipDelay, cropMode } = currentPrefs;
  const volumeTop = engine === "mpv" && !castingAway ? maxVolume : 1;
  const stepVolume = (by: number) => setVolume((v) => Math.min(volumeTop, Math.max(0, +(Math.min(v, volumeTop) + by).toFixed(2))));
  const [volumePing, setVolumePing] = useState<VolumePing>({ n: 0, dir: "up" });
  const systemSound = systemVolume || tv;
  const [muted, setMuted] = useState(false), [fullscreen, setFullscreen] = useState(false), [error, setError] = useState<string | null>(null);
  const [ended, setEnded] = useState(false), [nextDismissed, setNextDismissed] = useState(false), [options, setOptions] = useState<OptionsPanel | null>(null);

  const partySurface = usePartySurface();
  useEffect(() => { if (options !== "party") return; openPartySurface("panel"); return () => closePartySurface("panel"); }, [options]);
  const lastSurface = useRef(partySurface);
  useEffect(() => {
    if (lastSurface.current === "panel" && partySurface !== "panel") setOptions((o) => (o === "party" ? null : o));
    lastSurface.current = partySurface;
  }, [partySurface]);

  const [nativeMenu, setNativeMenu] = useState(false);
  const updateSettings = useUpdateSettings();
  const [picked, setPicked] = useState<number>();
  const rate = picked ?? (settings?.rememberSpeed && settings.playbackSpeed > 0 ? settings.playbackSpeed : 1);
  const setRate = (r: number) => { setPicked(r); if (settings?.rememberSpeed) updateSettings.mutate({ playbackSpeed: r }); };
  const seekStep = settings?.seekStep ?? 10;
  const [kicks, setKicks] = useState({ back: 0, forward: 0 });
  const kick = (dir: "back" | "forward") => setKicks((k) => ({ ...k, [dir]: k[dir] + 1 }));
  const hideAfter = Math.max(1, settings?.controlsHideSecs ?? 2) * 1000;
  const countdown = Math.max(3, settings?.autoplayCountdown ?? 8);
  const timeDisplay = settings?.timeDisplay ?? "remaining";
  useMpvTune(engine === "mpv" ? mpv : null, fullscreen || tv);

  const subStyle = settings?.subtitleStyle ?? DEFAULT_SUBTITLE_STYLE;
  const playingStream = source.state.status === "ready" ? source.state.stream : undefined;
  const memoryKey = trackMemoryKey(videoId, playingStream);
  const [subDelay, setSubDelay] = useState(0), [audioDelay, setAudioDelay] = useState(0);
  useEffect(() => { const r = recallTracks(memoryKey); setSubDelay(r?.delay ?? 0); setAudioDelay(r?.audioDelay ?? 0); }, [memoryKey]);
  const changeSubDelay = (delay: number) => { setSubDelay(delay); rememberTracks(memoryKey, videoId, { delay }); };
  const changeAudioDelay = (seconds: number) => { setAudioDelay(seconds); rememberTracks(memoryKey, videoId, { audioDelay: seconds }); };
  const [subSettingsOpen, setSubSettingsOpen] = useState(false), [audioSettingsOpen, setAudioSettingsOpen] = useState(false);
  const canPickSubtitle = isDesktop && engine === "mpv" && !castingAway;
  const stepLine = async (by: 1 | -1) => {
    if (engine !== "mpv") return;
    await mpv.command("sub-step", by).catch(warnFailed("sub-step"));
    const d = await mpv.command("get_property", "sub-delay").catch(() => null);
    if (typeof d === "number") changeSubDelay(Math.round(d * 100) / 100);
  };

  const tracks = useTracks(
    media, type, videoId,
    { audio: settings?.audioLanguage ?? "", subtitle: settings?.subtitleLanguage ?? "", subtitleMode: settings?.subtitleMode ?? "always" },
    (patch) => updateSettings.mutate(rememberLanguage(settings, anime, original, patch)),
    videoFile(playingStream), !local, memoryKey,
  );
  useEffect(() => {
    if (engine !== "mpv") return;
    const onTracks = () => applySubtitleStyleToMpv(mpv, subStyle, subDelay);
    const onLoaded = () => { forgetAssOverride(mpv); onTracks(); };
    onTracks();
    mpv.addEventListener("loadedmetadata", onLoaded); mpv.addEventListener("tracks", onTracks);
    return () => { mpv.removeEventListener("loadedmetadata", onLoaded); mpv.removeEventListener("tracks", onTracks); };
  }, [engine, mpv, subStyle, subDelay, tracks.subId]);

  const durationS = useMediaTime(media, (t) => Math.round(t.duration));
  const seekrEnabled = !!settings?.seekPreviews && !!settings?.seekrKey && durationS > 0 && !link && !local;
  const { data: seekTrack, isFetching: seekrFetching } = useQuery({
    queryKey: keys.seekr(videoId, durationS), queryFn: () => api.seekPreviews(videoId, durationS * 1000),
    enabled: seekrEnabled, staleTime: Infinity, retry: false,
  });
  const activeSourceUrl = source.state.status === "ready" ? source.state.url : "";
  const livePreview = useLiveThumbs({
    enabled: !!settings?.seekPreviews && engine === "mpv" && started && !ytFramed && !seekTrack && !(seekrEnabled && seekrFetching),
    durationS, sessionKey: `${videoId}:${activeSourceUrl}`,
  });

  const frameSteps = useStepping(paused, buffering);
  const { chrome, poke, hide: hideChrome, controlHover } = usePlayerChrome(hideAfter, paused && pauseShowsControls && !frameSteps.stepping && !ytFramed);
  const inParty = !!party;
  const hold = useHoldSpeed(holdSpeed > 0 && !inParty && !ytFramed && started, started && !paused, () => hideChrome("hold speed"));
  const playRate = hold.held ? holdSpeed : rate;
  const [scrubbing, setScrubbing] = useState(false);
  const onScrubChange = useCallback((active: boolean) => { setScrubbing(active); if (!active) poke(false, "scrub"); }, [poke]);
  const keyFocus = useKeyboardFocus();
  const ready = source.state.status === "ready" && !error;
  const [moreOpen, setMoreOpen] = useState(false);
  const touchLock = useTouchLock(touch && !tv);
  const chromeVisible = !touchLock.locked && !hold.held && (chrome.visible || scrubbing || !!options || nativeMenu || moreOpen || !ready || !started || castingAway);
  const [ytPlayed, setYtPlayed] = useState(false);
  useEffect(() => { if (ytFramed && started && !paused) setYtPlayed(true); }, [ytFramed, started, paused]);
  const partyHold = useLasting(ytFramed && party && ready && started ? partyHoldText(party, videoId) : null, HOLD_SHOWS_MS);
  const chromeAtPress = useRef(false), chromeBeforeTap = useRef(false);
  const touchChain = useRef<{ side: "back" | "forward"; until: number } | null>(null);

  const order = useEpisodeOrders(local ? undefined : meta).view;
  const { next, skipped } = useMemo(() => {
    if (shuffling && meta) { noteShuffled(metaId, videoId); return { next: shuffledNext(meta, videoId), skipped: [] as Video[] }; }
    const after = (m: Meta, id: string) => (order ? nextInOrder(order, id) : nextVideo(m, id));
    let n = meta && type === "series" ? after(meta, videoId) : undefined;
    const skipped: Video[] = [];
    while (n && animeSkipFiller && playContext.isFiller(n.id) && meta) { skipped.push(n); n = after(meta, n.id); }
    return { next: n, skipped };
  }, [meta, type, videoId, animeSkipFiller, shuffling, metaId, order]);

  const [ytTitle, setYtTitle] = useState<string | null>(null), [ytShown, setYtShown] = useState(false);
  useEffect(() => {
    const onReady = () => setYtShown(true), onTitle = () => setYtTitle(yt.title);
    yt.addEventListener("playerready", onReady); yt.addEventListener("titlechange", onTitle);
    return () => { yt.removeEventListener("playerready", onReady); yt.removeEventListener("titlechange", onTitle); };
  }, [yt]);

  const title = link ? ytTitle || stream?.name || linkLabel(link) : (meta?.name ?? "");
  const heading = local ? (current?.title ?? title) : current ? `${episodeCode(current.season, current.episode)} · ${current.title}` : title;
  const hint = useMemo(() => (link ? undefined : streamHint(playingStream)), [link, playingStream]);
  const partyMedia = link ? linkMedia(link) : { type, metaId, videoId, label: heading || undefined };
  usePartySync({ media, current: partyMedia, started, buffering, hint, leaving, asleep: sleep.asleep });
  const startHere = () => { const v = videoRef.current; if (!party && profile && v) startParty({ ...partyMedia, hint }, v.currentTime, v.paused, profile); };
  const autoPartyStarted = useRef(false);
  useEffect(() => {
    if (!autoParty || autoPartyStarted.current || !ready || !started || !profile || party || !videoRef.current) return;
    autoPartyStarted.current = true;
    startParty({ ...partyMedia, hint }, videoRef.current.currentTime, videoRef.current.paused, profile);
    setOptions("party");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoParty, ready, started, profile, party]);

  useEffect(() => {
    if (engine !== "mpv") return;
    let alive = true, dispose: (() => void) | undefined;
    void mpv.attach().then((d) => { if (alive) dispose = d; else d(); });
    return () => { alive = false; dispose?.(); mpv.stop(); };
  }, [engine, mpv]);

  const seeThrough = engine === "mpv" && started;
  useLayoutEffect(() => {
    if (!seeThrough) return;
    document.documentElement.dataset.player = "mpv";
    return () => { delete document.documentElement.dataset.player; };
  }, [seeThrough]);

  const resumePoint = (r?: Pick<Progress, "position" | "duration">) =>
    resumeFrom(r, { resume: settings?.resumePlayback !== false, rewind: settings?.resumeRewind ?? 0, watchedFraction: watchedFraction() });
  const resumed = useRef(false), reached = useRef<number | undefined>(undefined);
  useEffect(() => {
    const v = baseRef.current;
    if (!v || source.state.status !== "ready") return;
    resumed.current = false; setError(null); setBuffering(true);
    watch(`source: ${describeStream(source.state.stream, source.state.url)}, ${engine}`);
    v.volume = sliderAmplitude(systemSound ? 1 : volume, volumeTop);
    if (v instanceof MpvMedia) {
      const start = startPosition(partyPosition(videoId), reached.current, resumePoint(source.resume ?? (local ? recentPosition(videoId) : undefined)));
      resumed.current = true;
      v.load(source.state.url, start, requestHeaders(source.state.stream), !!link);
    } else if (v instanceof YouTubeMedia) {
      resumed.current = true;
      v.load(partyPosition(videoId) ?? null);
    } else if (v instanceof HTMLVideoElement) {
      const url = source.state.url, play = (src: string) => { v.src = src; v.play().catch(() => setPaused(true)); };
      linkError.current = null;
      if (isLocalFile(url)) return play(url);
      let cancelled = false;
      const id = nextProbeId(), unlisten = listenProbe(id, (e) => logStep(...probeStep(e)));
      api.streamProbe(url, id, requestHeaders(source.state.stream), !!link)
        .then((final) => !cancelled && play(final), (e) => {
          if (cancelled) return;
          linkError.current = errorMessage(e); logStep(errorMessage(e), "fail", "server"); v.dispatchEvent(new Event("error"));
        })
        .finally(() => void unlisten.then((f) => f()));
      return () => { cancelled = true; };
    }
  }, [source.state, baseMedia]);

  useEffect(() => { if (media) setPaused(media.paused); }, [media]);
  useEffect(() => {
    if (!media) return;
    const onStep = (e: Event) => { const d = (e as CustomEvent<StepDetail>).detail; if (!startedRef.current) logStep(d.text, d.tone, d.stage, d.key); };
    return bindMediaEvents(media, ["step"], onStep);
  }, [media, logStep]);

  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    v.volume = sliderAmplitude(systemSound ? 1 : volume, volumeTop) * sleep.gain;
    v.muted = !systemSound && muted;
    if (!systemSound) storeLocal("polar.volume", String(volume));
  }, [volume, muted, media, sleep.gain, volumeTop, systemSound]);

  const brightness = useScreenBrightness(touch && !tv);
  const swipe = useSwipeLevels({
    enabled: touch && !tv && swipeGestures && !touchLock.locked && started && !ytFramed,
    begin: (side) => hold.held ? null : side === "left" ? (brightness.level == null ? null : { level: brightness.level, max: 1 }) : { level: muted ? 0 : Math.min(volume, volumeTop), max: volumeTop },
    change: (side, level) => {
      if (side === "left") return brightness.set(level);
      const before = muted ? 0 : Math.min(volume, volumeTop);
      if (level === before) return;
      setMuted(false); setVolume(level); setVolumePing((p) => ({ n: p.n + 1, dir: level > before ? "up" : "down" }));
    },
  });
  useEffect(() => { if (videoRef.current) videoRef.current.playbackRate = inParty ? 1 : playRate; }, [playRate, source.state, media, inParty]);

  const sourceNext = source.next;
  useEffect(() => {
    if (started || source.state.status !== "ready" || local || link) return;
    const limit = inParty ? PARTY_START_MS : source.state.stream.infoHash ? TORRENT_START_MS : SOLO_START_MS;
    const t = window.setTimeout(() => {
      logStep(inParty ? `Not playing after ${limit / 1000} s; the watch party is waiting` : `No picture after ${limit / 1000} s; trying another source`, "warn", "player");
      if (sourceNext()) flashNotice("That source was slow to start. Trying the next best one.", 3500);
    }, limit);
    return () => window.clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [inParty, started, source.state, local, link]);

  const [stallPrompt, setStallPrompt] = useState(false), [stallDismissed, setStallDismissed] = useState(false);
  useEffect(() => { setStallDismissed(false); setStallPrompt(false); }, [source.state]);
  useEffect(() => {
    if (!started || paused || ended || !buffering || castingAway || local || link || !!options || stallDismissed) return setStallPrompt(false);
    const t = window.setTimeout(() => setStallPrompt(true), STALL_PROMPT_MS);
    return () => window.clearTimeout(t);
  }, [started, paused, ended, buffering, castingAway, local, link, options, stallDismissed]);

  const switchStalledSource = useCallback(() => {
    setStallPrompt(false);
    const at = videoRef.current?.currentTime;
    if (at != null && Number.isFinite(at) && at > 0) reached.current = at;
    recordFail(source.kind);
    if (sourceNext()) { logStep("Switched source after stall", "warn", "player"); flashNotice("Switching to the next best source…", 3000); }
    else setOptions("sources");
  }, [source.kind, sourceNext, logStep, flashNotice]);

  useEffect(() => (!started || buffering ? loadCoordinator.enterCritical() : undefined), [started, buffering]);

  const [appliedFixes, setAppliedFixes] = useState<string[]>([]), [lastFixLabel, setLastFixLabel] = useState<string | null>(null);
  const failedNow = source.state.status === "failed" || !!error;
  const activeErrorText = error ?? (source.state.status === "failed" ? source.state.reason : null);
  const diagnosis = useMemo(() => (failedNow ? classifyPlaybackError(steps, activeErrorText) : null), [failedNow, steps, activeErrorText]);
  const fixPlan = useMemo(
    () => (diagnosis ? buildFixPlan(diagnosis, currentPrefs, { engine, hasNextSource: !link && !local, canHtmlFallback: engine === "mpv" && !forceHtml && !ytId }).filter((a) => !appliedFixes.includes(a.id)) : []),
    [diagnosis, currentPrefs, engine, link, local, forceHtml, ytId, appliedFixes],
  );
  const nextFix = fixPlan[0];
  useEffect(() => {
    if (started && lastFixLabel) { flashNotice(`Fixed playback: ${lastFixLabel}. Saved on this device.`, 4500); setLastFixLabel(null); }
  }, [started, lastFixLabel, flashNotice]);
  const runPlaybackFix = useCallback(() => {
    if (!nextFix) return;
    setAppliedFixes((prev) => [...prev, nextFix.id]);
    logStep(`Fix Playback: ${nextFix.label}`, "info", "player");
    if (nextFix.id === "nextSource") { setError(null); if (!sourceNext()) setOptions("sources"); return; }
    if (nextFix.id === "htmlFallback") { setError(null); setForceHtml(true); setLastFixLabel(nextFix.label); return; }
    setPrefs(nextFix.prefsPatch); setLastFixLabel(nextFix.label); setError(null); source.retry();
  }, [nextFix, logStep, sourceNext, source]);

  const clickTimer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(clickTimer.current), []);

  const fullscreenApplied = useRef(false);
  useEffect(() => {
    if (!settings || fullscreenApplied.current) return;
    fullscreenApplied.current = true;
    void win.isFullscreen().then((fs) => {
      if (!fs && settings.startFullscreen && !tv) { void win.setFullscreen(true); setFullscreen(true); } else setFullscreen(fs);
    });
  }, [settings, tv]);

  const { token: joinToken, party: joinParty } = useJoinDesk();
  const partyMembers = party?.members.length ?? 0;
  const presenceLinks = useMemo(() => ({
    watch: (discordPresence === "title" && watchPage(type, metaId)) || undefined,
    join: joinToken && joinParty ? { party: joinParty, secret: joinToken, members: Math.max(1, partyMembers), ask: discordJoin !== "anyone" } : undefined,
  }), [discordPresence, type, metaId, joinToken, joinParty, partyMembers, discordJoin]);
  useDiscordPresence(media, meta, videoId, local ? "off" : discordPresence, presenceLinks);
  useNowPlaying(media, meta, videoId);
  const friendsLabel = current?.season !== undefined && current.episode !== undefined ? `S${current.season}:E${current.episode}` : undefined;
  useEffect(() => {
    if (local || !meta?.name) return;
    setWatching({ type, metaId, title: meta.name, ...(friendsLabel ? { label: friendsLabel } : {}) });
    return () => setWatching(null);
  }, [local, type, metaId, meta?.name, friendsLabel]);
  useEffect(() => {
    if (!pauseOnMinimize) return;
    const unlisten = win.onResized(() => void win.isMinimized().then((min) => min && videoRef.current && !videoRef.current.paused && videoRef.current.pause()));
    return () => void unlisten.then((f) => f());
  }, [pauseOnMinimize]);
  useResetAutoplayOnInput();

  const handlers = {
    play: () => { setPaused(false); setEnded(false); if (!ytFramed) poke(false, "play"); },
    pause: () => { setPaused(true); save(); },
    waiting: () => { setBuffering(true); if (!startedRef.current) logStep("Buffering", "info", "player", "buffer"); },
    playing: () => { setBuffering(false); if (!startedRef.current) logStep("Playing", "ok", "player"); setStarted(true); },
    canplay: () => {
      setBuffering(false);
      if (videoRef.current instanceof YouTubeMedia && videoRef.current.paused) { if (!startedRef.current) logStep("Ready, paused", "ok", "player"); setStarted(true); }
    },
    loadedmetadata: () => {
      const v = videoRef.current!;
      const start = startPosition(partyPosition(videoId), reached.current, resumePoint(source.resume ?? (local ? recentPosition(videoId) : undefined)));
      if (!resumed.current && start != null) v.currentTime = start;
      resumed.current = true;
      if (!startedRef.current) logStep(`File opened${Number.isFinite(v.duration) ? ` · ${formatTime(v.duration)} long` : " · live or unknown length"}${start != null ? `, starting at ${formatTime(start)}` : ""}`, "ok", "player");
    },
    timeupdate: () => { if (!videoRef.current!.paused) setStarted(true); saveIfDue(); },
    ended: () => { setEnded(true); save(); },
    seeking: () => { const v = videoRef.current; if (v && Number.isFinite(v.duration) && v.currentTime < v.duration - 1) setEnded(false); },
    error: () => {
      if (source.halted()) return;
      const el = videoRef.current, exited = el instanceof MpvMedia && el.error?.playerExited;
      if (!exited) recordFail(source.kind);
      if (el instanceof HTMLVideoElement && el.error) {
        const kinds = ["", "loading was stopped", "network error", "couldn't decode it", "format not supported"];
        logStep(`Built-in player: ${kinds[el.error.code] ?? `error ${el.error.code}`}${el.error.message ? ` (${el.error.message})` : ""}`, "fail", "player");
      }
      const at = el?.currentTime;
      if (startedRef.current && at != null && Number.isFinite(at) && at > 0) reached.current = at;
      if (!exited && source.next()) { logStep("Trying the next source", "warn"); flashNotice("That source didn't load. Trying the next best one.", 3500); }
      else setError(
        el instanceof MpvMedia || el instanceof YouTubeMedia ? (el.error?.message ?? "This file couldn't be played.")
        : linkError.current ? linkError.current
        : isMac ? "This file's format needs mpv. Install it (brew install mpv) and Polarity will play it."
        : "This file's format needs mpv. Install mpv and Polarity will play it.",
      );
    },
  };
  const handlersRef = useRef(handlers); handlersRef.current = handlers;
  useEffect(() => {
    if (!media) return;
    const bound = (Object.keys(handlersRef.current) as (keyof typeof handlers)[]).map((n) => [n, () => handlersRef.current[n]()] as const);
    bound.forEach(([n, fn]) => media.addEventListener(n, fn));
    return () => bound.forEach(([n, fn]) => media.removeEventListener(n, fn));
  }, [media]);

  const togglePlay = useCallback(() => { const v = videoRef.current; if (v) { if (v.paused) v.play().catch(() => {}); else v.pause(); } }, []);
  const { leave: leaveStep, begin: beginStep, end: endStep } = frameSteps;
  const seekBy = useCallback((delta: number) => {
    const v = videoRef.current;
    watch(`seek by the viewer: ${delta > 0 ? "+" : ""}${delta} s`);
    if (v?.duration) v.currentTime = Math.min(v.duration - 1, Math.max(0, v.currentTime + delta));
    leaveStep();
  }, [leaveStep]);
  const seekTo = useCallback((t: number, by = "the viewer") => {
    watch(`seek by ${by}: to ${formatTime(t)}`);
    if (videoRef.current) videoRef.current.currentTime = t;
    leaveStep();
  }, [leaveStep]);

  const [fps, setFps] = useState<number | null>(null);
  useEffect(() => {
    setFps(null);
    if (!isDesktop || !started || !media) return;
    if (isMpv(media)) { let live = true; void media.frameRate().then((f) => live && setFps(f)); return () => void (live = false); }
    if (media === videoEl && videoEl) return measureFps(videoEl, setFps);
  }, [media, started, videoEl]);
  const fpsRef = useRef(DEFAULT_FPS); fpsRef.current = fps ?? DEFAULT_FPS;
  const stepper = useMemo(() => createFrameStepper(async (direction) => {
    const v = videoRef.current;
    if (!v?.duration || !startedRef.current || v instanceof YouTubeMedia) return;
    beginStep();
    try { await stepFrame(v, direction, fpsRef.current); } finally { endStep(); }
  }), [beginStep, endStep]);

  const skipTo = useCallback((t: number) => seekTo(t, "a skip (intro, recap or credits)"), [seekTo]);
  const onAutoSkipped = useCallback((label: string) => flashNotice(label, 2500), [flashNotice]);
  const skip = useSkipSegments({
    videoId, started, autoSkip: { intro: !!settings?.autoSkip, recap: settings?.autoSkipRecaps ?? !!settings?.autoSkip },
    autoSkipDelay, media, preferFile: preferFileChapters, seekTo: skipTo, onAutoSkipped, online: !link && !local,
  });

  const canCrop = engine === "mpv", crop = shownCropMode(cropMode, canCrop), fill = crop === "fill", nextCrop = nextCropMode(cropMode, canCrop);
  const cycleCrop = useCallback(() => { const n = nextCropMode(getPrefs().cropMode, canCrop); setPrefs({ cropMode: n }); flashNotice(cropModeLabel(n), 1500); }, [canCrop, flashNotice]);
  const pinch = usePinch((direction) => { if (!isDesktop) setPrefs({ cropMode: direction === "out" ? "fill" : "fit" }); });

  const [canPin, setCanPin] = useState(false);
  useEffect(() => {
    if (!isDesktop || tv) return setCanPin(false);
    let live = true;
    void win.canPin().then((ok) => live && setCanPin(ok));
    return () => void (live = false);
  }, [tv]);
  const [pinned, setPinned] = useState(false), pinner = useMemo(() => createWindowPin(win, setPinned), []);
  const canMini = canPin && !tv, [mini, setMini] = useState(false), miniPlayer = useMemo(() => createMiniWindow(win, setMini), []);
  useEffect(() => { if (tv) { void pinner.unpin(); void miniPlayer.leave(); } }, [tv, pinner, miniPlayer]);
  useEffect(() => () => { void pinner.unpin(); void miniPlayer.leave(); }, [pinner, miniPlayer]);
  const togglePin = useCallback(() => {
    const pinning = !pinner.pinned;
    void pinner.toggle().then(() => {
      if (!pinning || !pinner.pinned || pinHintSeen()) return;
      storeLocal(PIN_HINT, "1");
      const key = shortcutText("pinWindow");
      flashNotice(key ? `Window pinned, press ${key} to unpin` : "Window pinned", 3500);
    });
  }, [pinner, flashNotice]);
  const toggleMini = useCallback(() => void pinner.unpin().then(() => miniPlayer.toggle()), [pinner, miniPlayer]);
  const toggleFullscreen = useCallback(async () => {
    if (tv) return;
    if (miniPlayer.mini) await miniPlayer.leave();
    const next = !(await win.isFullscreen());
    await pinner.setFullscreen(next);
    setFullscreen(next);
  }, [tv, pinner, miniPlayer]);
  const exit = useCallback(async () => {
    if (miniPlayer.mini) await miniPlayer.leave();
    const fs = !tv && (await win.isFullscreen());
    back();
    if (fs) window.setTimeout(() => void win.setFullscreen(false), PLAYER_EXIT_MS);
  }, [back, tv, miniPlayer]);
  const openSettingsPage = useCallback((page: "sources" | "addons") => { if (tv) return tab({ name: "settings", page }); void exit(); openSettings(page); }, [tv, tab, exit]);

  const playVideo = useCallback((id: string, s?: Stream, keepShuffle = true) => {
    save();
    replace({ name: "player", type, metaId, videoId: id, stream: s, shuffle: (shuffling && keepShuffle) || undefined });
  }, [save, replace, type, metaId, shuffling]);
  const pickEpisode = (id: string) => playVideo(id, undefined, false);
  const toggleShuffle = useCallback(() => {
    if (!shuffling) startShuffle(metaId, videoId);
    setShuffling(!shuffling);
    flashNotice(shuffling ? "Shuffle off" : "Shuffle on: episodes in random order, your progress left as it is", 3000);
  }, [shuffling, metaId, videoId, flashNotice]);

  const { data: progress } = useProgress(metaId);
  const progressById = useMemo(() => progressMap(progress), [progress]);
  const seasons = useMemo(() => (meta ? seasonsOf(meta) : []), [meta]);
  const seasonGroups = useMemo(() => (meta ? shelfGroups(meta.videos, seasons, order) : []), [meta, seasons, order]);
  const [pickSeason, setPickSeason] = useState<number>();
  const shownSeason = (seasonGroups.some((g) => g.id === pickSeason) ? pickSeason : undefined) ?? (current && shelfGroupOf(current, order)) ?? seasonGroups[0]?.id;
  const shownEpisodes = seasonGroups.find((g) => g.id === shownSeason)?.videos ?? [];
  const [episodeLayout, setEpisodeLayout] = useEpisodeLayout();
  const streams = useStreams(type, options === "sources" ? videoId : undefined);

  const episodeItems = useMemo<OptionItem[]>(() => shownEpisodes.map((v) => {
    const p = progressById.get(v.id), { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
    return {
      id: v.id, label: `${order?.number.get(v.id) ?? v.episode}. ${v.title}`,
      detail: released && inProgress && p ? formatRemaining(p.position, p.duration) : airLabel(v),
      thumbnail: stillFor(v.id) ?? v.thumbnail ?? "", unwatched: !watched, progress: watched ? undefined : fraction,
      badge: watched ? { text: "Watched" } : undefined, disabled: !openable,
    };
  }), [shownEpisodes, order, progressById]);

  const { data: recentFiles } = useRecentFiles();
  const folderItems = useMemo<OptionItem[]>(() => {
    if (!local) return [];
    const recent = new Map((recentFiles ?? []).map((r) => [fileId(r.path), r]));
    return (meta?.videos ?? []).map((v) => {
      const { length, stopped } = filePlace(recent.get(v.id));
      return { id: v.id, label: v.title, detail: length === undefined ? undefined : stopped === undefined ? formatTime(length) : formatRemaining(stopped, length), progress: length && stopped !== undefined ? stopped / length : undefined };
    });
  }, [local, meta, recentFiles]);

  const rankedStreams = useMemo(() => streams.data?.streams ?? [], [streams.data]);
  const currentKey = source.state.status === "ready" ? streamKey(source.state) : undefined;
  const { data: downloads } = useDownloads();
  const downloaded = useMemo(() => downloadedStream(downloads, videoId), [downloads, videoId]);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId), [meta, videoId]);
  const sourceFilters = useSourceFilters(streams.data?.streams, settings, metaId, runtimeSeconds(meta?.runtime), airedAt(meta, videoId), meta?.details?.originalLanguage, wantedTitle);
  const hiddenSources = streams.data?.hidden ?? 0;
  const readiness = useReadiness(sourceFilters.view.slice(0, Math.min(sourceFilters.matched, READY_CHECKS)).map(({ r }) => r), options === "sources");
  const sourceInfo = useSourceInfo(tv);
  const [sourceMenu, setSourceMenu] = useState<{ r: RankedStream; anchor: HTMLElement } | null>(null);
  const showSourceInfoRef = useRef<(r: RankedStream, anchor: HTMLElement) => void>(() => {});
  showSourceInfoRef.current = (r, anchor) => {
    const playing = currentKey !== undefined && streamKey(r) === currentKey;
    void (playing ? playingReport(media) : Promise.resolve(undefined)).then((report) =>
      sourceInfo.show(r, sourceRow(r).title, { filter: sourceFilters.filter, sort: sourceFilters.sort, match: sourceFilters.match(r), wrongTitle: sourceFilters.wrongTitle(r), best: sourceFilters.bestMatch, playing: report }, anchor),
    );
  };
  const sourceItems = useMemo<OptionItem[]>(() => {
    const rank = new Map(rankedStreams.map((r, i) => [r, i])), tail = sourceFilters.view.slice(sourceFilters.otherEpisodes);
    const tailHasEp = tail.some(({ r }) => r.otherEpisode), tailHasTitle = tail.some(({ r }) => !!sourceFilters.wrongTitle(r));
    const tailHeading = tailHasEp && tailHasTitle ? "Other episodes & titles" : tailHasTitle ? "Other titles" : "Other episodes";
    return sourceFilters.view.map(({ r, match }, n) => {
      const row = sourceRow(r), rdy = readiness.get(streamKey(r)), note = rdy && readinessNote(rdy), wrong = sourceFilters.wrongTitle(r);
      return {
        id: String(rank.get(r) ?? -1),
        label: n === 0 && match && !r.otherEpisode && !wrong && sourceFilters.sort === "best" ? `${row.title} · Best Match` : row.title,
        heading: n === sourceFilters.otherEpisodes ? tailHeading : n === sourceFilters.matched && n < sourceFilters.otherEpisodes ? "Other sources" : undefined,
        detail: [note?.short, row.size, r.otherEpisode ? r.fileEpisode : null, wrong, row.detail].filter(Boolean).join(" · "),
        badge: r.quality.lowQualitySource ? { text: "CAM", tone: "bad" as const } : undefined,
        ready: rdy?.state === "ready" ? "yes" : rdy?.state === "notReady" ? "no" : undefined,
        note: note?.long,
        onInfo: (anchor: HTMLElement) => showSourceInfoRef.current(r, anchor),
        onMenu: tv ? (anchor: HTMLElement) => setSourceMenu({ r, anchor }) : undefined,
      };
    });
  }, [rankedStreams, sourceFilters.view, sourceFilters.matched, sourceFilters.otherEpisodes, sourceFilters.sort, sourceFilters.wrongTitle, readiness, tv]);
  const sourceOptions = useMemo<OptionItem[]>(
    () => downloaded ? [{ id: DOWNLOADED, label: "Downloaded copy", detail: [downloaded.title, "On this device"].filter(Boolean).join(" · "), badge: { text: "Downloaded", tone: "good" } }, ...sourceItems] : sourceItems,
    [downloaded, sourceItems],
  );
  const currentSourceIndex = useMemo(() => rankedStreams.findIndex((r) => streamKey(r) === currentKey), [rankedStreams, currentKey]);
  const currentSource = downloaded && currentKey === downloaded.url ? DOWNLOADED : currentSourceIndex >= 0 ? String(currentSourceIndex) : undefined;

  const [optionsByKey, setOptionsByKey] = useState(false);
  useEffect(() => { if (!options) setOptionsByKey(false); }, [options]);
  const toggleOptions = (o: OptionsPanel) => { setOptionsByKey(true); setOptions((open) => (open === o ? null : o)); };
  const openOptions = (o: OptionsPanel, from: Element) => {
    if (!nativeDialogsAvailable || o !== "speed") return setOptions(o);
    setNativeMenu(true);
    showNativeDialog({ ...speedMenu(SPEEDS, rate), anchor: anchorOf(from) })
      .then((id) => { const r = pickedSpeed(id); if (r != null && r !== rate) setRate(r); })
      .catch(warnFailed("menu"))
      .finally(() => setNativeMenu(false));
  };

  const torrentNotice = source.state.status === "notice";
  const canShoot = isDesktop && engine === "mpv" && started && !castingAway;
  const [shotSaved, setShotSaved] = useState(false);
  const takeScreenshot = () => void api.screenshot(heading || title, videoRef.current?.currentTime ?? 0).then(
    (name) => { setShotSaved(true); flashNotice(`Screenshot saved to Pictures › Polarity › ${name}`, 3500); },
    (e) => flashNotice(`Couldn't save the screenshot: ${errorMessage(e)}`, 4000),
  );

  usePlayerKeyboard(!leaving && !torrentNotice, (action) => {
    switch (action) {
      case "playPause": togglePlay(); return true;
      case "seekBack": seekBy(-seekStep); kick("back"); return true;
      case "seekForward": seekBy(seekStep); kick("forward"); return true;
      case "frameBack": case "frameForward": if (!isDesktop || !started || ytId) return false; stepper.step(action === "frameBack" ? -1 : 1); return true;
      case "volumeUp": if (systemSound) return false; stepVolume(0.1); setMuted(false); return true;
      case "volumeDown": if (systemSound) return false; stepVolume(-0.1); return true;
      case "mute": if (systemSound) return false; setMuted((m) => !m); return true;
      case "fullscreen": void toggleFullscreen(); return true;
      case "pinWindow": if (!canPin || mini) return false; togglePin(); return true;
      case "miniPlayer": if (!canMini) return false; toggleMini(); return true;
      case "fill": if (ytFramed) return false; cycleCrop(); return true;
      case "skip": skip.skipActive(); return true;
      case "nextEpisode": if (next) playVideo(next.id); return true;
      case "sources": if (link || local) return false; toggleOptions(action); return true;
      case "tracks": case "speed": if (ytFramed && !tv) { flashNotice(action === "tracks" ? YT_CAPTIONS : YT_SPEED, 4000); return true; } toggleOptions(action); return true;
      case "episodes": if (type !== "series") return false; toggleOptions(action); return true;
      case "screenshot": if (!canShoot) return false; takeScreenshot(); return true;
      case "escape":
        if (tv) { void exit(); return true; }
        if (miniPlayer.mini) { void miniPlayer.leave(); return true; }
        void win.isFullscreen().then((fs) => { if (fs) { void win.setFullscreen(false); setFullscreen(false); } else void exit(); });
        return true;
    }
    return false;
  }, (action) => {
    if (tv && !ytFramed && (action === "volumeUp" || action === "volumeDown" || action === "mute")) return;
    if (!chromeVisible && !ytFramed && (action === "seekBack" || action === "seekForward")) return;
    poke(true, `key (${action})`);
  }, () => poke(true, "key"));

  const previous = meta && type === "series" && !local ? (order ? previousInOrder(order, videoId) : previousVideo(meta, videoId)) : undefined;
  useMediaSession(
    started && !ytId && !castingAway ? media : null,
    meta || title ? { title: heading || title, subtitle: current ? title : undefined, artwork: meta?.poster ?? meta?.background, canNext: !!next, canPrevious: true } : null,
    (key, position) => {
      const v = videoRef.current;
      if (!v) return;
      if (key === "play") void v.play().catch(() => {});
      else if (key === "pause") v.pause();
      else if (key === "toggle") togglePlay();
      else if (key === "next" && next) playVideo(next.id);
      else if (key === "seek" && position != null) seekTo(position, "the system's controls");
      else if (key === "previous") { if (v.currentTime < PREVIOUS_RESTARTS_S && previous) playVideo(previous.id); else seekTo(0, "the system's controls"); }
    },
  );

  const prefetchedNext = useRef(false);
  const pastThreeQuarters = useMediaTime(media, (t) => t.duration > 0 && t.current / t.duration > 0.75);
  useEffect(() => { if (next && !prefetchedNext.current && pastThreeQuarters) { prefetchedNext.current = true; prefetchStreams(type, next.id); } }, [next, pastThreeQuarters, type]);

  const creditsStart = skip.segments?.outro?.start, postCredits = !!skip.segments?.postCredits, atEnd = settings?.nextUpTiming === "end";
  const nearEnd = useMediaTime(media, (t) => {
    if (!(t.duration > 0)) return "unknown";
    const remaining = t.duration - t.current, inCredits = creditsStart != null && t.current >= creditsStart && !postCredits;
    return (atEnd ? remaining <= NEXT_UP_AT_END : inCredits || (creditsStart == null && remaining <= Math.max(40, t.duration * 0.04))) ? "yes" : "no";
  });
  const showNextUp = !!next && !nextDismissed && nearEnd !== "unknown" && (ended || nearEnd === "yes");
  const creditsRoll = creditsStart != null && !postCredits && !atEnd && nearEnd === "yes";
  const stillWatching = (settings?.stillWatchingAfter ?? 0) > 0 && autoplayStreak() >= (settings?.stillWatchingAfter ?? 0);
  const willAutoplay = !!settings?.autoplayNext && !stillWatching && sleep.choice !== "episode" && !sleep.asleep;
  const autoAdvancing = showNextUp && willAutoplay && (ended || creditsRoll);
  const countdownPaused = (paused && !ended) || !!options || moreOpen || !!sourceMenu;
  const autoplayLeft = useRef(countdown * 1000);
  useEffect(() => { autoplayLeft.current = countdown * 1000; }, [autoAdvancing, videoId, countdown]);
  useEffect(() => {
    if (!autoAdvancing || !next || countdownPaused) return;
    const startedAt = performance.now(), wait = autoplayLeft.current;
    const t = window.setTimeout(() => { autoplayLeft.current = 0; countAutoplay(); playVideo(next.id); }, wait);
    return () => { window.clearTimeout(t); autoplayLeft.current = Math.max(0, wait - (performance.now() - startedAt)); };
  }, [autoAdvancing, next, countdownPaused, playVideo]);

  const sleepEndedRef = useRef<HTMLDivElement>(null);
  useDismiss(showNextUp && !!next && !options, () => setNextDismissed(true));
  useDismiss(sleep.warning && !sleep.asleep && !options, () => sleep.cancel());
  useLayer(sleepEndedRef, sleep.asleep && !options, () => sleep.wake());

  const nextId = next?.id;
  useEffect(() => {
    if (!nextId || local || link || nearEnd !== "yes") return;
    const cached = cachedStreams(type, nextId);
    if (cached?.length) return warmLinks(autoPickOrder(cached, settings, metaId, source.match.current).slice(0, 2));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [nextId, nearEnd, local, link, type, metaId]);
  useSourceRecord(source.kind, source.state.status === "resolving", started, ended || nearEnd === "yes");
  const remoteLink = !!playingUrl && /^https?:\/\//i.test(playingUrl.url) && !/^https?:\/\/(127\.|localhost[:/]|\[::1\])/i.test(playingUrl.url);
  useThroughput(media, started && !paused, remoteLink);

  const cycleClock = () => updateSettings.mutate({ timeDisplay: TIME_DISPLAYS[(TIME_DISPLAYS.indexOf(timeDisplay) + 1) % TIME_DISPLAYS.length] });
  const VolumeIcon = muted || volume === 0 ? VolumeMuted : Volume;
  const playingFormat = usePlayingFormat(started && !castingAway ? media : null, showPlayingFormat && !ytFramed);

  const { data: otherPlayers = [] } = useQuery({ queryKey: keys.externalPlayers, queryFn: async () => (await api.externalPlayers()) ?? [], enabled: isDesktop && !tv, staleTime: Infinity });
  const canHandOff = isDesktop && !tv && !ytId && source.state.status === "ready" && otherPlayers.length > 0;
  const handOff = (player: { id: string; name: string }) => {
    if (source.state.status !== "ready") return;
    const v = videoRef.current; v?.pause();
    void api.externalPlay(player.id, source.state.url, heading || title, v?.currentTime ?? 0, requestHeaders(source.state.stream)).then(
      () => flashNotice(`Playing in ${player.name}. Your place here is kept.`, 4000),
      (e) => flashNotice(errorMessage(e), 4000),
    );
  };

  const phoneMore = !tv && form === "phone", moreItems = canShoot || canMini || canHandOff || phoneMore;
  const topBar = useRef<HTMLDivElement>(null), actionRow = useRef<HTMLDivElement>(null);
  const showPin = canPin && !fullscreen && !mini, showFill = !tv && isDesktop;
  const desk = useDeskUi(), deskPlayer = (desk || tv) && !mini, dock = !tv && form === "desktop" && !mini && !desk;
  const deskSubLift = deskPlayer ? (options === "speed" ? 16 : chromeVisible && (!options || options === "tracks" || options === "episodes") ? 13 : 0) : 0;

  useEffect(() => {
    if (engine !== "mpv") return;
    const apply = () => {
      void mpv.set("audio-delay", audioDelay);
      void mpv.set("panscan", fill ? 1 : 0);
      if (deskPlayer) void mpv.set("sub-pos", 100 - Math.min(60, subStyle.raise + deskSubLift));
    };
    apply();
    return bindMediaEvents(mpv, ["loadedmetadata"], apply);
  }, [engine, mpv, audioDelay, fill, deskPlayer, subStyle.raise, deskSubLift]);

  const dockZoom = useDockZoom(dock), zoomed = dock && dockZoom > 1;
  const dockMenu = dock
    ? { className: zoomed ? "scheme-dark menu-dock menu-dock-zoomed" : "scheme-dark menu-dock", style: zoomed ? ({ "--pz": dockZoom } as CSSProperties) : undefined, backdrop: <VideoBackdrop media={media} className="options-frost" crop cropSize={[192, 168]} fade /> }
    : { className: "scheme-dark" };

  const barFit = useBarFit(
    topBar, actionRow, Number(showPin) + Number(showFill), !tv && form !== "phone" && !compact && !dock,
    [heading, title, rate, party?.members.length, next?.id, airplay.available, chromecast.available, showPin, showFill, fullscreen, canParty, ytId, link, local, moreItems, phoneMore].join("|"),
    !!watchLog || moreItems, !tv && !dock,
  );
  const more = barFit.more, [volumeOpen, setVolumeOpen] = useState(false), sliderFolded = !barFit.slider && !systemSound;
  useEffect(() => { if (!chromeVisible || !sliderFolded) setVolumeOpen(false); }, [chromeVisible, sliderFolded]);

  const closeOptions = () => { setOptions(null); setSubSettingsOpen(false); setAudioSettingsOpen(false); };
  const onSubStyleChange = (patch: Partial<SubtitleStyle>) => updateSettings.mutate({ subtitleStyle: { ...subStyle, ...patch } });
  const subOptions = canPickSubtitle ? [...tracks.subtitles, { id: PICK_SUBTITLE, label: "Add from a File…", heading: "On This Computer" }] : tracks.subtitles;
  const onSelectSub = (id: string) => id === PICK_SUBTITLE ? void api.pickSubtitleFile().catch((e: unknown) => flashNotice(`Couldn't add the subtitle: ${errorMessage(e)}`, 4000)) : void tracks.selectSubtitle(id);
  const audioOptions = tracks.audio.length ? tracks.audio : [{ id: "default", label: "Default" }];
  const audioValue = tracks.audio.length ? tracks.audioId : "default";
  const sourcesEmpty = streams.isLoading ? "Finding sources…" : streams.isError ? "Couldn't load sources." : sourceFilters.total > 0 ? "No sources match these filters." : hiddenSources > 0 ? `All ${hiddenSources} sources are hidden by your filters in Settings → Sources.` : "No sources found.";
  const onSelectSource = (id: string) => {
    if (id === currentSource) return;
    if (id === DOWNLOADED) return downloaded && playVideo(videoId, downloaded);
    const pick = rankedStreams[Number(id)];
    if (pick) playVideo(videoId, pick.stream);
  };
  const onCopyWatchLog = () => void watchLogText(engine ?? "not chosen yet").then((t) => navigator.clipboard.writeText(t)).then(() => flashNotice("Watch log copied", 2000), () => flashNotice("Couldn't copy the watch log", 2500));
  const onRevealScreenshot = () => void api.revealScreenshot().catch(warnFailed("reveal screenshot"));
  const canMpvAudioSub = engine === "mpv" && !castingAway, noop = () => {};

  const partyColumns: OptionColumn[] = canParty
    ? party
      ? [
          { title: "Watch Party", size: "medium", options: [], onSelect: noop, content: <PartyRoomPane party={party} onGo={() => setOptions(null)} autoFocus /> },
          { title: "Settings", size: "medium", options: [], onSelect: noop, content: <PartySettingsPane party={party} link={tv ? undefined : <LinkForm me={profile!} onDone={() => setOptions(null)} />} /> },
        ]
      : [{ title: "Watch Party", titleHidden: true, size: "medium", options: [], onSelect: noop, content: <PartyStart me={profile!} onStart={local ? undefined : startHere} link={tv ? undefined : <LinkForm me={profile!} onDone={() => setOptions(null)} />} /> }]
    : [];

  const lastClassicPanel = useRef<OptionsPanel | null>(null);
  if (options && (options !== "party" || canParty)) lastClassicPanel.current = options;

  if (ytFramed) {
    const ytMenu = tv && (options === "tracks" || options === "speed") ? options : null;
    const ytSpeeds = speedChoices(ytSpeed.speeds, SPEEDS);
    const ytMenuColumns: OptionColumn[] = ytMenu === "tracks"
      ? [
          { title: "What stays in YouTube's player", titleHidden: true, size: "medium", options: [], onSelect: noop, content: <p className="party-lede">{CAPTIONS_NOTE}</p> },
          {
            title: "Captions", value: ytEmbed.captions ?? CAPTIONS_OFF, options: captionChoices(settings?.subtitleLanguage),
            onSelect: (id) => { const captions = id === CAPTIONS_OFF ? null : id; if (captions === ytEmbed.captions) return; const autoplay = !yt.paused; yt.reload(); setYtEmbed({ captions, autoplay }); },
          },
        ]
      : [{ title: "Playback Speed", value: String(ytSpeed.rate), options: party || ytSpeeds.length < 2 ? [] : ytSpeeds.map((r) => ({ id: String(r), label: speedLabel(r) })), empty: party ? SPEED_PARTY_NOTE : SPEED_ONE_NOTE, onSelect: (id) => setRate(Number(id)) }];
    const latestNote = party?.notes.at(-1);
    const message = notice ?? partyHold ?? (latestNote ? (latestNote.system || !latestNote.who ? latestNote.text : `${latestNote.who.name} ${latestNote.text}`) : null);
    const barShown = !ytPlayed || chrome.visible || options === "party" || !!ytMenu || !!message;
    const failed = !ready && (!!error || source.state.status === "failed");
    return (
      <div className="player player-yt" data-nav-scope="" data-engine="youtube" data-chrome={barShown} data-key-focus={keyFocus || undefined} data-options={options === "party" || !!ytMenu} data-started={started} data-buffering={frameSteps.spinner && ready} onPointerMove={() => poke()} onPointerDown={() => poke()}>
        <div className="player-yt-main">
          <div className="player-yt-bar" data-shown={barShown} data-tauri-drag-region={pinned ? undefined : true} {...controlHover}>
            <BackButton className="player-back" onClick={() => void exit()} />
            <p className="player-yt-message t-callout" role="status" aria-live="polite" data-tauri-drag-region={pinned ? undefined : true}>{message}</p>
            {tv && (
              <>
                <IconButton variant="player" label="Captions" title="Captions" aria-pressed={ytMenu === "tracks"} onClick={() => toggleOptions("tracks")}><Captions size={22} /></IconButton>
                {!party && <IconButton variant="player" label={`Speed (${ytSpeed.rate}x)`} title="Speed" aria-pressed={ytMenu === "speed"} onClick={() => toggleOptions("speed")}><Speed size={22} /></IconButton>}
              </>
            )}
            {party && <PartyBadge party={party} onOpen={() => setOptions((o) => (o === "party" ? null : "party"))} />}
            {!fullscreen && !tv && <WindowControls pinned={pinned} />}
          </div>
          {ytBridge.ready && <iframe ref={setYtFrame} className="player-youtube" data-hidden={failed || undefined} src={youtubeEmbed(ytId, { api: true, ...ytEmbed, bridgeOrigin: ytBridge.origin })} title={title} allow="autoplay; encrypted-media; picture-in-picture; fullscreen" allowFullScreen sandbox="allow-scripts allow-same-origin allow-presentation" referrerPolicy="strict-origin-when-cross-origin" />}
          <AnimatePresence>
            {!(ready && (started || ytShown)) && <PlayerStatus key="status" state={source.state} error={error} name={title} steps={steps} backend="YouTube's embedded player" onSettings={openSettingsPage} onRetry={source.retry} />}
          </AnimatePresence>
        </div>
        {canParty && <OptionsOverlay beside open={options === "party"} onClose={() => setOptions(null)} media={media} columns={partyColumns} />}
        {tv && <OptionsOverlay beside open={!!ytMenu} onClose={() => setOptions(null)} media={media} columns={ytMenuColumns} />}
      </div>
    );
  }

  const currentUnwatched = !!current && !local && !episodeState(current, progressById.get(current.id), watchedFraction()).watched;
  const nextUnwatched = !!next && !local && !episodeState(next, progressById.get(next.id), watchedFraction()).watched;
  const statusEpisode = current && !local ? `${episodeCode(current.season, current.episode)}${current.title ? ` · ${current.title}` : ""}` : undefined;
  const volValue = muted ? 0 : Math.min(volume, volumeTop), tipSide = dock ? "top" : "bottom";

  const volumeControl = !systemSound && (
    <div className="player-volume" data-folded={sliderFolded || undefined} data-open={volumeOpen || undefined}>
      <Tip content={muted ? "Unmute" : "Mute"} shortcut={shortcutText("mute")} side={tipSide}>
        <IconButton variant="player" onClick={() => (sliderFolded && touch ? setVolumeOpen((o) => !o) : setMuted((m) => !m))} label={sliderFolded && touch ? "Volume" : muted ? "Unmute" : "Mute"} aria-expanded={sliderFolded && touch ? volumeOpen : undefined}>
          <VolumeIcon size={22} />
        </IconButton>
      </Tip>
      <span className="player-volume-slider">
        <input type="range" min={0} max={volumeTop} step={0.01} value={volValue} data-boost={volumeTop > 1 || undefined} onChange={(e) => { setVolume(Number(e.target.value)); setMuted(false); }} aria-label="Volume" aria-valuetext={`${Math.round(volValue * 100)}%`} style={{ "--value": `${(volValue / volumeTop) * 100}%`, "--unity-frac": volumeTop > 1 ? 1 / volumeTop : undefined } as CSSProperties} />
      </span>
    </div>
  );

  const onMenuOpen = (o: boolean) => { setMoreOpen(o); if (o) setOptions(null); };
  const castControls = (
    <>
      {airplay.available && <Tip content="AirPlay" side={tipSide}><IconButton variant="player" onClick={airplay.pick} label="AirPlay" aria-pressed={airplay.casting}><Tv size={22} /></IconButton></Tip>}
      {chromecast.available && (
        <PlayerMenuButton label="Cast to a TV" tipSide={tipSide} triggerClass={iconButtonClass("player")} pressed={!!chromecast.casting} icon={<Cast size={22} />} onOpenChange={onMenuOpen} sideOffset={dock ? 12 : 6} popupProps={dockMenu}>
          <CastMenuItems chromecast={chromecast} />
        </PlayerMenuButton>
      )}
    </>
  );

  const moreMenu = (more || dock || watchLog || moreItems) && (
    <PlayerMenuButton label="More" tipSide={tipSide} triggerClass={iconButtonClass("player", "player-more")} triggerDataPanel="more" icon={<More size={22} />} onOpenChange={onMenuOpen} sideOffset={dock ? 12 : 6} popupProps={dockMenu}>
      <MoreMenuItems
        showPin={(more || dock) && showPin} pinned={pinned} onTogglePin={togglePin}
        showCrop={(more || dock) && showFill} crop={crop} onCycleCrop={cycleCrop}
        showSleep={dock || phoneMore} sleepLeft={sleep.left} onSleep={() => setOptions("sleep")}
        showParty={phoneMore && canParty && !castingAway} partyMembers={party ? partyMembers : undefined} onParty={() => setOptions("party")}
        showMini={canMini} mini={mini} onToggleMini={toggleMini}
        canShoot={canShoot} shotSaved={shotSaved} onScreenshot={takeScreenshot} onRevealScreenshot={onRevealScreenshot}
        canHandOff={canHandOff} otherPlayers={otherPlayers} onHandOff={handOff}
        watchLog={!!watchLog} onCopyWatchLog={onCopyWatchLog}
      />
    </PlayerMenuButton>
  );

  const fullscreenButton = !tv && isDesktop && (
    <Tip content={fullscreen ? "Exit Full Screen" : "Full Screen"} shortcut={shortcutText("fullscreen")} side={tipSide}>
      <IconButton variant="player" onClick={() => void toggleFullscreen()} label="Fullscreen">{fullscreen ? <ExitFullscreen size={22} /> : <Fullscreen size={22} />}</IconButton>
    </Tip>
  );

  const shuffleButton = type === "series" && !local && (
    <IconButton variant="panel" aria-pressed={shuffling} label="Shuffle" title={shuffling ? "Shuffle is on: episodes in random order. Your progress is left as it is" : "Shuffle episodes"} onClick={toggleShuffle}><Shuffle size={19} strokeWidth={2.1} /></IconButton>
  );
  const layoutSwitch = <Segmented label="Episode layout" value={episodeLayout === "list" ? "list" : "row"} onChange={setEpisodeLayout} options={[{ id: "row", label: "Row", icon: <LayoutRow size={18} /> }, { id: "list", label: "List", icon: <LayoutList size={18} /> }]} />;
  const skipBtn = (dir: "back" | "forward", hover: boolean) => (
    <SkipTransport direction={dir} seconds={seekStep} kick={kicks[dir]} onSkip={() => { seekBy((dir === "back" ? -1 : 1) * seekStep); kick(dir); }} label={`${dir === "back" ? "Back" : "Forward"} ${seekStep} seconds`} title={`${dir === "back" ? "Back" : "Forward"} ${seekStep}s`} shortcut={shortcutText(dir === "back" ? "seekBack" : "seekForward")} {...(hover ? controlHover : {})} />
  );

  const classicPanel = options ?? lastClassicPanel.current;
  const classicOpen = !deskPlayer && !!options && (options !== "party" || canParty);
  const classicColumns = (): OptionColumn[] => {
    switch (classicPanel) {
      case "speed":
        return [
          {
            title: "Playback Speed", value: String(rate), options: SPEEDS.map((r) => ({ id: String(r), label: speedLabel(r) })),
            onSelect: (id) => { setRate(Number(id)); if (!dock) setOptions(null); },
            ...(dock ? { header: <span className="options-value tabular">{speedLabel(rate)}</span>, content: <SpeedLine speeds={SPEEDS} value={rate} onChange={setRate} label={speedLabel} /> } : {}),
          },
          ...(canPin && !dock ? [{ title: "Window", value: pinned ? "pinned" : "normal", options: [{ id: "normal", label: "Normal" }, { id: "pinned", label: "Pinned on top" }], onSelect: (id: string) => { if ((id === "pinned") !== pinner.pinned) togglePin(); } }] : []),
        ];
      case "sleep":
        return [{ title: "Sleep Timer", value: sleep.choice, options: SLEEP_CHOICES.map((c) => (c.id === "episode" && type !== "series" ? { ...c, label: "When this video ends" } : c)), onSelect: (id) => { sleep.set(id as SleepChoice); setOptions(null); } }];
      case "tracks":
        return [
          {
            title: "Audio", size: audioSettingsOpen ? "medium" : "narrow",
            header: canMpvAudioSub ? (dock ? <Segmented label="Audio view" value={audioSettingsOpen ? 1 : 0} onChange={(v) => setAudioSettingsOpen(v === 1)} options={[{ id: 0, label: "Tracks" }, { id: 1, label: "Sound" }]} /> : <Tip content="Audio settings" side="top"><IconButton variant="panel" aria-pressed={audioSettingsOpen} label="Audio settings" onClick={() => setAudioSettingsOpen((v) => !v)}><Cog size={19} strokeWidth={2.1} /></IconButton></Tip>) : undefined,
            content: audioSettingsOpen ? <AudioSettings delay={audioDelay} onDelay={changeAudioDelay} /> : undefined,
            value: audioValue, options: audioOptions, onSelect: tracks.selectAudio,
          },
          {
            title: "Subtitles", size: subSettingsOpen ? "medium" : "narrow",
            header: dock ? <Segmented label="Subtitles view" value={subSettingsOpen ? 1 : 0} onChange={(v) => setSubSettingsOpen(v === 1)} options={[{ id: 0, label: "Tracks" }, { id: 1, label: "Style" }]} /> : <Tip content="Subtitle settings" side="top"><IconButton variant="panel" aria-pressed={subSettingsOpen} label="Subtitle settings" onClick={() => setSubSettingsOpen((v) => !v)}><Cog size={19} strokeWidth={2.1} /></IconButton></Tip>,
            content: subSettingsOpen ? <SubtitleSettings style={subStyle} onChange={onSubStyleChange} delay={subDelay} onDelay={changeSubDelay} onStepLine={canMpvAudioSub ? (by) => void stepLine(by) : undefined} second={canMpvAudioSub ? { on: secondSubtitles, onChange: (on) => setPrefs({ secondSubtitles: on }) } : undefined} canPosition={engine === "mpv"} look={dock ? "studio" : "rows"} /> : undefined,
            value: tracks.subId, options: subOptions, onSelect: onSelectSub, empty: tracks.subtitlesLoading ? "Loading…" : undefined,
          },
          ...(canMpvAudioSub && secondSubtitles ? [{ title: "Second Subtitles", size: "narrow" as const, value: tracks.secondId, options: tracks.subtitles, onSelect: (id: string) => void tracks.selectSecond(id), empty: tracks.subtitlesLoading ? "Loading…" : undefined }] : []),
        ];
      case "party": return partyColumns;
      case "episodes":
        return local
          ? [{ title: "In this folder", size: "wide", value: videoId, options: folderItems, onSelect: (id) => { if (id !== videoId) { setOptions(null); playVideo(id); } } }]
          : dock && meta
            ? [{ title: "Episodes", size: "wide", titleHidden: true, options: [], onSelect: noop, content: <EpisodeMenu meta={meta} seasons={seasonGroups.map((g) => ({ id: g.id, label: g.label }))} season={shownSeason} onSeason={setPickSeason} episodes={shownEpisodes} numbers={order?.number} playing={videoId} progress={progressById} still={(v) => stillFor(v.id) ?? v.thumbnail} header={shuffleButton} onPlay={(id) => { setOptions(null); pickEpisode(id); }} /> }]
            : episodeLayout === "list" || !meta
              ? [
                  { title: "Seasons", value: String(shownSeason), options: seasonGroups.map((g) => ({ id: String(g.id), label: g.label })), onSelect: (id) => setPickSeason(Number(id)) },
                  { title: "Episodes", size: "wide", header: meta && <>{layoutSwitch}{shuffleButton}</>, value: videoId, options: episodeItems, onSelect: (id) => id !== videoId && pickEpisode(id) },
                ]
              : [{
                  title: "Episodes", size: "full", titleHidden: true, options: [], onSelect: noop,
                  header: <div className="episode-rail-head"><Dropdown label="Season" size="large" value={String(shownSeason)} onChange={(id) => setPickSeason(Number(id))} options={seasonGroups.map((g) => ({ value: String(g.id), label: g.label }))} />{layoutSwitch}{shuffleButton}</div>,
                  content: <EpisodeRail meta={meta} episodes={shownEpisodes} numbers={order?.number} playing={videoId} progress={progressById} still={(v) => stillFor(v.id) ?? v.thumbnail} onPlay={(id) => { setOptions(null); pickEpisode(id); }} />,
                }];
      case "sources":
        return [{ title: "Sources", size: "wide", header: <div className="source-controls"><SourceFilterBar f={sourceFilters} tv={tv} note={hiddenSources > 0 ? `${hiddenSources} more hidden by Settings → Sources` : undefined} /></div>, value: currentSource, options: sourceOptions, empty: sourcesEmpty, onSelect: onSelectSource }];
      default: return [];
    }
  };

  const tapSide = (e: React.MouseEvent<HTMLDivElement>) => {
    const third = e.currentTarget.clientWidth / 3, x = e.nativeEvent.offsetX;
    return x < third ? "back" : x > third * 2 ? "forward" : null;
  };

  return (
    <div
      className="player" data-nav-scope="" data-engine={engine ?? undefined} data-fill={fill || undefined}
      data-fullscreen={fullscreen || tv || undefined} data-mini={mini || undefined} data-buffering={frameSteps.spinner && ready}
      data-chrome={chromeVisible} data-instant={chrome.instant} data-key-focus={keyFocus || undefined}
      data-options={!!options} data-options-instant={optionsByKey} data-dock={dock || undefined}
      data-desk-player={deskPlayer || undefined} data-tv-player={(deskPlayer && tv) || undefined}
      data-desk-sheet={deskPlayer && options ? options : undefined} data-zoomed={zoomed || undefined}
      style={zoomed ? ({ "--pz": dockZoom } as CSSProperties) : undefined} data-started={started}
      onPointerMove={() => poke()} onPointerDown={() => poke()}
    >
      {engine === "html" && <video ref={setVideoEl} className="player-video" playsInline style={subtitleCueVars(subStyle)} />}
      <div
        className="player-surface"
        onPointerDown={(e) => { chromeAtPress.current = chrome.visible; pinch.onPointerDown(e); hold.handlers.onPointerDown(e); swipe.handlers.onPointerDown(e); }}
        onPointerMove={(e) => { pinch.onPointerMove(e); hold.handlers.onPointerMove(e); swipe.handlers.onPointerMove(e); }}
        onPointerUp={(e) => { pinch.onPointerUp(e); hold.handlers.onPointerUp(); swipe.handlers.onPointerUp(e); }}
        onPointerCancel={(e) => { pinch.onPointerCancel(e); hold.handlers.onPointerCancel(); swipe.handlers.onPointerCancel(e); }}
        onPointerLeave={hold.handlers.onPointerLeave}
        onClick={(e) => {
          const held = hold.swallowClick();
          if (swipe.swallowClick() || held) return;
          if (touch) {
            const side = tapSide(e), now = performance.now();
            const activeChain = touchChain.current && now < touchChain.current.until ? touchChain.current : null;
            if (side && (activeChain?.side === side || e.detail >= 2)) {
              seekBy((side === "back" ? -1 : 1) * seekStep); kick(side); touchChain.current = { side, until: now + 900 };
              if (activeChain?.side !== side) { if (chromeBeforeTap.current) poke(true, "double tap"); else hideChrome("double tap"); }
              return;
            }
            touchChain.current = null;
            if (e.detail <= 1) chromeBeforeTap.current = chromeAtPress.current;
          }
          if (!touch && settings?.clickAction !== "controls") {
            window.clearTimeout(clickTimer.current);
            clickTimer.current = window.setTimeout(() => { clickTimer.current = undefined; togglePlay(); }, CLICK_PAUSE_DELAY_MS);
            return;
          }
          if (chromeAtPress.current) hideChrome("tap"); else poke(false, "tap");
        }}
        onDoubleClick={(e) => {
          window.clearTimeout(clickTimer.current); clickTimer.current = undefined;
          const side = touch ? tapSide(e) : null;
          if (side) {
            const now = performance.now();
            if (touchChain.current && now < touchChain.current.until && touchChain.current.side === side) return;
            seekBy((side === "back" ? -1 : 1) * seekStep); kick(side); touchChain.current = { side, until: now + 900 };
            return;
          }
          if (!isDesktop) return cycleCrop();
          if (pinner.pinned) return;
          if (miniPlayer.mini) return void miniPlayer.leave();
          void toggleFullscreen();
        }}
        onWheel={(e) => {
          const wheel = settings?.wheelAction ?? "volume";
          if (wheel === "none" || (wheel === "volume" && systemSound)) return;
          if (wheel === "seek") seekBy(-Math.sign(e.deltaY) * seekStep);
          else { stepVolume(-Math.sign(e.deltaY) * 0.05); setMuted(false); }
          poke(true, "wheel");
        }}
      />

      <AnimatePresence>
        {!(ready && started) && (
          <PlayerStatus
            key="status" state={source.state} error={ytOutside ? "On Android, YouTube videos play in YouTube." : error}
            logo={art.logo} logos={art.logos} artPending={art.pending} name={link ? title : meta?.name} episode={statusEpisode}
            background={art.background} steps={steps}
            backend={engine === "html" ? "built-in" : engine === "youtube" ? "YouTube's embedded player" : (engine ?? "not chosen yet")}
            onSources={link || local ? undefined : () => setOptions("sources")} onSettings={openSettingsPage} onRetry={source.retry}
            onFix={!ytOutside && nextFix ? runPlaybackFix : undefined} fixLabel={nextFix ? `Fix Playback · ${nextFix.label}` : undefined}
            diagnosisNote={diagnosis && diagnosis.kind !== "unknown" ? diagnosis.summary : undefined}
            onYouTube={ytOutside ? () => void api.openExternal(youtubeUrl(ytOutside)) : undefined}
          />
        )}
      </AnimatePresence>

      {torrentNotice && !leaving && (
        <Suspense fallback={null}>
          <TorrentNotice onPlay={() => source.answerNotice(true)} onCancel={() => { source.answerNotice(false); void exit(); }} onSettings={tv ? undefined : () => { source.answerNotice(false); openSettingsPage("sources"); }} />
        </Suspense>
      )}

      {airplay.casting && <CastingPanel art={meta?.background} icon={<Tv size={40} />} title="Playing on AirPlay" hint="To watch here again, choose this computer in the AirPlay list." action={<Button variant="glass" onClick={airplay.pick}>AirPlay</Button>} />}
      {chromecast.casting && <CastingPanel art={meta?.background} icon={<Cast size={40} />} title={`Playing on ${chromecast.casting.name}`} hint="The controls here play, pause and skip on the TV." action={<Button variant="glass" onClick={chromecast.stop}>Stop Casting</Button>} />}

      <div className="player-top-stack">
        {hold.held && <div className="player-hold-speed t-callout tabular" role="status"><HoldChevrons /> {holdSpeed}x</div>}
        {party && ready && started && <PartyHold party={party} videoId={videoId} />}
        {notice && <div className="player-notice t-callout">{notice}</div>}
      </div>
      {stallPrompt && !notice && (
        <div className="stall-prompt" role="status">
          <span className="stall-prompt-text t-callout">Stream is buffering</span>
          <Button size="sm" variant="primary" onClick={switchStalledSource}>Try Next Source</Button>
          <Button size="sm" variant="glass" onClick={() => setOptions("sources")}>Sources</Button>
          <IconButton variant="plain" className="stall-prompt-dismiss" onClick={() => { setStallDismissed(true); setStallPrompt(false); }} label="Dismiss"><Close size={15} /></IconButton>
        </div>
      )}
      {party && <PartyNotes party={party} />}

      {deskPlayer ? (
        <DeskPlayerChrome
          type={type} metaId={metaId} title={title} current={current} local={local} link={link} ytId={ytId} tv={tv} pad={pad}
          skipActive={!!skip.active} pinned={pinned} fullscreen={fullscreen || tv} isDesktop={isDesktop && !tv}
          ready={ready} started={started} paused={paused} spinner={frameSteps.spinner} chromeVisible={chromeVisible} options={options}
          onExit={() => void exit()} onTogglePlay={togglePlay} seekStep={seekStep} kicks={kicks}
          onSeekBack={() => { seekBy(-seekStep); kick("back"); }} onSeekForward={() => { seekBy(seekStep); kick("forward"); }}
          media={media} seekTrack={seekTrack} livePreview={livePreview} segments={skip.segments} onSeekTo={seekTo} onScrubChange={onScrubChange}
          timeDisplay={timeDisplay} playRate={playRate} onCycleClock={cycleClock} steppingFps={frameSteps.stepping ? (fps ?? DEFAULT_FPS) : null}
          sleepLeft={sleep.left} systemVolume={systemSound} volume={volume} volumeTop={volumeTop} muted={muted}
          onVolume={(v) => { setVolume(v); setMuted(false); }} onToggleMute={() => setMuted((m) => !m)}
          brightnessAvailable={brightness.available} brightnessLevel={brightness.level} onBrightness={brightness.set}
          airplay={airplay} chromecast={chromecast} canMini={canMini} mini={mini} onToggleMini={toggleMini}
          canPin={canPin} onTogglePin={togglePin} showFill={showFill} crop={crop} onCycleCrop={cycleCrop}
          touchLockAvailable={touchLock.available} onTouchLock={touchLock.lock} onToggleFullscreen={() => void toggleFullscreen()}
          canShoot={canShoot} shotSaved={shotSaved} onScreenshot={takeScreenshot} onRevealScreenshot={onRevealScreenshot}
          canHandOff={canHandOff} otherPlayers={otherPlayers} onHandOff={handOff} watchLog={!!watchLog} onCopyWatchLog={onCopyWatchLog}
          onMoreOpenChange={(o) => { setMoreOpen(o); if (o) setOptions(null); }}
          rate={rate} inParty={inParty} canParty={canParty} castingAway={castingAway} partyMembers={partyMembers}
          partyBadge={party ? <PartyBadge party={party} onOpen={() => setOptions("party")} /> : undefined}
          next={next} onPlayNext={() => next && playVideo(next.id)} onOpenSheet={(s) => setOptions((curr) => (curr === s ? null : s))} controlHover={controlHover}
        />
      ) : (
        <>
          <div ref={topBar} className="player-top" data-tauri-drag-region={pinned ? undefined : true} {...controlHover}>
            <BackButton className="player-back" onClick={() => void exit()} />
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
                {party && <PartyBadge party={party} onOpen={() => setOptions("party")} />}
                {!dock && volumeControl}
                {!dock && castControls}
                {showPin && !more && !dock && (
                  <Tip content={pinned ? "Unpin window" : "Pin window on top"} shortcut={shortcutText("pinWindow")} side="bottom">
                    <IconButton variant="player" onClick={togglePin} label="Pin window" aria-pressed={pinned}>{pinned ? <Pinned size={22} /> : <Pin size={22} />}</IconButton>
                  </Tip>
                )}
                {showFill && !more && !dock && (
                  <Tip content={`${cropModeLabel(crop)} (next: ${cropModeLabel(nextCrop)})`} shortcut={shortcutText("fill")} side="bottom">
                    <IconButton variant="player" onClick={cycleCrop} label={`Crop: ${cropModeLabel(crop)}`} data-crop={crop}>
                      {crop === "fit" ? <CropFit size={22} /> : crop === "bars" ? <CropBars size={22} /> : <CropFill size={22} />}
                    </IconButton>
                  </Tip>
                )}
                {!dock && moreMenu}
                {!dock && fullscreenButton}
                {touchLock.available && <Tip content="Lock screen" side="bottom"><IconButton variant="player" onClick={touchLock.lock} label="Lock screen"><Lock size={22} /></IconButton></Tip>}
                {!tv && !isDesktop && (
                  <IconButton variant="player" onClick={cycleCrop} label={`Crop: ${cropModeLabel(crop)}`} data-crop={crop} title={`${cropModeLabel(crop)} (next: ${cropModeLabel(nextCrop)})`}>
                    {fill ? <ExitFullscreen size={22} /> : <Fullscreen size={22} />}
                  </IconButton>
                )}
              </div>
              {!fullscreen && !tv && <WindowControls pinned={pinned} />}
            </div>
          </div>

          {ready && started && (
            <div className="player-center">
              {skipBtn("back", !dock)}
              {dock ? (
                <span className="player-center-gap">{frameSteps.spinner && <Spinner className="player-spinner" size="52px" label="Buffering" />}</span>
              ) : (
                <Tip content={paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top" sideOffset={10}>
                  <IconButton variant="transport" className="player-transport-main" onClick={togglePlay} label={paused ? "Play" : "Pause"} {...controlHover}>
                    {frameSteps.spinner ? <Spinner className="player-spinner" size="52px" label="Buffering" /> : (
                      <SwapIcon state={paused ? "play" : "pause"}>{paused ? <Play className="player-play-glyph" size="64px" fill="currentColor" strokeWidth={0} /> : <Pause size="64px" fill="currentColor" strokeWidth={0} />}</SwapIcon>
                    )}
                  </IconButton>
                </Tip>
              )}
              {skipBtn("forward", !dock)}
            </div>
          )}

          {frameSteps.stepping && <FrameLabel media={media} fps={fps ?? DEFAULT_FPS} />}

          <div className="player-bottom" {...controlHover}>
            {dock && <div className="player-title">{current && <span className="player-title-episode">{heading}</span>}<span className="player-title-name">{current ? title : heading}</span></div>}
            <div className="player-timeline" inert={!started || undefined}>
              <Scrubber media={media} previews={seekTrack} livePreview={livePreview} span={skip.segments?.intro} segments={skip.segments} active={chromeVisible && (!options || dock)} onSeek={seekTo} onScrubChange={onScrubChange} />
              {sleep.left != null && <span className="player-sleep tabular" role="timer" aria-label={`Sleep timer: ${sleepLabel(sleep.left)} left`}><Moon size={16} />{sleepLabel(sleep.left)}</span>}
              <PlayerClock media={media} display={timeDisplay} rate={inParty ? 1 : playRate} onCycle={cycleClock} fps={frameSteps.stepping ? (fps ?? DEFAULT_FPS) : null} active={chromeVisible && (!options || dock)} />
            </div>
            {dock ? (
              <div ref={actionRow} className="player-dock">
                <div className="player-dock-group">
                  <Tip content={paused ? "Play" : "Pause"} shortcut={shortcutText("playPause")} side="top">
                    <IconButton variant="player" onClick={togglePlay} label={paused ? "Play" : "Pause"}><SwapIcon state={paused ? "play" : "pause"}>{paused ? <Play size={24} fill="currentColor" strokeWidth={0} /> : <Pause size={24} fill="currentColor" strokeWidth={0} />}</SwapIcon></IconButton>
                  </Tip>
                  {volumeControl}
                </div>
                <div className="player-dock-group">
                  {next && <Tip content={local ? "Next video" : "Next episode"} shortcut={shortcutText("nextEpisode")} side="top"><IconButton variant="player" onClick={() => playVideo(next.id)} label={local ? "Next video" : "Next Episode"}><SkipForward size={22} fill="currentColor" /></IconButton></Tip>}
                  {type === "series" && <DockPanelButton panel="episodes" open={options} label={local ? "In this folder" : "Episodes"} title={local ? "In this folder" : "Episodes"} shortcut={shortcutText("episodes")} onOpen={() => setOptions("episodes")} onClose={() => setOptions(null)}><Episodes size={22} /></DockPanelButton>}
                  {!ytId && <DockPanelButton panel="tracks" open={options} label="Subtitles & Audio" title="Subtitles & audio" shortcut={shortcutText("tracks")} onOpen={(el) => openOptions("tracks", el)} onClose={() => setOptions(null)}><Captions size={22} /></DockPanelButton>}
                  {!party && <DockPanelButton panel="speed" open={options} label={`Speed (${rate}x)`} title={`Speed (${rate}x)`} shortcut={shortcutText("speed")} onOpen={(el) => openOptions("speed", el)} onClose={() => setOptions(null)}><Speed size={22} /></DockPanelButton>}
                  {!link && !local && <DockPanelButton panel="sources" open={options} label="Sources" title="Sources" shortcut={shortcutText("sources")} onOpen={() => setOptions("sources")} onClose={() => setOptions(null)}><Sources size={22} /></DockPanelButton>}
                  {canParty && !castingAway && <DockPanelButton panel="party" open={options} label={party ? `Watch Party (${partyMembers})` : "Watch Party"} title={party ? `Watch Party (${partyMembers})` : "Watch Party"} onOpen={() => setOptions("party")} onClose={() => setOptions(null)}><WatchParty size={22} /></DockPanelButton>}
                  {castControls}{moreMenu}{fullscreenButton}
                </div>
              </div>
            ) : (
              <div ref={actionRow} className="player-actions" data-labels={barFit.labels}>
                {!party && <ActionButton icon={<Speed size={22} />} label={`Speed (${rate}x)`} glyph={pad("speed")} onClick={(el) => openOptions("speed", el)} />}
                {!phoneMore && <ActionButton icon={<Moon size={22} />} label="Sleep Timer" onClick={() => setOptions("sleep")} />}
                {type === "series" && <ActionButton icon={<Episodes size={22} />} label={local ? "In this folder" : "Episodes"} glyph={pad("episodes")} onClick={() => setOptions("episodes")} />}
                {!ytId && <ActionButton icon={<Captions size={22} />} label="Subtitles & Audio" glyph={pad("tracks")} onClick={(el) => openOptions("tracks", el)} />}
                {!link && !local && <ActionButton icon={<Sources size={22} />} label="Sources" glyph={pad("sources")} onClick={() => setOptions("sources")} />}
                {!phoneMore && canParty && !castingAway && <ActionButton icon={<WatchParty size={22} />} label={party ? `Watch Party (${partyMembers})` : "Watch Party"} onClick={() => setOptions("party")} />}
                {next && <ActionButton icon={<SkipForward size={22} fill="currentColor" />} label={local ? "Next video" : "Next Episode"} glyph={skip.active ? null : pad("skipOrNext", "nextEpisode")} onClick={() => playVideo(next.id)} />}
              </div>
            )}
          </div>
        </>
      )}

      {deskPlayer && frameSteps.stepping && <FrameLabel media={media} fps={fps ?? DEFAULT_FPS} />}

      {sleep.warning && !sleep.asleep && (
        <div className="sleep-prompt" role="alertdialog" aria-label="Sleep timer">
          <span className="sleep-prompt-text"><Moon size={18} /> Stopping in {sleepLabel(sleep.left ?? 0)}</span>
          <Button size="sm" variant="primary" onClick={sleep.extend}>+15 min</Button>
          <Button size="sm" variant="glass" onClick={sleep.cancel}>Cancel</Button>
        </div>
      )}
      {sleep.asleep && (
        <div ref={sleepEndedRef} className="sleep-ended" role="dialog" aria-modal="true" aria-label="Sleep timer ended" tabIndex={-1} data-layer="">
          <Moon size={32} />
          <p className="sleep-ended-title">Sleep timer ended</p>
          <Button variant="primary" autoFocus onClick={() => { sleep.wake(); void videoRef.current?.play(); }}><Play size={17} fill="currentColor" /> Resume</Button>
        </div>
      )}

      {deskPlayer ? (
        <DeskPlayerSheets
          media={media} options={options} instant={optionsByKey} onClose={closeOptions}
          speeds={SPEEDS} rate={rate} onRate={setRate} speedLabel={speedLabel}
          type={type} sleepChoice={sleep.choice} onSleepChoice={sleep.set}
          audioOptions={audioOptions} audioValue={audioValue} onSelectAudio={tracks.selectAudio}
          canAudioSettings={canMpvAudioSub} audioSettingsOpen={audioSettingsOpen} onToggleAudioSettings={() => setAudioSettingsOpen((v) => !v)}
          audioDelay={audioDelay} onAudioDelay={changeAudioDelay}
          subOptions={subOptions} subValue={tracks.subId} onSelectSub={onSelectSub} subsLoading={tracks.subtitlesLoading}
          subSettingsOpen={subSettingsOpen} onToggleSubSettings={() => setSubSettingsOpen((v) => !v)}
          subStyle={subStyle} onSubStyleChange={onSubStyleChange} subDelay={subDelay} onSubDelay={changeSubDelay}
          onStepLine={canMpvAudioSub ? (by) => void stepLine(by) : undefined}
          secondSubtitles={canMpvAudioSub && secondSubtitles}
          onSecondSubtitlesChange={canMpvAudioSub ? (on) => setPrefs({ secondSubtitles: on }) : undefined}
          secondSubValue={tracks.secondId} onSelectSecondSub={canMpvAudioSub ? (id) => void tracks.selectSecond(id) : undefined}
          canPosition={engine === "mpv"} local={local} meta={meta}
          seasonGroups={seasonGroups.map((g) => ({ id: g.id, label: g.label, count: g.videos.length }))}
          shownSeason={shownSeason} onSeason={setPickSeason} episodes={shownEpisodes} numbers={order?.number}
          playing={videoId} progress={progressById} still={(v) => stillFor(v.id) ?? v.thumbnail}
          onPlayEpisode={(id) => (local ? playVideo(id) : pickEpisode(id))} folderItems={folderItems}
          shuffling={shuffling} onToggleShuffle={toggleShuffle} sourceFilters={sourceFilters} hiddenSources={hiddenSources}
          sourceOptions={sourceOptions} currentSource={currentSource} sourcesEmpty={sourcesEmpty} onSelectSource={onSelectSource}
          canParty={canParty} partyPanel={canParty && <DeskPartyPanel party={party} me={profile!} onStart={local ? undefined : startHere} link={!tv} onClose={() => setOptions(null)} />}
        />
      ) : (
        <OptionsOverlay
          key={classicPanel ?? "none"}
          open={classicOpen}
          dockedTo={dock && classicPanel ? (classicPanel === "sleep" ? "more" : classicPanel) : undefined}
          live={classicPanel === "tracks" && form !== "phone" && (audioSettingsOpen || subSettingsOpen)}
          foreground={classicPanel === "tracks" && subSettingsOpen ? <SubtitlePreview style={subStyle} media={media} /> : undefined}
          onClose={classicPanel === "tracks" ? closeOptions : () => setOptions(null)}
          media={media}
          columns={classicColumns()}
        />
      )}

      {touch && !tv && <VolumeHud volume={Math.min(volume, volumeTop)} max={volumeTop} muted={muted} ping={volumePing} media={media} side="right" held={swipe.active === "right"} />}
      {brightness.available && <BrightnessHud level={brightness.level ?? 0} held={swipe.active === "left"} media={media} />}

      <SkipButton active={started ? skip.active : null} onSkip={skip.skipActive} onCancel={skip.cancelCountdown} chromeVisible={chromeVisible} countdown={skip.countdown} paused={paused} onCountdownEnd={skip.finishCountdown} glyph={showNextUp ? null : pad("skipOrNext", "nextEpisode")} />

      <AnimatePresence>
        {showNextUp && next && (
          <motion.div className="next-up" initial={{ opacity: 0, transform: "translateX(24px)" }} animate={{ opacity: 1, transform: "translateX(0px)" }} exit={{ opacity: 0, transform: "translateX(24px)", transition: { duration: 0.18, ease: ease.out } }} transition={{ duration: 0.3, ease: ease.drawer }}>
            <div className="next-up-still" data-unwatched={nextUnwatched || undefined}><Img src={stillFor(next.id) ?? next.thumbnail ?? meta?.background} alt="" /></div>
            <div className="next-up-text">
              <span className="next-up-kicker">{(ended || creditsRoll) && stillWatching ? "Are you still watching?" : local ? "Up Next" : `Up Next · ${episodeCode(next.season, next.episode)}`}</span>
              {skipped.length > 0 && !((ended || creditsRoll) && stillWatching) && <span className="next-up-skipping">Skipping filler: {skipped.length === 1 ? `episode ${skipped[0].episode}` : `episodes ${skipped[0].episode}–${skipped[skipped.length - 1].episode}`}</span>}
              <span className="next-up-title">{next.title}</span>
              <div className="next-up-actions">
                <Button variant="primary" className="next-up-play" title={withShortcut("Play next episode", "nextEpisode")} onClick={() => { resetAutoplay(); playVideo(next.id); }}>
                  {autoAdvancing && <span className="next-up-countdown" data-paused={countdownPaused} style={{ animationDuration: `${countdown}s` }} />}
                  {pad("skipOrNext", "nextEpisode") ?? <Play size={16} fill="currentColor" />} {(ended || creditsRoll) && stillWatching ? "Keep Watching" : "Play Now"}
                </Button>
                <IconButton variant="glass" className="next-up-dismiss" onClick={() => setNextDismissed(true)} label="Dismiss"><Close size={16} /></IconButton>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>

      {ended && !showNextUp && !castingAway && !sleep.asleep && !ytFramed && (
        <div className="player-ended-card" role="region" aria-label="Playback finished">
          <span className="player-ended-kicker">Finished</span>
          <span className="player-ended-title">{heading || title}</span>
          <div className="player-ended-actions">
            <Button variant="primary" size="sm" onClick={() => { setEnded(false); seekTo(0); void videoRef.current?.play().catch(() => {}); }}><Reset size={15} /> Replay</Button>
            <Button variant="glass" size="sm" onClick={() => void exit()}>Back to Title</Button>
          </div>
        </div>
      )}

      <PlayerPauseScreen
        meta={meta} videoId={videoId} media={media} unwatched={currentUnwatched}
        onSelectPerson={(person) => { if (person.tmdbId != null) void exit().then(() => navigate({ name: "person", id: person.tmdbId!, title: person.name })); }}
        state={{
          engine, playing: ready && started, paused, ended, buffering, controls: chromeVisible,
          layer: !!options || moreOpen || nativeMenu || !!sourceMenu || torrentNotice || sleep.warning || sleep.asleep,
          nextUp: showNextUp, notice: !!notice || (!!party && (party.notes.length > 0 || party.knockers.length > 0 || !!partyHoldText(party, videoId))),
          casting: castingAway, stepping: frameSteps.stepping,
        }}
      />
      <PlayerRatingPrompt meta={meta} type={type} metaId={metaId} videoId={videoId} state={{ ended, nextUp: showNextUp, follower: !!party && party.hostId !== party.me, local, link: isLinkId(metaId), shuffle: shuffled || shuffling }} />

      {party && (party.reactions?.length ?? 0) > 0 && (
        <div className="party-reactions-stage" aria-live="polite" aria-label="Party reactions">
          {(party.reactions ?? []).map((r) => (
            <span key={r.id} className="party-reaction-float">
              <span className="party-reaction-emoji" aria-hidden>{r.emoji}</span>
              {r.who?.name && <span className="party-reaction-who">{r.who.name}</span>}
            </span>
          ))}
        </div>
      )}

      {sourceMenu && (
        <TvSourceMenu
          anchor={sourceMenu.anchor}
          onClose={() => { setSourceMenu(null); sourceMenu.anchor.focus({ preventScroll: true }); }}
          onInfo={() => { setSourceMenu(null); showSourceInfoRef.current(sourceMenu.r, sourceMenu.anchor); }}
          onPlay={() => { setSourceMenu(null); if (streamKey(sourceMenu.r) !== currentKey) playVideo(videoId, sourceMenu.r.stream); }}
        />
      )}
      {sourceInfo.panel}
      {touchLock.locked && <TouchLockLayer onUnlock={() => { touchLock.unlock(); poke(false, "unlocked"); }} />}
    </div>
  );
}

const CastingPanel = ({ art, icon, title, hint, action }: { art?: string; icon: ReactNode; title: string; hint: string; action: ReactNode }) => (
  <div className="player-casting">
    {art && <Img className="player-status-bg" src={art} alt="" />}
    <div className="player-casting-content">
      <div className="player-casting-head">{icon}<p className="t-title2">{title}</p><p className="t-callout player-casting-hint">{hint}</p></div>
      <div className="player-casting-gap" aria-hidden />
      <div className="player-casting-action">{action}</div>
    </div>
  </div>
);

const ActionButton = ({ icon, label, glyph, onClick }: { icon: ReactNode; label: string; glyph?: ReactNode; onClick: (el: HTMLButtonElement) => void }) => (
  <button className="player-action pressable" onClick={(e) => onClick(e.currentTarget)} aria-label={label} title={label}>{icon}<span aria-hidden>{label}</span>{glyph}</button>
);

const DockPanelButton = ({ panel, open, label, title, shortcut, onOpen, onClose, children }: { panel: string; open: string | null; label: string; title: string; shortcut?: string | null; onOpen: (el: HTMLButtonElement) => void; onClose: () => void; children: ReactNode }) => {
  const isOpen = open === panel;
  return (
    <Tip content={title} shortcut={shortcut} side="top" disabled={isOpen}>
      <IconButton variant="player" data-panel={panel} aria-haspopup="dialog" aria-expanded={isOpen} label={label} onClick={(e) => (isOpen ? onClose() : onOpen(e.currentTarget))}>{children}</IconButton>
    </Tip>
  );
};

const pinHintSeen = () => { try { return !!localStorage.getItem(PIN_HINT); } catch { return false; } };
const savedVolume = () => {
  if (systemVolume) return 1;
  const v = Number(localStorage.getItem("polar.volume") ?? 1);
  return Number.isFinite(v) ? Math.min(Math.max(...MAX_VOLUMES), Math.max(0, v)) : 1;
};

function useLasting<T>(value: T | null, ms: number): T | null {
  const [lasting, setLasting] = useState<T | null>(null);
  useEffect(() => {
    if (value == null) return setLasting(null);
    const t = window.setTimeout(() => setLasting(value), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return value == null ? null : lasting === value ? lasting : null;
}

const HoldChevrons = () => (
  <svg className="player-hold-chevrons" width={16} height={16} viewBox="0 0 16 16" fill="none" aria-hidden>
    <path className="player-hold-c1" d="M3.25 3.75 7.75 8l-4.5 4.25" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
    <path className="player-hold-c2" d="M8.5 3.75 13 8l-4.5 4.25" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
  </svg>
);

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
