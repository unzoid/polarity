import { ORIGINAL_LANGUAGE, PREFERRED_LANGUAGES, SAME_AS_OTHERS } from "../playback/languages";
import { LIMIT_STEPS } from "../catalog/ageRating";
import { enBundle, getLocaleInfo, resolveLocale, SUPPORTED_LOCALES, t, type MessageBundle, type PlainKey } from "../i18n";
import { formatLanguageName, formatNumber } from "../i18n/format";
import { osName } from "../platform/device";
import { CROP_MODES, cropModeLabel } from "./cropMode";
import { MAX_VOLUMES } from "../playback/volume";
import type { Prefs } from "./prefs";
import type { Settings } from "../types";
import type { PageId } from "./pages";

/**
 * Every setting once (critique H15, M27): where it lives, what it is called, how it is changed.
 * The settings search, the desktop rows (components/settings/SettingRow.tsx) and TV
 * (tv/TvSettings.tsx) all read it, so they can't disagree on choices, ranges or defaults.
 *
 * An entry without `bind` is a row the page draws itself (a form, a list, a button); it is
 * here so search finds it. An entry with `bind` and `control` can be drawn from this alone.
 */

export type Value = string | number | boolean;
export type Choice<V extends Value = Value> = { value: V; label: string };

export type Bind =
  /** Synced settings. `fallback` stands in for a missing (older) value. */
  | { store: "settings"; key: keyof Settings; fallback: Value }
  /** Prefs (this device or the profile, see prefs.ts); always filled in from DEFAULTS. */
  | { store: "prefs"; key: keyof Prefs };

export type Control =
  | { kind: "toggle" }
  /** `choices` as a function gets the current value (to list a language that isn't in the list). */
  | { kind: "choice"; choices: Choice[] | ((current: Value) => Choice[]) }
  | {
      kind: "number";
      min: number;
      max: number;
      step?: number;
      readonly unit?: string;
      /** What 0 means ("Never", "Don't"). */
      readonly zero?: string;
      /** Shown = stored × scale (a 0-1 volume shown as percent). */
      scale?: number;
      /** TV steps through the range this far apart (left and right are slow on a remote). */
      tvStep?: number;
      /** How TV names a value; default "8 sec", "50%". */
      label?: (n: number) => string;
    };

export type SettingDef = {
  /** Unique; the stored key when there is one. Search results and rows meet on it (`data-setting`). */
  id: string;
  page: PageId;
  /** Translation key for the row's title. */
  readonly titleKey: PlainKey;
  /** Optional translation key for localized search keywords. */
  readonly keywordsKey?: PlainKey;
  /** The row's title on its desktop page (localized dynamically). */
  readonly title: string;
  /** English fallback title for bilingual settings search. */
  readonly englishTitle: string;
  readonly caption?: string;
  /** The control's accessible name, when the title alone is too short ("Audio"). */
  readonly controlLabel?: string;
  /** Extra English fallback words the search matches. */
  keywords?: string;
  bind?: Bind;
  control?: Control;
  /** Queries a change makes stale (filters run in Rust when sources are fetched, …). */
  invalidates?: string[][];
  /** The row's label in TV mode, if TV shows it. */
  readonly tv?: string;
};

const SOURCES_STALE = [["streams"]];

function englishOf(key: PlainKey): string {
  const val = (enBundle as MessageBundle)[key];
  return typeof val === "string" ? val : t(key);
}

/** "Default"/"Off" first, then languages (plus the current one if it isn't in the list). */
export function languageChoices(current: Value, none: string): Choice[] {
  const code = String(current ?? "");
  const codes = code && !PREFERRED_LANGUAGES.includes(code) ? [code, ...PREFERRED_LANGUAGES] : PREFERRED_LANGUAGES;
  return [{ value: "", label: none }, ...codes.map((c) => ({ value: c, label: formatLanguageName(c) ?? c }))];
}

const ownLanguage = (current: Value) => {
  const code = String(current ?? "");
  return code === SAME_AS_OTHERS || code === ORIGINAL_LANGUAGE ? "" : code;
};

const originalChoice = (): Choice => ({ value: ORIGINAL_LANGUAGE, label: t("settings.subtitles.originalLanguage") });
const sameChoice = (): Choice => ({ value: SAME_AS_OTHERS, label: t("settings.subtitles.sameAsOthers") });

function audioChoices(current: Value): Choice[] {
  const [none, ...languages] = languageChoices(ownLanguage(current), t("common.default"));
  return [none, originalChoice(), ...languages];
}

const ANIME_AUDIO_PINNED = ["ja", "en", "zh", "ko"];

function animeAudioChoices(current: Value): Choice[] {
  const [none, ...languages] = languageChoices(ownLanguage(current), t("common.default"));
  const pinned = ANIME_AUDIO_PINNED.map((c) => ({ value: c, label: formatLanguageName(c) ?? c }));
  return [sameChoice(), originalChoice(), ...pinned, none, ...languages.filter((c) => !ANIME_AUDIO_PINNED.includes(String(c.value)))];
}

const animeSubtitleChoices = (current: Value): Choice[] => [sameChoice(), ...languageChoices(ownLanguage(current), t("common.off"))];

/** UI display language choices: System default (`""`) + all 25 native language names from SUPPORTED_LOCALES (no Hebrew). */
export function displayLanguageChoices(): Choice[] {
  const resolved = resolveLocale("");
  const native = getLocaleInfo(resolved)?.nativeName;
  const sysLabel = native
    ? t("settings.displayLanguage.systemDefaultWithName", { language: native })
    : t("settings.displayLanguage.systemDefault");
  return [
    { value: "", label: sysLabel },
    ...SUPPORTED_LOCALES.map((loc) => ({ value: loc.code, label: loc.nativeName })),
  ];
}

// prettier-ignore
const METADATA_LANGUAGES = [
  "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT", "pt-PT", "pt-BR", "nl-NL", "sv-SE", "da-DK", "nb-NO",
  "fi-FI", "pl-PL", "cs-CZ", "hu-HU", "ro-RO", "el-GR", "tr-TR", "ru-RU", "uk-UA", "ar-SA", "hi-IN", "th-TH",
  "vi-VN", "id-ID", "ja-JP", "ko-KR", "zh-CN", "zh-TW",
];

