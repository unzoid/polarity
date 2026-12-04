import { ORIGINAL_LANGUAGE, PREFERRED_LANGUAGES, SAME_AS_OTHERS, languageName } from "../playback/languages";
import { LIMIT_STEPS } from "../catalog/ageRating";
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
      unit?: string;
      /** What 0 means ("Never", "Don't"). */
      zero?: string;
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
  /** The row's title on its desktop page. */
  title: string;
  caption?: string;
  /** The control's accessible name, when the title alone is too short ("Audio"). */
  controlLabel?: string;
  /** Extra words the search matches. */
  keywords?: string;
  bind?: Bind;
  control?: Control;
  /** Queries a change makes stale (filters run in Rust when sources are fetched, …). */
  invalidates?: string[][];
  /** The row's label in TV mode, if TV shows it. */
  tv?: string;
};

const SOURCES_STALE = [["streams"]];

/** "Default"/"Off" first, then languages (plus the current one if it isn't in the list). */
export function languageChoices(current: Value, none: string): Choice[] {
  const code = String(current ?? "");
  const codes = code && !PREFERRED_LANGUAGES.includes(code) ? [code, ...PREFERRED_LANGUAGES] : PREFERRED_LANGUAGES;
  return [{ value: "", label: none }, ...codes.map((c) => ({ value: c, label: languageName(c) ?? c }))];
}

const ORIGINAL_CHOICE: Choice = { value: ORIGINAL_LANGUAGE, label: "Original language" };
const SAME_CHOICE: Choice = { value: SAME_AS_OTHERS, label: "Same as other titles" };
const ownLanguage = (current: Value) => {
  const code = String(current ?? "");
  return code === SAME_AS_OTHERS || code === ORIGINAL_LANGUAGE ? "" : code;
};

function audioChoices(current: Value): Choice[] {
  const [none, ...languages] = languageChoices(ownLanguage(current), "Default");
  return [none, ORIGINAL_CHOICE, ...languages];
}

const ANIME_AUDIO_PINNED = ["ja", "en", "zh", "ko"];

function animeAudioChoices(current: Value): Choice[] {
  const [none, ...languages] = languageChoices(ownLanguage(current), "Default");
  const pinned = ANIME_AUDIO_PINNED.map((c) => ({ value: c, label: languageName(c) ?? c }));
  return [SAME_CHOICE, ORIGINAL_CHOICE, ...pinned, none, ...languages.filter((c) => !ANIME_AUDIO_PINNED.includes(String(c.value)))];
}

const animeSubtitleChoices = (current: Value): Choice[] => [SAME_CHOICE, ...languageChoices(ownLanguage(current), "Off")];

// prettier-ignore
const METADATA_LANGUAGES = [
  "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT", "pt-PT", "pt-BR", "nl-NL", "sv-SE", "da-DK", "nb-NO",
  "fi-FI", "pl-PL", "cs-CZ", "hu-HU", "ro-RO", "el-GR", "tr-TR", "ru-RU", "uk-UA", "ar-SA", "he-IL", "hi-IN", "th-TH",
  "vi-VN", "id-ID", "ja-JP", "ko-KR", "zh-CN", "zh-TW",
];
const localeNames = new Intl.DisplayNames(undefined, { type: "language" });
const localeLabel = (code: string) => {
  try {
    return localeNames.of(code) ?? code;
  } catch {
    return code;
  }
};

/** The metadata languages (plus the current one if it isn't in the list), named in the UI's language. */
export function metadataLanguageChoices(current: Value): Choice[] {
  const code = String(current ?? "");
  const codes = code && !METADATA_LANGUAGES.includes(code) ? [code, ...METADATA_LANGUAGES] : METADATA_LANGUAGES;
  return codes.map((c) => ({ value: c, label: localeLabel(c) }));
}

const opts = <V extends Value>(pairs: readonly (readonly [V, string])[]): Choice<V>[] => pairs.map(([value, label]) => ({ value, label }));

export const RESOLUTION_CHOICES: Choice<number>[] = opts([
  [0, "Any"],
  [2160, "4K"],
  [1440, "1440p"],
  [1080, "1080p"],
  [720, "720p"],
  [480, "480p"],
]);

