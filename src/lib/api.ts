import { call as native, channel } from "./platform/bridge";
import { noteSaveFailure } from "./errors";
import { playContext } from "./anime/playContext";
import { isKitsuId, kitsuMeta } from "./anime/kitsu";
import type {
  AnimeBrowsePage,
  AnimeBrowseQuery,
  AnimeCharacter,
  AnimeHomeCatalog,
  AnimeItem,
  AnimeRichDetails,
  AnimeShowInfo,
  CacheInfo,
  Imported,
  ContentType,
  EpisodeRating,
  LetterboxdList,
  ExternalRatings,
  InstalledAddon,
  LibraryItem,
  Manifest,
  Meta,
  MetaPreview,
  PersonPage,
  Playable,
  Readiness,
  Progress,
  SecretsPlace,
  Settings,
  Stream,
  StreamsResult,
  SearchResults,
  SmartSearchResponse,
  SubtitleOption,
  VideoFile,
  SeekTrack,
  SkipSegments,
  ThumbResponse,
  LocalChanges,
  Pushed,
  SyncLibraryItem,
  TitleDisplay,
  TitleRef,
  TorrentLink,
} from "./types";
import { settingsChanged } from "./settings/changes";
import type { AnimeLink } from "./library/identity";
import type { EpisodeOrder, EpisodeOrderInfo } from "./library/episodeOrder";
import type { ExportPlaylist } from "./library/polarityExport";
import type { DiscordActivity } from "./playback/discordPresence";
import type { TorrentLimits } from "./playback/torrent";
import type { LookaheadState } from "./playback/lookahead";

/** A native command; a change it couldn't save is reported app-wide (errors.ts onSaveFailure) and still rejects. */
const call = <T = unknown>(command: string, args?: Record<string, unknown>) =>
  native<T>(command, args).catch((e: unknown) => {
    noteSaveFailure(e);
    throw e;
  });

/** Pass a result through, telling settings sync something it covers changed. */
function changed<T>(value: T): T {
  settingsChanged();
  return value;
}