/** The metadata languages (plus the current one if it isn't in the list), named in the UI's language. */
export function metadataLanguageChoices(current: Value): Choice[] {
  const code = String(current ?? "");
  const codes = code && !METADATA_LANGUAGES.includes(code) ? [code, ...METADATA_LANGUAGES] : METADATA_LANGUAGES;
  return codes.map((c) => ({ value: c, label: formatLanguageName(c) ?? c }));
}

export const RESOLUTION_CHOICES: Choice<number>[] = [
  { value: 0, get label() { return t("settings.sources.resolution.any"); } },
  { value: 2160, label: "4K" },
  { value: 1440, label: "1440p" },
  { value: 1080, label: "1080p" },
  { value: 720, label: "720p" },
  { value: 480, label: "480p" },
];

type LabelRef = PlainKey | (() => string);
type ExtraSpec =
  | PlainKey
  | {
      captionKey?: PlainKey;
      controlLabelKey?: PlainKey;
      keywordsKey?: PlainKey;
      invalidates?: string[][];
      tvKey?: PlainKey;
    };
type ChoiceSpec = readonly (readonly [Value, LabelRef])[] | Choice[] | ((current: Value) => Choice[]);
type NumberSpec = {
  min: number;
  max: number;
  step?: number;
  unit?: "%" | PlainKey;
  zero?: PlainKey;
  scale?: number;
  tvStep?: number;
  label?: (n: number) => string;
};

type RawEntry = {
  id: string;
  titleKey: PlainKey;
  keywords: string;
  bind?: Bind;
  control?: Control;
  captionKey?: PlainKey;
  controlLabelKey?: PlainKey;
  keywordsKey?: PlainKey;
  invalidates?: string[][];
  tvKey?: PlainKey;
};

const TOGGLE: Control = { kind: "toggle" };
const asExtra = (x?: ExtraSpec) => (typeof x === "string" ? { tvKey: x as PlainKey } : x);
const resolveLabel = (ref: LabelRef) => (typeof ref === "function" ? ref() : t(ref));

const toChoices = (c: ChoiceSpec): Control => ({
  kind: "choice",
  choices:
    typeof c === "function"
      ? c
      : c.length > 0 && Array.isArray(c[0])
        ? () => (c as readonly (readonly [Value, LabelRef])[]).map(([value, ref]) => ({ value, label: resolveLabel(ref) }))
        : (c as Choice[]),
});

const toNumber = (spec: NumberSpec): Control => {
  const { unit, zero, ...rest } = spec;
  const ctrl: Extract<Control, { kind: "number" }> = { kind: "number", ...rest };
  if (unit !== undefined) {
    Object.defineProperty(ctrl, "unit", {
      enumerable: true,
      get: () => (unit === "%" ? "%" : t(unit)),
    });
  }
  if (zero !== undefined) {
    Object.defineProperty(ctrl, "zero", {
      enumerable: true,
      get: () => t(zero),
    });
  }
  return ctrl;
};

const buildDef = (pg: PageId, raw: RawEntry): SettingDef => {
  const def: Record<string, unknown> = {
    id: raw.id,
    page: pg,
    titleKey: raw.titleKey,
    keywords: raw.keywords,
  };
  if (raw.keywordsKey) def.keywordsKey = raw.keywordsKey;
  if (raw.bind) def.bind = raw.bind;
  if (raw.control) def.control = raw.control;
  if (raw.invalidates) def.invalidates = raw.invalidates;

  Object.defineProperties(def, {
    title: { enumerable: true, get: () => t(raw.titleKey) },
    englishTitle: { enumerable: false, get: () => englishOf(raw.titleKey) },
    ...(raw.captionKey ? { caption: { enumerable: true, get: () => t(raw.captionKey!) } } : {}),
    ...(raw.controlLabelKey ? { controlLabel: { enumerable: true, get: () => t(raw.controlLabelKey!) } } : {}),
    ...(raw.tvKey ? { tv: { enumerable: true, get: () => t(raw.tvKey!) } } : {}),
  });
  return def as SettingDef;
};

const page = (pg: PageId, entries: RawEntry[]): SettingDef[] => entries.map((d) => buildDef(pg, d));
const row = (id: string, titleKey: PlainKey, keywords: string): RawEntry => ({ id, titleKey, keywords });
const p = (key: keyof Prefs): Bind => ({ store: "prefs", key });
const s = (key: keyof Settings, fallback: Value): Bind => ({ store: "settings", key, fallback });
const tog = (id: string, bind: Bind, titleKey: PlainKey, keywords: string, extra?: ExtraSpec): RawEntry => ({
  id, titleKey, keywords, bind, control: TOGGLE, ...asExtra(extra),
});
const togP = (key: keyof Prefs, titleKey: PlainKey, keywords: string, extra?: ExtraSpec) => tog(key, p(key), titleKey, keywords, extra);
const togS = (key: keyof Settings, fallback: boolean, titleKey: PlainKey, keywords: string, extra?: ExtraSpec) =>
  tog(key, s(key, fallback), titleKey, keywords, extra);
const ch = (id: string, bind: Bind, titleKey: PlainKey, keywords: string, choices: ChoiceSpec, extra?: ExtraSpec): RawEntry => ({
  id, titleKey, keywords, bind, control: toChoices(choices), ...asExtra(extra),
});
const chP = (key: keyof Prefs, titleKey: PlainKey, keywords: string, choices: ChoiceSpec, extra?: ExtraSpec) =>
  ch(key, p(key), titleKey, keywords, choices, extra);
const chS = (key: keyof Settings, fallback: Value, titleKey: PlainKey, keywords: string, choices: ChoiceSpec, extra?: ExtraSpec) =>
  ch(key, s(key, fallback), titleKey, keywords, choices, extra);