type Entry = Omit<SettingDef, "page">;
type Extra = string | Pick<SettingDef, "caption" | "controlLabel" | "invalidates" | "tv">;
type ChoiceSpec = readonly (readonly [Value, string])[] | Choice[] | ((current: Value) => Choice[]);
type NumberSpec = Omit<Extract<Control, { kind: "number" }>, "kind">;

const TOGGLE: Control = { kind: "toggle" };
const asExtra = (x?: Extra) => (typeof x === "string" ? { tv: x } : x);
const toChoices = (c: ChoiceSpec): Control => ({
  kind: "choice",
  choices: typeof c === "function" ? c : c.length > 0 && Array.isArray(c[0]) ? opts(c as readonly (readonly [Value, string])[]) : (c as Choice[]),
});
const page = (pg: PageId, entries: Entry[]): SettingDef[] => entries.map((d) => ({ ...d, page: pg }));
const row = (id: string, title: string, keywords: string): Entry => ({ id, title, keywords });
const p = (key: keyof Prefs): Bind => ({ store: "prefs", key });
const s = (key: keyof Settings, fallback: Value): Bind => ({ store: "settings", key, fallback });
const tog = (id: string, bind: Bind, title: string, keywords: string, extra?: Extra): Entry => ({ id, title, keywords, bind, control: TOGGLE, ...asExtra(extra) });
const togP = (key: keyof Prefs, title: string, keywords: string, extra?: Extra) => tog(key, p(key), title, keywords, extra);
const togS = (key: keyof Settings, fallback: boolean, title: string, keywords: string, extra?: Extra) => tog(key, s(key, fallback), title, keywords, extra);
const ch = (id: string, bind: Bind, title: string, keywords: string, choices: ChoiceSpec, extra?: Extra): Entry => ({
  id, title, keywords, bind, control: toChoices(choices), ...asExtra(extra),
});
const chP = (key: keyof Prefs, title: string, keywords: string, choices: ChoiceSpec, extra?: Extra) => ch(key, p(key), title, keywords, choices, extra);
const chS = (key: keyof Settings, fallback: Value, title: string, keywords: string, choices: ChoiceSpec, extra?: Extra) =>
  ch(key, s(key, fallback), title, keywords, choices, extra);
const num = (id: string, bind: Bind, title: string, keywords: string, spec: NumberSpec, extra?: Extra): Entry => ({
  id, title, keywords, bind, control: { kind: "number", ...spec }, ...asExtra(extra),
});
const numP = (key: keyof Prefs, title: string, keywords: string, spec: NumberSpec, extra?: Extra) => num(key, p(key), title, keywords, spec, extra);
const numS = (key: keyof Settings, fallback: number, title: string, keywords: string, spec: NumberSpec, extra?: Extra) =>
  num(key, s(key, fallback), title, keywords, spec, extra);

