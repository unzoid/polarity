import { call as native, channel } from "./platform/bridge";
import { noteSaveFailure } from "./errors";
import { playContext } from "./anime/playContext";
import { isKitsuId, kitsuMeta } from "./anime/kitsu";
import type {
  AnimeBrowsePage, AnimeBrowseQuery, AnimeCharacter, AnimeHomeCatalog, AnimeItem, AnimeRichDetails, AnimeShowInfo,
  CacheInfo, ContentType, EpisodeRating, ExternalRatings, Imported, InstalledAddon, LetterboxdList, LibraryItem,
  LocalChanges, Manifest, Meta, MetaPreview, PersonPage, Playable, Progress, Pushed, Readiness, SearchResults,
  SecretsPlace, SeekTrack, Settings, SkipSegments, SmartSearchResponse, Stream, StreamsResult, SubtitleOption,
  SyncLibraryItem, ThumbResponse, TitleDisplay, TitleRef, TorrentLink, VideoFile,
} from "./types";
import { settingsChanged } from "./settings/changes";
import type { AnimeLink } from "./library/identity";
import type { EpisodeOrder, EpisodeOrderInfo } from "./library/episodeOrder";
import type { ExportPlaylist } from "./library/polarityExport";
import type { DiscordActivity } from "./playback/discordPresence";
import type { TorrentLimits } from "./playback/torrent";
import type { LookaheadState } from "./playback/lookahead";

const call = <T = unknown>(command: string, args?: Record<string, unknown>) =>
  native<T>(command, args).catch((e: unknown) => {
    noteSaveFailure(e);
    throw e;
  });

const changed = <T>(value: T): T => { settingsChanged(); return value; };
const metaCall = (cmd: string, type: ContentType, id: string) =>
  call<Meta>(cmd, { ty: type, id }).catch((e) => (isKitsuId(id) ? kitsuMeta(type, id) : Promise.reject(e)));