const num = (id: string, bind: Bind, titleKey: PlainKey, keywords: string, spec: NumberSpec, extra?: ExtraSpec): RawEntry => ({
  id, titleKey, keywords, bind, control: toNumber(spec), ...asExtra(extra),
});
const numP = (key: keyof Prefs, titleKey: PlainKey, keywords: string, spec: NumberSpec, extra?: ExtraSpec) =>
  num(key, p(key), titleKey, keywords, spec, extra);
const numS = (key: keyof Settings, fallback: number, titleKey: PlainKey, keywords: string, spec: NumberSpec, extra?: ExtraSpec) =>
  num(key, s(key, fallback), titleKey, keywords, spec, extra);

export const SETTINGS: SettingDef[] = [
  ...page("account", [
    row("email", "account.email", "sign in address sync cloud"),
    row("profiles", "nav.profiles", "switch who's watching"),
    row("manageProfiles", "profile.manageProfiles", "edit add remove avatar"),
    row("secrets", "settings.account.secrets.title", "sync encrypt encrypted passphrase keys addons secret"),
    chP("shareSetup", "settings.account.shareSetup.title", "profiles addons api keys device shared separate per profile account accounts", [
      ["none", "settings.account.shareSetup.none"],
      ["account", "settings.account.shareSetup.account"],
      ["device", "settings.account.shareSetup.device"],
    ]),
    row("copySetup", "settings.account.copySetup.title", "copy addons api keys profile guest device start"),
    row("stremioImport", "settings.import.stremio.title", "import move switch library history watched progress addons export json file"),
    row("letterboxdImport", "settings.import.letterboxd.title", "import letterboxd watchlist watched diary films movies export zip csv file"),
    row("polarityExport", "settings.import.polarity.exportTitle", "export backup save download library history watched progress playlists json csv spreadsheet file"),
    row("polarityImport", "settings.import.polarity.importTitle", "import restore backup move device profile library history playlists json file"),
    row("friendsEnabled", "settings.account.friendsEnabled", "friends friend code list online invite watch party join social"),
    row("friendsOnline", "settings.account.friendsOnline", "friends privacy online status presence hide invisible"),
    row("friendsWatching", "settings.account.friendsWatching", "friends privacy watching activity title hide"),
    row("friendsJoin", "settings.account.friendsJoin", "friends join watch party one tap privacy"),
    row("deleteAccount", "account.deleteAccount", "danger remove erase"),
  ]),

  ...page("playback", [
    togS("autoPickSource", true, "settings.playback.autoPickSource", "autoplay stream", "settings.playback.autoPickSourceTv"),
    togS("autoplayNext", true, "settings.playback.autoplayNext", "autoplay binge", "settings.playback.autoplayNextTv"),
    numS("autoplayCountdown", 8, "settings.playback.autoplayCountdown", "autoplay next episode timer seconds up next", { min: 3, max: 60, unit: "settings.unit.sec" }, "settings.playback.autoplayCountdownTv"),
    numS("stillWatchingAfter", 0, "settings.playback.stillWatching.title", "are you still watching sleep timer autoplay stop", {
      min: 0,
      max: 12,
      unit: "settings.unit.episodes",
      zero: "settings.unit.never",
      label: (n) => (n === 0 ? t("settings.unit.never") : t("settings.playback.stillWatching.afterEpisodes", { count: n })),
    }, "settings.playback.stillWatching.tv"),
    chS("nextUpTiming", "credits", "settings.playback.nextUpTiming.title", "next episode card credits end post-play", [
      ["credits", "settings.playback.nextUpTiming.credits"],
      ["end", "settings.playback.nextUpTiming.end"],
    ]),
    togS("autoSkip", false, "settings.playback.autoSkip", "opening credits auto skip intro", "settings.playback.autoSkipTv"),
    row("autoSkipRecaps", "settings.playback.autoSkipRecaps", "previously on auto skip recap"),
    numP("autoSkipDelay", "settings.playback.autoSkipDelay", "auto skip intro recap countdown timer delay seconds", { min: 0, max: 15, unit: "settings.unit.sec", zero: "settings.unit.dontWait" }, "settings.playback.autoSkipDelayTv"),
    togP("preferFileChapters", "settings.playback.preferFileChapters", "intro recap credits skip chapters introdb"),
    togS("resumePlayback", true, "settings.playback.resumePlayback", "continue position start beginning", "settings.playback.resumePlaybackTv"),
    numS("resumeRewind", 0, "settings.playback.resumeRewind", "rewind resume seconds", { min: 0, max: 60, unit: "settings.unit.sec", zero: "settings.unit.dont" }),
    numS("watchedThreshold", 92, "settings.playback.watchedThreshold", "watched threshold percent played finished mark", { min: 50, max: 100, unit: "%" }, { invalidates: [["continue"], ["history"]] }),
    chP("autoDownloadNext", "settings.playback.autoDownloadNext", "download next episodes automatically rolling offline queue", [
      [0, "common.off"], [1, () => formatNumber(1)], [2, () => formatNumber(2)], [3, () => formatNumber(3)], [5, () => formatNumber(5)],
    ]),
    togP("autoDownloadRemoveWatched", "settings.playback.autoDownloadRemoveWatched", "delete downloads watched episodes free space automatically"),
    togS("startFullscreen", false, "settings.playback.startFullscreen", "full screen"),
    togP("pauseOnMinimize", "settings.playback.pauseOnMinimize", "minimise background"),
    chP("discordPresence", "settings.playback.discordPresence.title", "discord rich presence status activity profile privacy", [
      ["off", "common.off"],
      ["app", "settings.playback.discordPresence.app"],
      ["title", "settings.playback.discordPresence.titleChoice"],
    ]),
    chP("discordJoin", "settings.playback.discordJoin.title", "discord watch party join invite ask friends button", [
      ["nobody", "settings.playback.discordJoin.nobody"],
      ["ask", "settings.playback.discordJoin.ask"],
      ["anyone", "settings.playback.discordJoin.anyone"],
    ]),
    row("rememberSpeed", "settings.playback.rememberSpeed", "rate faster slower default"),
    chP("holdSpeed", "settings.playback.holdSpeed", "hold long press fast forward 2x speed faster", [
      [0, "common.off"], [1.5, () => "1.5x"], [2, () => "2x"], [3, () => "3x"],
    ]),
    togP("showPlayingFormat", "settings.playback.showPlayingFormat", "quality resolution hdr dolby vision atmos audio format language badge info stats", "settings.playback.showPlayingFormatTv"),
    togP("pauseShowsControls", "settings.playback.pauseShowsControls", "pause controls overlay hide osd clean picture screenshot", "settings.playback.pauseShowsControlsTv"),
    togP("pauseDetails", "settings.playback.pauseDetails", "pause screen details cast actors overview synopsis description dim idle", "settings.playback.pauseDetailsTv"),
    togP("loadingDetails", "settings.playback.loadingDetails", "loading steps log debug details"),
    chS("timeDisplay", "remaining", "settings.playback.timeDisplay.title", "time remaining elapsed ends at end time", [
      ["remaining", "settings.playback.timeDisplay.remaining"],
      ["elapsed", "settings.playback.timeDisplay.elapsed"],
      ["endsAt", "settings.playback.timeDisplay.endsAt"],
    ]),
    numS("seekStep", 10, "settings.playback.seekStep", "seek amount seconds arrow keys", { min: 1, max: 120, unit: "settings.unit.sec", tvStep: 5 }, "settings.playback.seekStepTv"),
    numS("controlsHideSecs", 2, "settings.playback.controlsHideSecs", "overlay timeout auto hide", { min: 1, max: 15, unit: "settings.unit.sec" }),
    chS("clickAction", "toggle", "settings.playback.clickAction.title", "click pause tap", [
      ["toggle", "settings.playback.clickAction.toggle"],
      ["controls", "settings.playback.clickAction.controls"],
    ]),
    chS("wheelAction", "volume", "settings.playback.wheelAction.title", "mouse wheel scroll volume seek", [
      ["volume", "settings.playback.wheelAction.volume"],
      ["seek", "settings.playback.wheelAction.seek"],
      ["none", "settings.playback.wheelAction.none"],
    ]),
  ]),

  ...page("sources", [
    chS("maxResolution", 0, "settings.sources.maxResolution", "resolution 4k 1080p 720p max limit filter", RESOLUTION_CHOICES, { invalidates: SOURCES_STALE, tvKey: "settings.sources.maxResolutionTv" }),
    numS("maxMovieSizeGb", 0, "settings.sources.maxMovieSize", "size gb limit filter", { min: 0, max: 100, step: 0.5, unit: "settings.unit.gb", zero: "settings.unit.anySize" }, { invalidates: SOURCES_STALE }),
    numS("maxEpisodeSizeGb", 0, "settings.sources.maxEpisodeSize", "size gb limit filter", { min: 0, max: 30, step: 0.5, unit: "settings.unit.gb", zero: "settings.unit.anySize" }, { invalidates: SOURCES_STALE }),
    togS("hideCam", true, "settings.sources.hideCam", "cam telesync ts filter", { invalidates: SOURCES_STALE, tvKey: "settings.sources.hideCamTv" }),
    row("excludeKeywords", "settings.sources.excludeKeywords.title", "keywords exclude words filter hc 3d"),
    chS("sourceSort", "best", "settings.sources.sourceSort.title", "source list order sort", [
      ["best", "settings.sources.sourceSort.best"],
      ["quality", "settings.sources.sourceSort.quality"],
      ["sizeDesc", "settings.sources.sourceSort.sizeDesc"],
      ["sizeAsc", "settings.sources.sourceSort.sizeAsc"],
    ], { invalidates: SOURCES_STALE, tvKey: "settings.sources.sourceSort.tv" }),
    togS("preferScreenResolution", true, "settings.sources.preferScreen", "resolution display 4k 1080p recommended monitor", { invalidates: SOURCES_STALE, tvKey: "settings.sources.preferScreenTv" }),
    togS("sourceFiltersHide", false, "settings.sources.sourceFiltersHide.title", "filter strict soft sort order language audio source group", {
      captionKey: "settings.sources.sourceFiltersHide.caption", invalidates: SOURCES_STALE, tvKey: "settings.sources.sourceFiltersHide.tv",
    }),
    row("sourceAutoTags", "settings.sources.autoTags.title", "dolby vision hdr remux atmos tags filters automatic"),
    numP("torrentCacheGb", "settings.sources.torrent.cacheGb", "torrent cache disk space size limit", { min: 0, max: 200, step: 5, unit: "settings.unit.gb", zero: "settings.unit.noLimit", tvStep: 10 }, "settings.sources.torrent.cacheGbTv"),
    numP("torrentSpeedMbps", "settings.sources.torrent.speedMbps", "torrent bandwidth speed limit download mbps", { min: 0, max: 1000, step: 5, unit: "settings.unit.mbps", zero: "settings.unit.noLimit", tvStep: 10 }),
    numP("torrentUploadMbps", "settings.sources.torrent.uploadMbps", "torrent bandwidth speed limit upload share mbps", { min: 0, max: 100, step: 1, unit: "settings.unit.mbps", tvStep: 2 }, "settings.sources.torrent.uploadMbpsTv"),
    togP("torrentNotice", "settings.sources.torrent.notice", "torrent notice explanation first time warning"),
    togP("torrentKeepSharing", "settings.sources.torrent.keepSharing", "torrent seed share upload after playback", "settings.sources.torrent.keepSharingTv"),
    togP("torrentMobileData", "settings.sources.torrent.mobileData", "torrent mobile data cellular metered wifi plan", "settings.sources.torrent.mobileDataTv"),
  ]),

  ...page("subtitles", [
    chS("audioLanguage", "", "player.audio", "audio language dub", audioChoices, { controlLabelKey: "settings.subtitles.audioLabel", tvKey: "settings.subtitles.audioTv" }),
    chS("subtitleLanguage", "", "player.subtitles", "subtitle language captions", (current) => languageChoices(current, t("common.off")), { controlLabelKey: "settings.subtitles.subtitleLabel", tvKey: "player.subtitles" }),
    chS("subtitleMode", "always", "settings.subtitles.mode.title", "foreign audio forced only when", [
      ["always", "settings.subtitles.mode.always"],
      ["foreign", "settings.subtitles.mode.foreign"],
    ]),
    togP("preferSdh", "settings.subtitles.preferSdh", "sdh cc closed captions hearing impaired deaf accessibility sound effects", "settings.subtitles.preferSdhTv"),
    togP("secondSubtitles", "settings.subtitles.secondToggle", "dual subtitles two languages secondary learn language bilingual", "settings.subtitles.secondToggleTv"),
    chP("secondSubtitleLanguage", "settings.subtitles.secondLang", "dual subtitles secondary language", (current) => languageChoices(current, t("common.none")), { controlLabelKey: "settings.subtitles.secondLang" }),
    togP("dialogueBoost", "settings.subtitles.dialogueBoost", "voices clear center centre channel surround stereo quiet speech"),
    togP("volumeLeveling", "settings.subtitles.volumeLeveling", "night mode loudness normalize compression leveling"),
    chP("drcProfile", "settings.subtitles.drc.title", "drc dynamic range pure audiophile living room late night compression", [
      ["pure", "settings.subtitles.drc.pure"],
      ["livingRoom", "settings.subtitles.drc.livingRoom"],
      ["lateNight", "settings.subtitles.drc.lateNight"],
    ]),
    chP("maxVolume", "settings.subtitles.maxVolume", "volume boost louder amplify 150 200 percent quiet max maximum", () => MAX_VOLUMES.map((v) => ({ value: v, label: `${formatNumber(v * 100)}%` })), "settings.subtitles.maxVolumeTv"),
    togP("passthrough", "settings.subtitles.passthrough", "passthrough bitstream spdif hdmi optical receiver soundbar dolby dts truehd atmos", "settings.subtitles.passthroughTv"),
    row("subtitleStyle", "settings.subtitles.styleTitle", "captions appearance"),
    row("subtitleDelay", "settings.subtitles.delay", "subtitle sync offset timing"),
    row("subtitleFont", "settings.subtitles.font", "subtitle typeface family opendyslexic dyslexia dyslexic accessibility"),
    row("subtitleSize", "settings.subtitles.size", "subtitle text font"),
    row("subtitlePosition", "settings.subtitles.position", "subtitle raise height"),
    row("subtitleColor", "settings.subtitles.color", "subtitle colour text"),
    row("subtitleOpacity", "settings.subtitles.opacity", "subtitle transparency"),
    row("subtitleOutline", "settings.subtitles.outline", "subtitle edge stroke shadow"),
    row("subtitleBackground", "settings.subtitles.background", "subtitle box"),
  ]),

  ...page("appearance", [
    row("colorScheme", "settings.appearance.colorScheme.title", "color light dark mode system appearance white"),
    row("accentColor", "settings.appearance.accent.title", "colour color accent highlight tint theme"),
    row("uiScale", "settings.appearance.uiScale", "zoom scale bigger smaller text"),
    chS("cardSize", "medium", "settings.appearance.cardSize.title", "posters thumbnails bigger smaller", [
      ["small", "settings.appearance.cardSize.small"],
      ["medium", "settings.appearance.cardSize.medium"],
      ["large", "settings.appearance.cardSize.large"],
    ]),
    chS("uiFont", "polarity", "settings.appearance.font.title", "text typeface polarity sans inter system testsans readability", [
      ["polarity", "settings.appearance.font.polarity"],
      ["inter", "settings.appearance.font.inter"],
      ["system", "common.system"],
      ["testsans", "settings.appearance.font.testsans"],
    ]),
    chS("reduceMotion", "system", "settings.appearance.reduceMotion.title", "animations accessibility", [
      ["system", () => t("settings.appearance.reduceMotion.matchOs", { os: osName })],
      ["on", "common.on"],
      ["off", "common.off"],
    ]),
    togP("pageBackdrop", "settings.appearance.pageBackdrop", "background backdrop blur detail title page ambient solid black white"),
    numP("pageBackdropIntensity", "settings.appearance.pageBackdropIntensity", "background backdrop intensity opacity strength dim blur title page", { min: 10, max: 100, step: 5, unit: "%" }),
  ]),

  ...page("browsing", [
    row("startPage", "settings.browsing.startPage", "start page startup home library"),
    chS(
      "displayLanguage",
      "",
      "settings.displayLanguage.title",
      "language locale display interface translation rtl arabic",
      displayLanguageChoices,
      {
        captionKey: "settings.displayLanguage.caption",
        keywordsKey: "settings.displayLanguage.keywords",
        tvKey: "settings.displayLanguage.title",
      },
    ),
    chS("language", "en-US", "settings.metadataLanguage.title", "metadata language tmdb", (current) => metadataLanguageChoices(current), {
      captionKey: "settings.metadataLanguage.caption",
      invalidates: [["catalog"], ["discover"], ["meta"], ["featured"], ["recommend"]],
    }),
    togS("trailerAutoplay", true, "settings.browsing.trailerAutoplay", "trailer autoplay background video", "settings.browsing.trailerAutoplayTv"),
    togS("trailerSound", false, "settings.browsing.trailerSound", "trailer muted audio volume with sound", "settings.browsing.trailerSoundTv"),
    togS("showCalendar", false, "settings.browsing.showCalendar", "calendar upcoming episodes schedule air dates new", "nav.calendar"),
    togS("heroAutoplay", true, "settings.browsing.heroAutoplay", "carousel hero autoplay"),
    togS("showContinueWatching", true, "settings.browsing.showContinueWatching", "home row", "browse.continueWatching"),
    togP("hideWatched", "settings.browsing.hideWatched", "watched seen finished hide filter home discover shelves recommendations", "settings.browsing.hideWatchedTv"),
    row("hiddenTitles", "settings.browsing.hiddenTitles.title", "hidden hide unhide never show again blocked titles home discover"),
    togS("hideEpisodeThumbs", false, "settings.browsing.hideEpisodeThumbs", "spoilers thumbnails stills"),
    togS("hideEpisodeDescriptions", false, "settings.browsing.hideEpisodeDescriptions", "spoilers synopsis summary"),
    chP("matureContent", "settings.browsing.matureContent.title", "nsfw ecchi family friendly kids blur hide adult", [
      ["show", "settings.browsing.matureContent.show"],
      ["blur", "settings.browsing.matureContent.blur"],
      ["hide", "settings.browsing.matureContent.hide"],
    ], { captionKey: "settings.browsing.matureContent.caption", tvKey: "settings.browsing.matureContent.tv" }),
    chP("viewingLimit", "settings.browsing.viewingLimit", "age rating certification parental kids family children limit pg", () => [
      { value: 0, label: t("settings.unit.noLimit") },
      ...LIMIT_STEPS.map((age) => ({ value: age, label: String(age) })),
    ], { invalidates: [["catalog"], ["discover"], ["featured"]], tvKey: "settings.browsing.viewingLimitTv" }),
    togP("viewingHideUnrated", "settings.browsing.viewingHideUnrated", "age rating unrated certification parental kids", "settings.browsing.viewingHideUnratedTv"),
    togP("searchSuggestions", "settings.browsing.searchSuggestions", "search suggestions genres dropdown"),
    togP("saveRecentSearches", "settings.browsing.saveRecentSearches", "history privacy"),
    togS("showCardTitles", false, "settings.browsing.showCardTitles", "cards names"),
    row("showCardDetails", "settings.browsing.showCardDetails", "cards year"),
    togS("showCardRatings", false, "settings.browsing.showCardRatings", "cards rating score badge imdb posters", "settings.browsing.showCardRatingsTv"),
    chS("cardRatingPosition", "poster", "settings.browsing.cardRatingPos.title", "imdb badge on poster under corner overlay", [
      ["poster", "settings.browsing.cardRatingPos.poster"],
      ["below", "settings.browsing.cardRatingPos.below"],
    ], "settings.browsing.cardRatingPos.tv"),
    togS("ratingColors", false, "settings.browsing.ratingColors", "color colour rating score badge imdb yellow green red"),
    chS("episodeLayout", "row", "settings.browsing.episodeLayout.title", "episodes list grid", [
      ["row", "settings.browsing.episodeLayout.row"],
      ["list", "settings.browsing.episodeLayout.list"],
    ], { controlLabelKey: "settings.browsing.episodeLayout.controlLabel" }),
  ]),

  ...page("anime", [
    togP("animeEnabled", "settings.anime.enabled", "anime section tab hide remove turn off disable", "settings.anime.enabled"),
    chP("animeTitles", "settings.anime.titles", "anime romaji english japanese native names language", [
      ["english", "settings.anime.lang.english"],
      ["romaji", "settings.anime.lang.romaji"],
      ["native", "settings.anime.lang.japanese"],
    ], "settings.anime.titlesTv"),
    chP("animeVoices", "settings.anime.voices", "anime dub sub seiyuu japanese english characters", [
      ["japanese", "settings.anime.lang.japanese"],
      ["english", "settings.anime.lang.english"],
    ]),
    chS("animeAudioLanguage", SAME_AS_OTHERS, "player.audio", "anime audio language dub sub japanese original voices", animeAudioChoices, {
      controlLabelKey: "settings.anime.audioLabel", tvKey: "settings.anime.audioTv",
    }),
    chS("animeSubtitleLanguage", SAME_AS_OTHERS, "player.subtitles", "anime subtitle language captions subs", animeSubtitleChoices, {
      controlLabelKey: "settings.anime.subtitleLabel", tvKey: "settings.anime.subtitleTv",
    }),
    row("animeShelves", "settings.anime.shelvesTitle", "anime rows featured carousel airing today season trending upcoming top rated popular movies genres"),
    togP("animeCardTitles", "settings.anime.cardTitles", "anime cards posters titles captions names details year format"),
    togP("animeCardPeek", "settings.anime.cardPeek", "anime hover preview popover synopsis description tooltip discovery"),
    togP("animeCardScores", "settings.anime.cardScores", "anime anilist rating badge cards posters", "settings.anime.cardScoresTv"),
    chP("animeScoreFormat", "settings.anime.scoreFormat.title", "anime anilist rating percent out of ten", [
      ["ten", "settings.anime.scoreFormat.ten"],
      ["percent", "settings.anime.scoreFormat.percent"],
    ], "settings.anime.scoreFormat.tv"),
    togP("animeCardCountdown", "settings.anime.cardCountdown", "anime next episode timer cards posters", "settings.anime.cardCountdownTv"),
    togP("animeSeparateEntries", "settings.anime.separateEntries", "anime franchise seasons split separate entries group ungroup cours parts movies", "settings.anime.separateEntriesTv"),
    chP("animeReadOn", "settings.anime.readOn", "anime manga novel light novel one-shot myanimelist mal anilist franchise browser", [
      ["myanimelist", "settings.services.mal.title"],
      ["anilist", "settings.services.anilist.title"],
    ]),
    togP("animeHideUnplayable", "settings.anime.hideUnplayable", "anime manga novel music video pv short franchise hide unplayable"),
    togP("animeScheduleAll", "settings.anime.scheduleAll", "anime schedule shorts regional all"),
    togP("animeSkipFiller", "settings.anime.skipFiller", "anime filler canon skip hide"),
    togP("animeHideRecaps", "settings.anime.hideRecaps", "anime recap skip"),
    togP("animeNo4k", "settings.anime.no4k", "anime 4k 2160p upscale ai sources quality"),
    row("animePreferredGroups", "settings.anime.preferredGroups.title", "anime release group preferred favourite favorite sources top priority"),
    togP("animeSpoilerTags", "settings.anime.spoilerTags", "anime tags spoilers anilist"),
  ]),

  ...page("controls", [
    row("tvMode", "settings.controls.tvMode", "couch fullscreen remote"),
    togP("showTvButton", "settings.controls.showTvButton", "tv navbar hide show button icon"),
    togP("uiSounds", "settings.controls.uiSounds", "audio clicks", "settings.controls.uiSoundsTv"),
    chP("uiSoundPack", "settings.controls.soundPack.title", "interface sounds", [
      ["ambient", "settings.controls.soundPack.ambient"],
      ["soft", "settings.controls.soundPack.soft"],
      ["wood", "settings.controls.soundPack.wood"],
      ["glass", "settings.controls.soundPack.glass"],
      ["pluck", "settings.controls.soundPack.pluck"],
      ["classic", "settings.controls.soundPack.classic"],
    ], "settings.controls.soundPack.tv"),
    numP("uiSoundVolume", "settings.controls.uiSoundVolume", "interface sounds loudness", { min: 5, max: 100, step: 5, unit: "%", scale: 100, tvStep: 10 }, "settings.controls.uiSoundVolumeTv"),
    togP("swipeGestures", "settings.controls.swipeGestures.title", "touch swipe gesture volume brightness phone tablet drag", {
      captionKey: "settings.controls.swipeGestures.caption",
    }),
    row("shortcuts", "settings.controls.shortcuts.title", "keybinds hotkeys keys"),
  ]),

  ...page("controller", [
    togP("controllerAlerts", "settings.controller.alerts", "controller gamepad toast", "settings.controller.alertsTv"),
    togP("suggestTvMode", "settings.controller.suggestTvMode", "controller gamepad"),
    chP("padLabels", "settings.controller.padLabels.title", "controller gamepad xbox playstation nintendo glyphs icons", [
      ["auto", "settings.controller.padLabels.auto"],
      ["xbox", "settings.controller.padLabels.xbox"],
      ["playstation", "settings.controller.padLabels.playstation"],
      ["nintendo", "settings.controller.padLabels.nintendo"],
    ], "settings.controller.padLabels.tv"),
    togP("padHints", "settings.controller.padHints", "controller gamepad bottom bar help", "settings.controller.padHintsTv"),
    togP("padStick", "settings.controller.padStick", "controller gamepad analog thumbstick navigation", "settings.controller.padStickTv"),
    chP("padStickSensitivity", "settings.controller.padStickSensitivity.title", "controller gamepad analog deadzone", [
      ["low", "settings.controller.padStickSensitivity.low"],
      ["normal", "settings.controller.padStickSensitivity.normal"],
      ["high", "settings.controller.padStickSensitivity.high"],
    ], "settings.controller.padStickSensitivity.tv"),
    chP("padRepeat", "settings.controller.padRepeat.title", "controller gamepad dpad d-pad hold scroll fast", [
      ["slow", "settings.controller.padRepeat.slow"],
      ["normal", "settings.controller.padRepeat.normal"],
      ["fast", "settings.controller.padRepeat.fast"],
    ], "settings.controller.padRepeat.tv"),
    row("padNav", "settings.controller.navTitle", "controller gamepad buttons remap bindings dpad d-pad"),
    row("padPlayer", "settings.controller.playerTitle", "controller gamepad buttons remap bindings"),
  ]),

  ...page("addons", [
    row("addonsInstalled", "settings.addons.installedTitle", "add-ons addons remove"),
    row("addonUrl", "settings.addons.installUrlTitle", "add-on addon manifest stremio"),
    row("addonCatalogsHome", "settings.addons.catalogsHomeTitle", "add-on addons catalogs catalog rows shelves home order"),
    togP("stremioLinks", "settings.addons.stremioLinks", "stremio links install button scheme handler default app"),
  ]),

  ...page("marketplace", [
    row("openSubtitles", "settings.marketplace.openSubtitles", "add-ons addons subtitles captions install store"),
    row("marketplace", "settings.marketplace.searchPlaceholder", "add-on marketplace addons store browse install plugins"),
  ]),

  ...page("services", [
    row("tmdbKey", "settings.services.artwork.title", "tmdb api key metadata posters"),
    row("ratingsKeys", "settings.services.ratings.title", "rotten tomatoes metacritic letterboxd trakt mdblist omdb ratings reviews"),
    row("seekrKey", "settings.services.previews.title", "seekr thumbnails scrubbing"),
    row("anilist", "settings.services.anilist.title", "anime list account link sign in import tracking"),
    row("mal", "settings.services.mal.title", "mal anime list account link sign in import tracking"),
    row("trakt", "settings.services.trakt.title", "trakt scrobble history watchlist ratings account link sign in import tracking"),
    row("simkl", "settings.services.simkl.title", "simkl scrobble history watchlist ratings anime list account link sign in import tracking"),
    togP("askRating", "settings.services.askRating", "rate rating stars score prompt ask finish ended trakt simkl"),
  ]),

  ...page("advanced", [
    togP("hwdec", "settings.advanced.hwdec", "gpu hwdec green glitches black"),
    chP("hdrOutput", "settings.advanced.hdrOutput.title", "hdr dolby vision tone mapping washed out grey dark colours colors sdr display screen", [
      ["auto", "settings.advanced.hdrOutput.auto"],
      ["screen", "settings.advanced.hdrOutput.screen"],
      ["sdr", "settings.advanced.hdrOutput.sdr"],
    ]),
    chP("subtitleHdrPeak", "settings.advanced.subtitleHdrPeak.title", "hdr subtitles bright glare blinding dim nits white", [
      ["auto", "settings.advanced.subtitleHdrPeak.auto"],
      ["sdr", "settings.advanced.subtitleHdrPeak.sdr"],
      ["dim", "settings.advanced.subtitleHdrPeak.dim"],
    ]),
    chP("deband", "settings.advanced.deband.title", "deband gradients color cambi auto", [
      ["off", "common.off"],
      ["auto", "settings.advanced.deband.auto"],
      ["on", "common.on"],
    ]),
    chP("frameRateMatch", "settings.advanced.frameRate.title", "frame rate refresh hz judder 24p display resample seamless", [
      ["off", "common.off"],
      ["seamless", "settings.advanced.frameRate.seamless"],
      ["always", "settings.advanced.frameRate.always"],
    ]),
    chP("cropMode", "settings.advanced.cropMode.title", "autocrop crop letterbox black bars ultrawide 21:9 aspect fit fill window zoom pan scan",
      () => CROP_MODES.map((value) => ({ value, label: cropModeLabel(value) })), "settings.advanced.cropMode.title"),
    togP("autocropLookahead", "settings.advanced.autocropLookahead.title", "autocrop crop black bars lookahead scene cut", { captionKey: "settings.advanced.autocropLookahead.caption" }),
    togP("autocropEveryFrame", "settings.advanced.autocropEveryFrame.title", "autocrop crop black bars every frame detector cpu disk", { captionKey: "settings.advanced.autocropEveryFrame.caption" }),
    chP("buffer", "settings.advanced.buffer.title", "cache read ahead memory stutter", [
      ["small", "settings.advanced.buffer.small"],
      ["normal", "settings.advanced.buffer.normal"],
      ["large", "settings.advanced.buffer.large"],
    ]),
    togP("mpvUserConfig", "settings.advanced.mpvUserConfig.title", "mpv conf config custom options shaders glsl anime4k upscale scripts lua input advanced", {
      captionKey: "settings.advanced.mpvUserConfig.caption",
    }),
    row("mpvConfigFolder", "settings.advanced.mpvConfigFolder", "mpv conf config folder open shaders scripts"),
    row("resetSettings", "settings.resetAll", "defaults restore"),
  ]),

  ...page("about", [row("version", "settings.about.versionTitle", "about build number")]),

  ...page("notifications", [
    togP("notifyEpisodes", "settings.notifications.episodes", "notify notification alert episode air aired out"),
    togP("notifySeasons", "settings.notifications.seasons", "notify notification alert season premiere"),
    chP("notifyScope", "settings.notifications.scope.title", "notify notification library started watching", [
      ["library", "settings.notifications.scope.library"],
      ["started", "settings.notifications.scope.started"],
    ]),
    chP("notifyPacing", "settings.notifications.pacing.title", "notify notification pacing quiet balanced digest frequency spam", [
      ["quiet", "settings.notifications.pacing.quiet"],
      ["balanced", "settings.notifications.pacing.balanced"],
      ["all", "settings.notifications.pacing.all"],
    ], { captionKey: "settings.notifications.pacing.caption" }),
    togP("notifyDownloads", "nav.downloads", "notify notification alert download finished failed"),
  ]),

  ...page("about", [
    row("softwareUpdate", "settings.about.update.title", "check for updates upgrade new version install"),
    togP("autoDownloadUpdates", "settings.about.autoDownloadUpdates", "auto update background"),
    row("releaseNotes", "settings.about.releaseNotes", "changelog what's new"),
    row("credits", "settings.about.dataSources", "credits attribution tmdb anilist thetvdb licence"),
    row("privacyPolicy", "settings.about.privacyPolicy", "privacy data gdpr personal delete export"),
    row("termsOfUse", "settings.about.termsOfUse", "terms conditions rules legal"),
    row("animeCache", "settings.about.cache.animeData", "cache clear filler recap anime-lists ids storage disk anilist shelves"),
    row("pickedTracks", "settings.about.cache.pickedTracks", "remembered audio subtitles subtitle delay per source clear forget"),
  ]),
];