export const SETTINGS: SettingDef[] = [
  ...page("account", [
    row("email", "Email", "sign in address sync cloud"),
    row("profiles", "Profiles", "switch who's watching"),
    row("manageProfiles", "Manage profiles", "edit add remove avatar"),
    row("secrets", "API keys and addons", "sync encrypt encrypted passphrase keys addons secret"),
    chP("shareSetup", "Share add-ons and keys", "profiles addons api keys device shared separate per profile account accounts", [
      ["none", "Not shared"], ["account", "Between this account's profiles"], ["device", "With every account on this device"],
    ]),
    row("copySetup", "Add-ons and Keys", "copy addons api keys profile guest device start"),
    row("stremioImport", "Import from Stremio", "import move switch library history watched progress addons export json file"),
    row("letterboxdImport", "Import from Letterboxd", "import letterboxd watchlist watched diary films movies export zip csv file"),
    row("polarityExport", "Export library and history", "export backup save download library history watched progress playlists json csv spreadsheet file"),
    row("polarityImport", "Import a Polarity export", "import restore backup move device profile library history playlists json file"),
    row("friendsEnabled", "Friends", "friends friend code list online invite watch party join social"),
    row("friendsOnline", "Who sees you're online", "friends privacy online status presence hide invisible"),
    row("friendsWatching", "Who sees what you watch", "friends privacy watching activity title hide"),
    row("friendsJoin", "Friends can join your watch party", "friends join watch party one tap privacy"),
    row("deleteAccount", "Delete account", "danger remove erase"),
  ]),

  ...page("playback", [
    togS("autoPickSource", true, "Play the best source automatically", "autoplay stream", "Play the Best Source Right Away"),
    togS("autoplayNext", true, "Play the next episode automatically", "autoplay binge", "Play Next Episode Automatically"),
    numS("autoplayCountdown", 8, "Countdown", "autoplay next episode timer seconds up next", { min: 3, max: 60, unit: "sec" }, "Up Next Countdown"),
    numS("stillWatchingAfter", 0, "Ask if you're still watching", "are you still watching sleep timer autoplay stop", {
      min: 0, max: 12, unit: "episodes", zero: "Never", label: (n) => (n === 0 ? "Never" : `After ${n} episode${n === 1 ? "" : "s"}`),
    }, "Ask “Still Watching?”"),
    chS("nextUpTiming", "credits", "Show Up Next", "next episode card credits end post-play", [
      ["credits", "When the credits start"], ["end", "At the very end"],
    ]),
    togS("autoSkip", false, "Skip intros", "opening credits auto skip intro", "Skip Intros"),
    row("autoSkipRecaps", "Skip recaps", "previously on auto skip recap"),
    numP("autoSkipDelay", "Wait before skipping", "auto skip intro recap countdown timer delay seconds", { min: 0, max: 15, unit: "sec", zero: "Don't wait" }, "Skip Countdown"),
    togP("preferFileChapters", "Use the file's own chapters for intros", "intro recap credits skip chapters introdb"),
    togS("resumePlayback", true, "Resume where you left off", "continue position start beginning", "Resume Where You Left Off"),
    numS("resumeRewind", 0, "Back up when resuming", "rewind resume seconds", { min: 0, max: 60, unit: "sec", zero: "Don't" }),
    numS("watchedThreshold", 92, "Count as watched at", "watched threshold percent played finished mark", { min: 50, max: 100, unit: "%" }, { invalidates: [["continue"], ["history"]] }),
    chP("autoDownloadNext", "Keep the next episodes downloaded", "download next episodes automatically rolling offline queue", [[0, "Off"], [1, "1"], [2, "2"], [3, "3"], [5, "5"]]),
    togP("autoDownloadRemoveWatched", "Remove downloaded episodes once watched", "delete downloads watched episodes free space automatically"),
    togS("startFullscreen", false, "Start in fullscreen", "full screen"),
    togP("pauseOnMinimize", "Pause when minimized", "minimise background"),
    chP("discordPresence", "Show on Discord", "discord rich presence status activity profile privacy", [
      ["off", "Off"], ["app", "That you're watching"], ["title", "What you're watching"],
    ]),
    chP("discordJoin", "Who can join from Discord", "discord watch party join invite ask friends button", [
      ["nobody", "Nobody"], ["ask", "Ask me"], ["anyone", "Anyone who sees it"],
    ]),
    row("rememberSpeed", "Remember playback speed", "rate faster slower default"),
    chP("holdSpeed", "Press and hold to speed up", "hold long press fast forward 2x speed faster", [[0, "Off"], [1.5, "1.5x"], [2, "2x"], [3, "3x"]]),
    togP("showPlayingFormat", "Show what's playing under the title", "quality resolution hdr dolby vision atmos audio format language badge info stats", "Show Picture and Sound Format"),
    togP("pauseShowsControls", "Show the controls when paused", "pause controls overlay hide osd clean picture screenshot", "Show Controls When Paused"),
    togP("pauseDetails", "Show details while paused", "pause screen details cast actors overview synopsis description dim idle", "Show Details While Paused"),
    togP("loadingDetails", "Detailed loading information", "loading steps log debug details"),
    chS("timeDisplay", "remaining", "Clock", "time remaining elapsed ends at end time", [
      ["remaining", "Time left"], ["elapsed", "Elapsed / total"], ["endsAt", "Ends at"],
    ]),
    numS("seekStep", 10, "Skip forward and back", "seek amount seconds arrow keys", { min: 1, max: 120, unit: "sec", tvStep: 5 }, "Seek Step"),
    numS("controlsHideSecs", 2, "Hide controls after", "overlay timeout auto hide", { min: 1, max: 15, unit: "sec" }),
    chS("clickAction", "toggle", "Clicking the video", "click pause tap", [["toggle", "Plays or pauses"], ["controls", "Shows the controls"]]),
    chS("wheelAction", "volume", "Scrolling over the video", "mouse wheel scroll volume seek", [
      ["volume", "Changes volume"], ["seek", "Skips back and forward"], ["none", "Does nothing"],
    ]),
  ]),

  ...page("sources", [
    chS("maxResolution", 0, "Highest quality", "resolution 4k 1080p 720p max limit filter", RESOLUTION_CHOICES, { invalidates: SOURCES_STALE, tv: "Highest Quality" }),
    numS("maxMovieSizeGb", 0, "Largest movie file", "size gb limit filter", { min: 0, max: 100, step: 0.5, unit: "GB", zero: "Any size" }, { invalidates: SOURCES_STALE }),
    numS("maxEpisodeSizeGb", 0, "Largest episode file", "size gb limit filter", { min: 0, max: 30, step: 0.5, unit: "GB", zero: "Any size" }, { invalidates: SOURCES_STALE }),
    togS("hideCam", true, "Hide cinema recordings", "cam telesync ts filter", { invalidates: SOURCES_STALE, tv: "Hide CAM Recordings" }),
    row("excludeKeywords", "Hide Sources Containing", "keywords exclude words filter hc 3d"),
    chS("sourceSort", "best", "Sort by", "source list order sort", [
      ["best", "Best match"], ["quality", "Highest quality"], ["sizeDesc", "Largest file"], ["sizeAsc", "Smallest file"],
    ], { invalidates: SOURCES_STALE, tv: "Sort Sources By" }),
    togS("preferScreenResolution", true, "Match my screen", "resolution display 4k 1080p recommended monitor", { invalidates: SOURCES_STALE, tv: "Match My Screen" }),
    togS("sourceFiltersHide", false, "Filters hide other sources", "filter strict soft sort order language audio source group", {
      caption: "Off sorts matches first instead of hiding the rest", invalidates: SOURCES_STALE, tv: "Filters Hide Other Sources",
    }),
    row("sourceAutoTags", "Turn On When Available", "dolby vision hdr remux atmos tags filters automatic"),
    numP("torrentCacheGb", "Torrent cache limit", "torrent cache disk space size limit", { min: 0, max: 200, step: 5, unit: "GB", zero: "No limit", tvStep: 10 }, "Torrent Cache Limit"),
    numP("torrentSpeedMbps", "Torrent download limit", "torrent bandwidth speed limit download mbps", { min: 0, max: 1000, step: 5, unit: "Mbit/s", zero: "No limit", tvStep: 10 }),
    numP("torrentUploadMbps", "Torrent upload limit", "torrent bandwidth speed limit upload share mbps", { min: 0, max: 100, step: 1, unit: "Mbit/s", tvStep: 2 }, "Torrent Upload Limit"),
    togP("torrentNotice", "Explain torrent playback first", "torrent notice explanation first time warning"),
    togP("torrentKeepSharing", "Keep sharing after playback", "torrent seed share upload after playback", "Keep Sharing After Playback"),
    togP("torrentMobileData", "Play torrent streams on mobile data", "torrent mobile data cellular metered wifi plan", "Torrents on Mobile Data"),
  ]),

  ...page("subtitles", [
    chS("audioLanguage", "", "Audio", "audio language dub", audioChoices, { controlLabel: "Audio language", tv: "Audio Language" }),
    chS("subtitleLanguage", "", "Subtitles", "subtitle language captions", (current) => languageChoices(current, "Off"), { controlLabel: "Subtitle language", tv: "Subtitles" }),
    chS("subtitleMode", "always", "Show subtitles", "foreign audio forced only when", [["always", "Always"], ["foreign", "Only for foreign audio"]]),
    togP("preferSdh", "Prefer subtitles for the deaf and hard of hearing", "sdh cc closed captions hearing impaired deaf accessibility sound effects", "Prefer SDH Subtitles"),
    togP("secondSubtitles", "Show a second subtitle", "dual subtitles two languages secondary learn language bilingual", "Second Subtitle"),
    chP("secondSubtitleLanguage", "Second subtitle language", "dual subtitles secondary language", (current) => languageChoices(current, "None"), { controlLabel: "Second subtitle language" }),
    togP("dialogueBoost", "Boost dialogue", "voices clear center centre channel surround stereo quiet speech"),
    togP("volumeLeveling", "Even out volume", "night mode loudness normalize compression leveling"),
    chP("drcProfile", "Dynamic range", "drc dynamic range pure audiophile living room late night compression", [
      ["pure", "Pure"], ["livingRoom", "Living Room"], ["lateNight", "Late Night"],
    ]),
    chP("maxVolume", "Volume goes up to", "volume boost louder amplify 150 200 percent quiet max maximum", MAX_VOLUMES.map((v) => ({ value: v, label: `${v * 100}%` })), "Volume Goes Up To"),
    togP("passthrough", "Send surround sound to my receiver", "passthrough bitstream spdif hdmi optical receiver soundbar dolby dts truehd atmos", "Surround to Receiver (Passthrough)"),
    row("subtitleStyle", "Subtitle Style", "captions appearance"),
    row("subtitleDelay", "Delay", "subtitle sync offset timing"),
    row("subtitleFont", "Font", "subtitle typeface family opendyslexic dyslexia dyslexic accessibility"),
    row("subtitleSize", "Size", "subtitle text font"),
    row("subtitlePosition", "Position", "subtitle raise height"),
    row("subtitleColor", "Color", "subtitle colour text"),
    row("subtitleOpacity", "Opacity", "subtitle transparency"),
    row("subtitleOutline", "Outline", "subtitle edge stroke shadow"),
    row("subtitleBackground", "Background", "subtitle box"),
  ]),

  ...page("appearance", [
    row("colorScheme", "Colour scheme", "color light dark mode system appearance white"),
    row("accentColor", "Accent colour", "colour color accent highlight tint theme"),
    row("uiScale", "Interface size", "zoom scale bigger smaller text"),
    togP("classicDesktop", "Classic layout", "layout old previous classic navbar design tab bar"),
    chS("cardSize", "medium", "Card size", "posters thumbnails bigger smaller", [["small", "Small"], ["medium", "Medium"], ["large", "Large"]]),
    chS("uiFont", "polarity", "Font", "text typeface polarity sans inter system testsans readability", [
      ["polarity", "Polarity Sans"], ["inter", "Inter"], ["system", "System"], ["testsans", "TestSans (local)"],
    ]),
    chS("reduceMotion", "system", "Reduce motion", "animations accessibility", [["system", `Match ${osName}`], ["on", "On"], ["off", "Off"]]),
    togP("pageBackdrop", "Show page background", "background backdrop blur detail title page ambient solid black white"),
    numP("pageBackdropIntensity", "Background intensity", "background backdrop intensity opacity strength dim blur title page", { min: 10, max: 100, step: 5, unit: "%" }),
  ]),

  ...page("browsing", [
    row("startPage", "Open the app on", "start page startup home library"),
    chS("language", "en-US", "Titles and descriptions", "metadata language tmdb", (current) => metadataLanguageChoices(current), {
      invalidates: [["catalog"], ["discover"], ["meta"], ["featured"], ["recommend"]],
    }),
    togS("trailerAutoplay", true, "Play trailers on title pages", "trailer autoplay background video", "Play Trailers on Title Pages"),
    togS("trailerSound", false, "Automatic trailer sound", "trailer muted audio volume with sound", "Automatic Trailer Sound"),
    togS("showCalendar", false, "Show the Calendar", "calendar upcoming episodes schedule air dates new", "Calendar"),
    togS("heroAutoplay", true, "Rotate the featured titles", "carousel hero autoplay"),
    togS("showContinueWatching", true, "Show Continue Watching", "home row", "Continue Watching"),
    togP("hideWatched", "Hide watched titles", "watched seen finished hide filter home discover shelves recommendations", "Hide Watched Titles"),
    row("hiddenTitles", "Hidden titles", "hidden hide unhide never show again blocked titles home discover"),
    togS("hideEpisodeThumbs", false, "Blur unwatched episode pictures", "spoilers thumbnails stills"),
    togS("hideEpisodeDescriptions", false, "Hide unwatched episode descriptions", "spoilers synopsis summary"),
    chP("matureContent", "Mature content", "nsfw ecchi family friendly kids blur hide adult", [
      ["show", "Show"], ["blur", "Blur posters"], ["hide", "Hide"],
    ], { caption: "Ecchi anime", tv: "Mature Anime" }),
    chP("viewingLimit", "Hide titles rated above", "age rating certification parental kids family children limit pg", [
      { value: 0, label: "No limit" }, ...LIMIT_STEPS.map((age) => ({ value: age, label: String(age) })),
    ], { invalidates: [["catalog"], ["discover"], ["featured"]], tv: "Age Limit" }),
    togP("viewingHideUnrated", "Also hide titles without a rating", "age rating unrated certification parental kids", "Hide Unrated Titles"),
    togP("searchSuggestions", "Suggest genres", "search suggestions genres dropdown"),
    togP("saveRecentSearches", "Remember recent searches", "history privacy"),
    togS("showCardTitles", false, "Show titles", "cards names"),
    row("showCardDetails", "Show details", "cards year"),
    togS("showCardRatings", false, "Show IMDb ratings", "cards rating score badge imdb posters", "IMDb Ratings on Cards"),
    chS("cardRatingPosition", "poster", "Rating position", "imdb badge on poster under corner overlay", [
      ["poster", "On the poster"], ["below", "Under the poster"],
    ], "Rating Position"),
    togS("ratingColors", false, "Colour-code IMDb ratings", "color colour rating score badge imdb yellow green red"),
    chS("episodeLayout", "row", "Default layout", "episodes list grid", [["row", "Row"], ["list", "List"]], { controlLabel: "Episode layout" }),
  ]),

  ...page("anime", [
    togP("animeEnabled", "Show Anime", "anime section tab hide remove turn off disable", "Show Anime"),
    chP("animeTitles", "Anime titles", "anime romaji english japanese native names language", [
      ["english", "English"], ["romaji", "Romaji"], ["native", "Japanese"],
    ], "Titles"),
    chP("animeVoices", "Voice actors", "anime dub sub seiyuu japanese english characters", [["japanese", "Japanese"], ["english", "English"]]),
    chS("animeAudioLanguage", SAME_AS_OTHERS, "Audio", "anime audio language dub sub japanese original voices", animeAudioChoices, {
      controlLabel: "Audio language for anime", tv: "Anime Audio",
    }),
    chS("animeSubtitleLanguage", SAME_AS_OTHERS, "Subtitles", "anime subtitle language captions subs", animeSubtitleChoices, {
      controlLabel: "Subtitle language for anime", tv: "Anime Subtitles",
    }),
    row("animeShelves", "Shelves", "anime rows featured carousel airing today season trending upcoming top rated popular movies genres"),
    togP("animeCardTitles", "Show titles & details", "anime cards posters titles captions names details year format"),
    togP("animeCardPeek", "Hover preview", "anime hover preview popover synopsis description tooltip discovery"),
    togP("animeCardScores", "Show scores", "anime anilist rating badge cards posters", "Scores"),
    chP("animeScoreFormat", "Score format", "anime anilist rating percent out of ten", [
      ["ten", "Out of ten (8.6)"], ["percent", "Percentage (86%)"],
    ], "Score Format"),
    togP("animeCardCountdown", "Show airing countdowns", "anime next episode timer cards posters", "Airing Countdowns"),
    togP("animeSeparateEntries", "Seasons as separate shows", "anime franchise seasons split separate entries group ungroup cours parts movies", "Seasons as Separate Shows"),
    chP("animeReadOn", "Open manga and novels on", "anime manga novel light novel one-shot myanimelist mal anilist franchise browser", [
      ["myanimelist", "MyAnimeList"], ["anilist", "AniList"],
    ]),
    togP("animeHideUnplayable", "Only shows and films in Also in This Franchise", "anime manga novel music video pv short franchise hide unplayable"),
    togP("animeScheduleAll", "List every show", "anime schedule shorts regional all"),
    togP("animeSkipFiller", "Skip filler episodes", "anime filler canon skip hide"),
    togP("animeHideRecaps", "Hide recap episodes", "anime recap skip"),
    togP("animeNo4k", "Hide 4K sources", "anime 4k 2160p upscale ai sources quality"),
    row("animePreferredGroups", "Preferred Release Groups", "anime release group preferred favourite favorite sources top priority"),
    togP("animeSpoilerTags", "Show spoiler tags", "anime tags spoilers anilist"),
  ]),

  ...page("controls", [
    row("tvMode", "TV mode", "couch fullscreen remote"),
    togP("showTvButton", "TV mode button in the top bar", "tv navbar hide show button icon"),
    togP("uiSounds", "Interface sounds", "audio clicks", "Interface Sounds"),
    chP("uiSoundPack", "Sound pack", "interface sounds", [
      ["ambient", "Ambient"], ["soft", "Soft tap"], ["wood", "Wood"], ["glass", "Glass"], ["pluck", "Pluck"], ["classic", "Classic"],
    ], "Sound Pack"),
    numP("uiSoundVolume", "Sound volume", "interface sounds loudness", { min: 5, max: 100, step: 5, unit: "%", scale: 100, tvStep: 10 }, "Sound Volume"),
    togP("swipeGestures", "Swipe gestures in the player", "touch swipe gesture volume brightness phone tablet drag", {
      caption: "Left for brightness, right for volume",
    }),
    row("shortcuts", "Keyboard Shortcuts", "keybinds hotkeys keys"),
  ]),

  ...page("controller", [
    togP("controllerAlerts", "Connection notices", "controller gamepad toast", "Controller Notices"),
    togP("suggestTvMode", "Suggest TV mode", "controller gamepad"),
    chP("padLabels", "Button labels", "controller gamepad xbox playstation nintendo glyphs icons", [
      ["auto", "Match the controller"], ["xbox", "Xbox"], ["playstation", "PlayStation"], ["nintendo", "Nintendo"],
    ], "Button Labels"),
    togP("padHints", "Button hints", "controller gamepad bottom bar help", "Button Hints"),
    togP("padStick", "Left stick moves too", "controller gamepad analog thumbstick navigation", "Move With the Left Stick"),
    chP("padStickSensitivity", "Stick sensitivity", "controller gamepad analog deadzone", [
      ["low", "Low (tilt further)"], ["normal", "Normal"], ["high", "High (a light touch)"],
    ], "Stick Sensitivity"),
    chP("padRepeat", "Repeat speed", "controller gamepad dpad d-pad hold scroll fast", [["slow", "Slow"], ["normal", "Normal"], ["fast", "Fast"]], "Repeat Speed"),
    row("padNav", "Buttons while browsing", "controller gamepad buttons remap bindings dpad d-pad"),
    row("padPlayer", "Buttons in the player", "controller gamepad buttons remap bindings"),
  ]),

  ...page("addons", [
    row("addonsInstalled", "Installed", "add-ons addons remove"),
    row("addonUrl", "Install from URL", "add-on addon manifest stremio"),
    row("addonCatalogsHome", "Lists on Home", "add-on addons catalogs catalog rows shelves home order"),
    togP("stremioLinks", "Open Stremio links in Polarity", "stremio links install button scheme handler default app"),
  ]),

  ...page("marketplace", [
    row("openSubtitles", "OpenSubtitles", "add-ons addons subtitles captions install store"),
    row("marketplace", "Search add-ons", "add-on marketplace addons store browse install plugins"),
  ]),

  ...page("services", [
    row("tmdbKey", "Artwork and episode info", "tmdb api key metadata posters"),
    row("ratingsKeys", "Critic and audience scores", "rotten tomatoes metacritic letterboxd trakt mdblist omdb ratings reviews"),
    row("seekrKey", "Timeline previews", "seekr thumbnails scrubbing"),
    row("anilist", "AniList", "anime list account link sign in import tracking"),
    row("mal", "MyAnimeList", "mal anime list account link sign in import tracking"),
    row("trakt", "Trakt", "trakt scrobble history watchlist ratings account link sign in import tracking"),
    row("simkl", "Simkl", "simkl scrobble history watchlist ratings anime list account link sign in import tracking"),
    togP("askRating", "Ask for a rating after finishing", "rate rating stars score prompt ask finish ended trakt simkl"),
  ]),

  ...page("advanced", [
    togP("hwdec", "Hardware decoding", "gpu hwdec green glitches black"),
    chP("hdrOutput", "HDR video", "hdr dolby vision tone mapping washed out grey dark colours colors sdr display screen", [
      ["auto", "Automatic"], ["screen", "HDR on this screen"], ["sdr", "Convert to SDR"],
    ]),
    chP("subtitleHdrPeak", "Subtitle brightness in HDR", "hdr subtitles bright glare blinding dim nits white", [
      ["auto", "Full"], ["sdr", "Standard"], ["dim", "Dim"],
    ]),
    chP("deband", "Smooth colour banding", "deband gradients color cambi auto", [["off", "Off"], ["auto", "Auto"], ["on", "On"]]),
    chP("frameRateMatch", "Match frame rate", "frame rate refresh hz judder 24p display resample seamless", [
      ["off", "Off"], ["seamless", "Seamless"], ["always", "Always"],
    ]),
    chP("cropMode", "Crop", "autocrop crop letterbox black bars ultrawide 21:9 aspect fit fill window zoom pan scan",
      CROP_MODES.map((value) => ({ value, label: cropModeLabel(value) })), "Crop"),
    togP("autocropLookahead", "Look ahead for bar changes", "autocrop crop black bars lookahead scene cut", { caption: "Uses extra bandwidth" }),
    togP("autocropEveryFrame", "Check every frame for black bars", "autocrop crop black bars every frame detector cpu disk", { caption: "High CPU, GPU and disk usage" }),
    chP("buffer", "Buffer", "cache read ahead memory stutter", [["small", "Small (30 s)"], ["normal", "Normal (90 s)"], ["large", "Large (5 min)"]]),
    togP("mpvUserConfig", "Use my own mpv settings", "mpv conf config custom options shaders glsl anime4k upscale scripts lua input advanced", {
      caption: "Reads mpv.conf, input.conf, scripts and shaders",
    }),
    row("mpvConfigFolder", "mpv folder", "mpv conf config folder open shaders scripts"),
    row("resetSettings", "Reset all settings", "defaults restore"),
  ]),

  ...page("about", [row("version", "Version", "about build number")]),

  ...page("notifications", [
    togP("notifyEpisodes", "New episodes", "notify notification alert episode air aired out"),
    togP("notifySeasons", "New seasons", "notify notification alert season premiere"),
    chP("notifyScope", "Shows to follow", "notify notification library started watching", [
      ["library", "Everything in my library"], ["started", "Only shows I've started"],
    ]),
    chP("notifyPacing", "Notification pace", "notify notification pacing quiet balanced digest frequency spam", [
      ["quiet", "Quiet"], ["balanced", "Balanced"], ["all", "All"],
    ], { caption: "Balanced: 1/day, 5/week · Quiet: 3/week" }),
    togP("notifyDownloads", "Downloads", "notify notification alert download finished failed"),
  ]),

  ...page("about", [
    row("softwareUpdate", "Software update", "check for updates upgrade new version install"),
    togP("autoDownloadUpdates", "Download updates automatically", "auto update background"),
    row("releaseNotes", "Release notes", "changelog what's new"),
    row("credits", "Data sources", "credits attribution tmdb anilist thetvdb licence"),
    row("privacyPolicy", "Privacy Policy", "privacy data gdpr personal delete export"),
    row("termsOfUse", "Terms of Use", "terms conditions rules legal"),
    row("animeCache", "Anime data", "cache clear filler recap anime-lists ids storage disk anilist shelves"),
    row("pickedTracks", "Picked tracks", "remembered audio subtitles subtitle delay per source clear forget"),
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
  if (control.unit === "%") return `${n}%`;
  return control.unit ? `${n} ${control.unit}` : String(n);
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