/** Thin typed wrappers over the Rust commands in src-tauri/src/commands.rs. */
export const api = {
  /** Opens an https page in the default browser. */
  openExternal: (url: string) => call<void>("open_external", { url }),
  /** Runs a WebAuthn passkey ceremony in the system browser and returns the serialized credential JSON. */
  passkeyHandoff: (baseUrl: string, mode: "register" | "authenticate", optionsJson: string) =>
    call<string>("passkey_handoff", { baseUrl, mode, optionsJson }),
  /** Cancels an in-flight system-browser passkey handoff listener, if any. */
  passkeyHandoffCancel: () => call<void>("passkey_handoff_cancel"),
  /** The anime cache folder (fillers.json, anime-list-mini.json, anime-catalog) and their size. */
  animeCache: () => call<CacheInfo>("anime_cache"),
  animeCacheClear: () => call<void>("anime_cache_clear"),
  /** Show-first anime home shelves (TMDB Discover + Jikan seasonal, hydrated in Rust). */
  animeHome: () => call<AnimeHomeCatalog>("anime_home"),
  /** One anime shelf or genre shelf, paged. */
  animeShelf: (shelf: string, genre?: string, page = 1) => call<AnimeBrowsePage>("anime_shelf", { shelf, genre: genre ?? null, page }),
  /** Airing schedule for a weekday ("monday".."sunday") or all days when omitted. */
  animeSchedule: (day?: string) => call<AnimeItem[]>("anime_schedule", { day: day ?? null }),
  /** Filterable/searchable anime browse grid. */
  animeBrowse: (query: AnimeBrowseQuery) => call<AnimeBrowsePage>("anime_browse", { query }),
  /** Instant 0ms local lookup of anime cross-IDs and season mappings for any tt/kitsu/mal id. */
  animeShowInfo: (id: string) => call<AnimeShowInfo>("anime_show_info", { id }),
  /** Lazy-loaded characters & voice actors for an anime (cached 7 days on disk). */
  animeCharacters: (malId: number) => call<AnimeCharacter[]>("anime_characters", { malId }),
  /** Lazy-loaded rich anime details (rankings, studios, facts, tags, official links & characters) in one request. */
  animeDetails: (anilistId?: number, malId?: number) =>
    call<AnimeRichDetails>("anime_details", { anilistId: anilistId ?? null, malId: malId ?? null }),
  /** `bound`: an age limit's highest film rating, which TMDB's discover lists apply (lib/catalog/viewingLimit.ts catalogBound). */
  catalog: (type: ContentType, id: string, skip = 0, genre?: string, bound?: { certCountry: string; certMax: string }) =>
    call<MetaPreview[]>("catalog", { ty: type, id, skip, genre, ...bound }),
  /** Titles like `id`, for "Because you watched …". */
  recommend: (type: ContentType, id: string) => call<MetaPreview[]>("recommend", { ty: type, id }),
  /** Films in a TMDB collection / franchise (`/collection/{id}`); empty without a TMDB key. */
  collection: (id: number) => call<MetaPreview[]>("collection", { id }),
  search: (query: string) => call<SearchResults>("search", { query }),
  /** Instant (< 3 ms, zero network) local semantic & typo-tolerant search across movies, shows, and anime. */
  smartSearch: (query: string, limit = 36) => call<SmartSearchResponse>("smart_search", { query, limit }),
  /** Local HTTP loopback origin for YouTube embeds on non-HTTP(S) webview schemes (fixes Error 153 on macOS). */
  youtubeEmbedOrigin: () => call<string>("youtube_embed_origin"),
  /** Films only, released in `year` where the catalog can narrow it (TMDB); Cinemeta answers the plain search. */
  searchMovies: (query: string, year?: number) => call<MetaPreview[]>("search_movies", { query, year: year ?? null }),
  // Rust resolves tt, kitsu:, and mal: directly (Fribb -> TMDB/Cinemeta, else Jikan); kitsuMeta stays as web fallback.
  meta: (type: ContentType, id: string) =>
    call<Meta>("meta", { ty: type, id }).catch((e) => (isKitsuId(id) ? kitsuMeta(type, id) : Promise.reject(e))),
  /** Lightweight `MetaMask::Display` projection (name/poster/backdrop only, skipping episodes & Cinemeta renumbering). */
  metaDisplay: (type: ContentType, id: string) =>
    call<Meta>("meta_display", { ty: type, id }).catch((e) => (isKitsuId(id) ? kitsuMeta(type, id) : Promise.reject(e))),
  /** The IMDb id of a TMDB title (a TMDB page opened in Polarity, #208); null without a TMDB key or when TMDB lists none. */
  imdbForTmdb: (type: ContentType, id: number) => call<string | null>("imdb_for_tmdb", { ty: type, id }),
  /** The orders a show can be watched in besides as aired (TMDB's episode groups); empty without a TMDB key. */
  episodeOrders: (id: string) => call<EpisodeOrderInfo[]>("episode_orders", { id }),
  /** One of those orders, its episodes as the show's own episode ids. */
  episodeOrder: (id: string, order: string) => call<EpisodeOrder>("episode_order", { id, order }),
  /** A person's page by TMDB id: who they are and their titles; fails as not found without a TMDB key. */
  person: (id: number) => call<PersonPage>("person", { id }),
  /**
   * Also asked by the episode's other ids; files are checked against its absolute number and a later season's titles too (anime).
   * `onPartial` gets the ranking so far each time an add-on answers before the last.
   */
  streams: (type: ContentType, videoId: string, onPartial: (partial: StreamsResult) => void = () => {}) => {
    const absolute = playContext.absolute(videoId);
    return call<StreamsResult>("streams", {
      ty: type,
      videoId,
      altIds: playContext.altIds(videoId) ?? null,
      absolute: absolute === undefined ? null : [absolute],
      seasonNames: playContext.seasonNames(videoId) ?? null,
      partial: channel(onPartial),
    });
  },
  resolveStream: (stream: Stream) => call<Playable>("resolve_stream", { stream }),
  /** Start playing a torrent source (replacing the one playing); its steps arrive as `player://torrent` with `stepId`. */
  torrentOpen: (stream: Stream, limits: TorrentLimits, stepId: number) => call<TorrentLink>("torrent_open", { stream, limits, stepId }),
  /** The player closed: stop the torrent and delete its files, unless the user keeps sharing. */
  torrentClose: (limits: TorrentLimits) => call<void>("torrent_close", { limits }),
  /** The link check mpv_load runs, for the built-in player: the URL to open, or why it won't play. `link`: as MpvMedia.load's. */
  streamProbe: (url: string, probeId: number, headers: Record<string, string> | null = null, link = false) =>
    call<string>("stream_probe", { url, probeId, headers, link }),
  /** One look at a source's link ahead of time (#21): ready to play, or why not. */
  streamReady: (url: string, headers: Record<string, string> | null = null) => call<Readiness>("stream_ready", { url, headers }),
  /** `file`: the playing stream's size and name, when its add-on gave them (subtitle add-ons match on them). */
  subtitles: (type: ContentType, videoId: string, file: VideoFile = {}) =>
    call<SubtitleOption[]>("subtitles", { ty: type, videoId, videoSize: file.size ?? null, filename: file.name ?? null }),
  subtitleVtt: (url: string) => call<string>("subtitle_vtt", { url }),
  /** A logo's or backdrop's bytes, for measuring a picture whose host sends no CORS headers (#354). */
  pictureBytes: (url: string) => call<ArrayBuffer>("picture_bytes", { url }),
  seekPreviews: (videoId: string, durationMs: number) =>
    call<SeekTrack | null>("seek_previews", { videoId, durationMs }),
  skipSegments: (videoId: string) => call<SkipSegments>("skip_segments", { videoId }),
  seekrValidate: (key: string) => call<string | null>("seekr_validate", { key }),
  /** Rotten Tomatoes, Metacritic, Letterboxd… (empty without a ratings key in Settings → Services). */
  ratings: (type: ContentType, id: string) => call<ExternalRatings>("ratings", { ty: type, id }),
  /** A show's IMDb rating for each episode (Episode Ratings); none known is an empty list. */
  episodeRatings: (imdbId: string) => call<EpisodeRating[]>("episode_ratings", { imdbId }),
  /** A public Letterboxd list read from its link (Import Playlist): its name and films in order. */
  letterboxdList: (url: string) => call<LetterboxdList>("letterboxd_list", { url }),

  addons: () => call<InstalledAddon[]>("addons_list"),
  /** The add-ons the app installs itself, by manifest URL. */
  bundledAddons: () => call<string[]>("addons_bundled"),
  /** A page of an installed add-on's catalog (#206); `extra` only what the manifest declares (lib/catalog/addonCatalogs.ts). */
  addonCatalog: (addon: string, type: ContentType, id: string, extra: [string, string][] = []) =>
    call<MetaPreview[]>("addon_catalog", { addon, ty: type, id, extra }),
  /** An add-on's manifest, read without installing it (an install link's confirmation, #163). */
  previewAddon: (url: string) => call<Manifest>("addon_preview", { url }),
  installAddon: (url: string) => call<InstalledAddon>("addon_install", { url }).then(changed),
  removeAddon: (id: string) => call<void>("addon_remove", { id }).then(changed),
  /** Off: the add-on stays installed but is asked for nothing (this device only). */
  setAddonEnabled: (id: string, enabled: boolean) => call<void>("addon_set_enabled", { id, enabled }),
  /** The order add-ons are asked in, as manifest ids. */
  reorderAddons: (ids: string[]) => call<void>("addon_reorder", { ids }),

  library: () => call<LibraryItem[]>("library_list"),
  toggleLibrary: (item: MetaPreview) => call<boolean>("library_toggle", { item }),
  progressFor: (metaId: string) => call<Progress[]>("progress_for", { metaId }),
  saveProgress: (progress: Progress) => call<void>("progress_save", { progress }),
  /** In one save; the last entry counts as the most recently touched. */
  saveProgressMany: (progress: Progress[]) => call<void>("progress_save_many", { progress }),
  /** Library items and progress from another app, keeping their times; newer entries here win. */
  importLibrary: (library: LibraryItem[], progress: Progress[]) => call<Imported>("library_import", { library, progress }),
  /**
   * Writes the profile's library and history where the user picks (desktop save dialog): "json" to
   * import again, "csv" for a spreadsheet. Resolves to the file's name, or null when cancelled.
   */
  exportLibrary: (format: "json" | "csv", playlists: ExportPlaylist[]) => call<string | null>("library_export", { format, playlists }),
  /** A Polarity export's anime links, keeping their times; newer ones here win. Resolves to how many were added. */
  importAnimeLinks: (links: AnimeLink[]) => call<number>("anime_links_import", { links }),
  continueWatching: () => call<Progress[]>("continue_watching"),
  /** The latest video per title you've watched (finished or under way), newest first. */
  watchHistory: () => call<Progress[]>("watch_history"),
  /**
   * Record which id an anime is played from; library and progress kept under
   * its other ids move onto it (docs/anime-identity.md). `updatedAt` is set by
   * the backend. Resolves to whether anything changed.
   */
  linkAnime: (link: Omit<AnimeLink, "updatedAt">) =>
    call<boolean>("link_anime", { link: { ...link, updatedAt: 0 } }),
  unlinkAnime: (anilist: number) => call<boolean>("unlink_anime", { anilist }),
  animeLinks: () => call<AnimeLink[]>("anime_links"),

  // Profile spaces & sync (src-tauri/src/sync.rs). `space` = profile id.
  activateSpace: (space: string | null) => call<void>("space_activate", { space }),
  importLocalInto: (space: string) => call<void>("space_import_local", { space }),
  forgetSpace: (space: string | null) => call<void>("space_forget", { space }),
  syncChanges: (space: string) => call<LocalChanges>("sync_changes", { space }),
  syncMarkPushed: (space: string, pushed: Pushed) => call<void>("sync_mark_pushed", { space, pushed }),
  /** `links: null` leaves the links alone (the server has none to give). */
  syncApply: (space: string, remote: { library: SyncLibraryItem[]; progress: Progress[]; links: AnimeLink[] | null }, pulledAt: string | null) =>
    call<boolean>("sync_apply", { space, ...remote, pulledAt }),

  /** Titles pulled without a name, most recent first; `fillDisplay` fills in what was found. */
  untitled: (space: string) => call<TitleRef[]>("space_untitled", { space }),
  fillDisplay: (space: string, found: TitleDisplay[]) => call<boolean>("space_fill_display", { space, found }),

  settings: () => call<Settings>("settings_get"),
  saveSettings: (settings: Settings) => call<Settings>("settings_set", { settings }).then(changed),
  /** Every setting as it is until changed (settings sync sends only what differs). */
  settingsDefaults: () => call<Settings>("settings_defaults"),
  /** Defaults again, keeping API keys and the metadata language. */
  resetSettings: () => call<Settings>("settings_reset").then(changed),

  mpvAvailable: () => call<boolean>("mpv_available"),
  /** Whether keyless native scrub thumbnails can run on this device (an `mpv` executable is available). */
  mpvThumbsAvailable: () => call<boolean>("mpv_thumbs_available").catch(() => false),
  /** Grab (or fetch from cache) a keyless scrub thumbnail near `timeS` for the currently playing mpv video. */
  mpvThumb: (timeS: number, durationS: number) =>
    call<ThumbResponse>("mpv_thumb", { timeS, durationS }).catch((): ThumbResponse => ({ status: "unavailable", reason: "no-reader" })),
  /** Save the picture on screen, with subtitles, to Pictures/Polarity; resolves to the file's name. */
  screenshot: (title: string, at: number) => call<string>("mpv_screenshot", { title, at }),
  /** Show the last screenshot in the file manager. */
  revealScreenshot: () => call<void>("mpv_screenshot_reveal"),
  /** Other players installed here that a video can be handed to (desktop). */
  externalPlayers: () => call<{ id: string; name: string }[]>("external_players").catch(() => []),
  /** Play in one of them, from `start` seconds; `headers` are the add-on's request headers. */
  externalPlay: (player: string, url: string, title: string, start: number, headers: Record<string, string> | null) =>
    call<void>("external_play", { player, url, title, start, headers }),
  /** Open the user's own mpv folder (Settings → Advanced → "Use my own mpv settings"). */
  openMpvFolder: () => call<void>("mpv_config_folder"),
  /** Desktop, mpv: a subtitle file chosen in the system's dialog, added and shown; false when cancelled. */
  pickSubtitleFile: () => call<boolean>("mpv_subtitle_pick"),
  /** Whether autocrop's lookahead reads ahead in the video playing now, or why it can't; null with nothing to say. */
  mpvLookahead: () => call<LookaheadState | null>("mpv_lookahead").catch(() => null),
  /** Whether this build can show what plays on Discord (desktop, built with a Discord application). */
  discordAvailable: () => call<boolean>("discord_available").catch(() => false),
  /** Shows what plays on the user's Discord profile, or clears it (null); nothing happens without Discord. */
  discordPresence: (activity: DiscordActivity | null) => call<void>("discord_presence", { activity }).catch(() => {}),
  /** Why saved data couldn't be read at start-up; `null` when it could. */
  storeProblem: () => call<string | null>("store_problem"),
  /** Where this device keeps API keys and add-on links: the system's keychain, or the data file. */
  secretsPlace: () => call<SecretsPlace>("secrets_place"),
};