let byId: Map<string, SettingDef> | undefined;

/** The entry with this id; throws on a typo, so a wrong id fails at once rather than drawing nothing. */
export function settingDef(id: string): SettingDef {
  byId ??= new Map(SETTINGS.map((d) => [d.id, d]));
  const def = byId.get(id);
  if (!def) throw new Error(`No setting "${id}" in lib/settings/schema.ts`);
  return def;
}

/** A choice control's options for the current value. */
export const choicesOf = (control: Extract<Control, { kind: "choice" }>, current: Value) =>
  typeof control.choices === "function" ? control.choices(current) : control.choices;

/**
 * The value a row shows: the stored one, or the fallback when it's missing. A choice setting
 * whose stored value is no longer offered (an old sort, a removed resolution) shows the fallback.
 */
export function readSetting(def: SettingDef, settings: Settings, prefs: Prefs): Value {
  if (!def.bind) throw new Error(`Setting "${def.id}" has no bind`);
  if (def.bind.store === "prefs") return prefs[def.bind.key] as Value;
  const raw = settings[def.bind.key] as Value | null | undefined;
  const value = raw ?? def.bind.fallback;
  if (def.control?.kind === "choice" && !choicesOf(def.control, value).some((c) => c.value === value)) return def.bind.fallback;
  return value;
}