/** Thin typed wrappers over the Rust commands in src-tauri/src/commands.rs. */
export const api = {
  openExternal: (url: string) => call<void>("open_external", { url }),
  passkeyHandoff: (baseUrl: string, mode: "register" | "authenticate", optionsJson: string) =>
    call<string>("passkey_handoff", { baseUrl, mode, optionsJson }),
  passkeyHandoffCancel: () => call<void>("passkey_handoff_cancel"),
  animeCache: () => call<CacheInfo>("anime_cache"),
  animeCacheClear: () => call<void>("anime_cache_clear"),
  animeHome: () => call<AnimeHomeCatalog>("anime_home"),
  animeShelf: (shelf: string, genre?: string, page = 1) => call<AnimeBrowsePage>("anime_shelf", { shelf, genre: genre ?? null, page }),
  animeSchedule: (day?: string) => call<AnimeItem[]>("anime_schedule", { day: day ?? null }),
  animeBrowse: (query: AnimeBrowseQuery) => call<AnimeBrowsePage>("anime_browse", { query }),
  animeShowInfo: (id: string) => call<AnimeShowInfo>("anime_show_info", { id }),
  animeCharacters: (malId: number) => call<AnimeCharacter[]>("anime_characters", { malId }),
  animeDetails: (anilistId?: number, malId?: number) => call<AnimeRichDetails>("anime_details", { anilistId: anilistId ?? null, malId: malId ?? null }),
  catalog: (type: ContentType, id: string, skip = 0, genre?: string, bound?: { certCountry: string; certMax: string }) =>
    call<MetaPreview[]>("catalog", { ty: type, id, skip, genre, ...bound }),
  recommend: (type: ContentType, id: string) => call<MetaPreview[]>("recommend", { ty: type, id }),
  collection: (id: number) => call<MetaPreview[]>("collection", { id }),
  search: (query: string) => call<SearchResults>("search", { query }),
  smartSearch: (query: string, limit = 36) => call<SmartSearchResponse>("smart_search", { query, limit }),
  youtubeEmbedOrigin: () => call<string>("youtube_embed_origin"),
  searchMovies: (query: string, year?: number) => call<MetaPreview[]>("search_movies", { query, year: year ?? null }),
  meta: (type: ContentType, id: string) => metaCall("meta", type, id),
  metaDisplay: (type: ContentType, id: string) => metaCall("meta_display", type, id),
  imdbForTmdb: (type: ContentType, id: number) => call<string | null>("imdb_for_tmdb", { ty: type, id }),
  episodeOrders: (id: string) => call<EpisodeOrderInfo[]>("episode_orders", { id }),
  episodeOrder: (id: string, order: string) => call<EpisodeOrder>("episode_order", { id, order }),
  person: (id: number) => call<PersonPage>("person", { id }),
  streams: (type: ContentType, videoId: string, onPartial: (partial: StreamsResult) => void = () => {}) => {
    const absolute = playContext.absolute(videoId);
    return call<StreamsResult>("streams", {
      ty: type, videoId,
      altIds: playContext.altIds(videoId) ?? null,
      absolute: absolute === undefined ? null : [absolute],
      seasonNames: playContext.seasonNames(videoId) ?? null,
      partial: channel(onPartial),
    });
  },
  resolveStream: (stream: Stream) => call<Playable>("resolve_stream", { stream }),
  torrentOpen: (stream: Stream, limits: TorrentLimits, stepId: number) => call<TorrentLink>("torrent_open", { stream, limits, stepId }),
  torrentClose: (limits: TorrentLimits) => call<void>("torrent_close", { limits }),
  streamProbe: (url: string, probeId: number, headers: Record<string, string> | null = null, link = false) =>
    call<string>("stream_probe", { url, probeId, headers, link }),
  streamReady: (url: string, headers: Record<string, string> | null = null) => call<Readiness>("stream_ready", { url, headers }),
  subtitles: (type: ContentType, videoId: string, file: VideoFile = {}) =>
    call<SubtitleOption[]>("subtitles", { ty: type, videoId, videoSize: file.size ?? null, filename: file.name ?? null }),
  subtitleVtt: (url: string) => call<string>("subtitle_vtt", { url }),
  pictureBytes: (url: string) => call<ArrayBuffer>("picture_bytes", { url }),
  seekPreviews: (videoId: string, durationMs: number) => call<SeekTrack | null>("seek_previews", { videoId, durationMs }),
  skipSegments: (videoId: string) => call<SkipSegments>("skip_segments", { videoId }),
  seekrValidate: (key: string) => call<string | null>("seekr_validate", { key }),
  ratings: (type: ContentType, id: string) => call<ExternalRatings>("ratings", { ty: type, id }),
  episodeRatings: (imdbId: string) => call<EpisodeRating[]>("episode_ratings", { imdbId }),
  letterboxdList: (url: string) => call<LetterboxdList>("letterboxd_list", { url }),
  addons: () => call<InstalledAddon[]>("addons_list"),
  bundledAddons: () => call<string[]>("addons_bundled"),
  addonCatalog: (addon: string, type: ContentType, id: string, extra: [string, string][] = []) =>
    call<MetaPreview[]>("addon_catalog", { addon, ty: type, id, extra }),
  previewAddon: (url: string) => call<Manifest>("addon_preview", { url }),
  installAddon: (url: string) => call<InstalledAddon>("addon_install", { url }).then(changed),
  removeAddon: (id: string) => call<void>("addon_remove", { id }).then(changed),
  setAddonEnabled: (id: string, enabled: boolean) => call<void>("addon_set_enabled", { id, enabled }),
  reorderAddons: (ids: string[]) => call<void>("addon_reorder", { ids }),
  library: () => call<LibraryItem[]>("library_list"),
  toggleLibrary: (item: MetaPreview) => call<boolean>("library_toggle", { item }),
  progressFor: (metaId: string) => call<Progress[]>("progress_for", { metaId }),
  saveProgress: (progress: Progress) => call<void>("progress_save", { progress }),
  saveProgressMany: (progress: Progress[]) => call<void>("progress_save_many", { progress }),
  importLibrary: (library: LibraryItem[], progress: Progress[]) => call<Imported>("library_import", { library, progress }),
  exportLibrary: (format: "json" | "csv", playlists: ExportPlaylist[]) => call<string | null>("library_export", { format, playlists }),
  importAnimeLinks: (links: AnimeLink[]) => call<number>("anime_links_import", { links }),
  continueWatching: () => call<Progress[]>("continue_watching"),
  watchHistory: () => call<Progress[]>("watch_history"),
  linkAnime: (link: Omit<AnimeLink, "updatedAt">) => call<boolean>("link_anime", { link: { ...link, updatedAt: 0 } }),
  unlinkAnime: (anilist: number) => call<boolean>("unlink_anime", { anilist }),
  animeLinks: () => call<AnimeLink[]>("anime_links"),
  activateSpace: (space: string | null) => call<void>("space_activate", { space }),
  importLocalInto: (space: string) => call<void>("space_import_local", { space }),
  forgetSpace: (space: string | null) => call<void>("space_forget", { space }),
  syncChanges: (space: string) => call<LocalChanges>("sync_changes", { space }),
  syncMarkPushed: (space: string, pushed: Pushed) => call<void>("sync_mark_pushed", { space, pushed }),
  syncApply: (space: string, remote: { library: SyncLibraryItem[]; progress: Progress[]; links: AnimeLink[] | null }, pulledAt: string | null) =>
    call<boolean>("sync_apply", { space, ...remote, pulledAt }),
  untitled: (space: string) => call<TitleRef[]>("space_untitled", { space }),
  fillDisplay: (space: string, found: TitleDisplay[]) => call<boolean>("space_fill_display", { space, found }),
  settings: () => call<Settings>("settings_get"),
  saveSettings: (settings: Settings) => call<Settings>("settings_set", { settings }).then(changed),
  settingsDefaults: () => call<Settings>("settings_defaults"),
  resetSettings: () => call<Settings>("settings_reset").then(changed),
  mpvAvailable: () => call<boolean>("mpv_available"),
  mpvThumbsAvailable: () => call<boolean>("mpv_thumbs_available").catch(() => false),
  mpvThumb: (timeS: number, durationS: number) =>
    call<ThumbResponse>("mpv_thumb", { timeS, durationS }).catch((): ThumbResponse => ({ status: "unavailable", reason: "no-reader" })),
  screenshot: (title: string, at: number) => call<string>("mpv_screenshot", { title, at }),
  revealScreenshot: () => call<void>("mpv_screenshot_reveal"),
  externalPlayers: () => call<{ id: string; name: string }[]>("external_players").catch(() => []),
  externalPlay: (player: string, url: string, title: string, start: number, headers: Record<string, string> | null) =>
    call<void>("external_play", { player, url, title, start, headers }),
  openMpvFolder: () => call<void>("mpv_config_folder"),
  pickSubtitleFile: () => call<boolean>("mpv_subtitle_pick"),
  mpvLookahead: () => call<LookaheadState | null>("mpv_lookahead").catch(() => null),
  discordAvailable: () => call<boolean>("discord_available").catch(() => false),
  discordPresence: (activity: DiscordActivity | null) => call<void>("discord_presence", { activity }).catch(() => {}),
  storeProblem: () => call<string | null>("store_problem"),
  secretsPlace: () => call<SecretsPlace>("secrets_place"),
};