/** The patch that stores `value` for this setting, in its store. */
export function patchFor(def: SettingDef, value: Value): { settings?: Partial<Settings>; prefs?: Partial<Prefs> } {
  if (!def.bind) throw new Error(`Setting "${def.id}" has no bind`);
  return def.bind.store === "prefs" ? { prefs: { [def.bind.key]: value } } : { settings: { [def.bind.key]: value } };
}

/** A number control's value as shown (scaled), and back. */
export const shownNumber = (control: Extract<Control, { kind: "number" }>, stored: number) =>
  Math.round(stored * (control.scale ?? 1) * 100) / 100;
export const storedNumber = (control: Extract<Control, { kind: "number" }>, shown: number) => shown / (control.scale ?? 1);

/** How TV names a number. */
export function numberLabel(control: Extract<Control, { kind: "number" }>, n: number) {
  if (control.label) return control.label(n);
  if (n === 0 && control.zero) return control.zero;
  const formatted = formatNumber(n);
  if (control.unit === "%") return `${formatted}%`;
  return control.unit ? `${formatted} ${control.unit}` : formatted;
}

/**
 * The values TV steps through for a number (shown units): the minimum, then every multiple of the
 * TV step up to the maximum, plus the current value if it falls between them (set on desktop).
 */
export function tvNumberSteps(control: Extract<Control, { kind: "number" }>, current: number): number[] {
  const step = control.tvStep ?? control.step ?? 1;
  const out = new Set<number>([control.min]);
  for (let n = Math.ceil(control.min / step) * step; n <= control.max + 1e-9; n += step) out.add(Math.round(n * 100) / 100);
  if (current >= control.min && current <= control.max) out.add(current);
  return [...out].sort((a, b) => a - b);
}
