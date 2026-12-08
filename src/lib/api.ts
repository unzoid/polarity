import { call as native, channel } from "./platform/bridge";
import { noteSaveFailure } from "./errors";
import { playContext } from "./anime/playContext";
import { isKitsuId, kitsuMeta } from "./anime/kitsu";
import type {
  AnimeBrowsePage, AnimeBrowseQuery, AnimeCharacter, AnimeHomeCatalog, AnimeItem, AnimeRichDetails, AnimeShowInfo,
  CacheInfo, ContentType, EpisodeRating, ExternalRatings, HydratedMeta, HydrateRequestItem, Imported, InstalledAddon,
  LetterboxdList, LibraryItem, LocalChanges, Manifest, Meta, MetaPreview, PersonPage, Playable, Progress, Pushed,
  Readiness, SearchResults, SecretsPlace, SeekTrack, Settings, SkipSegments, SmartSearchRequest, SmartSearchResponse,
  SmartSearchResponseV2, Stream, StreamsResult, SubtitleOption, SyncLibraryItem, ThumbResponse, TitleDisplay, TitleRef,
  TorrentLink, VideoFile,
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

/**
 * Singleflight in-flight deduplication for read-only commands: identical concurrent IPC/HTTP
 * calls share one native invocation and clear immediately on settle so sequential calls stay fresh.
 */
const inFlight = new Map<string, Promise<unknown>>();
let activeSpaceKey = "local";
function dedupe<T>(key: string, run: () => Promise<T>): Promise<T> {
  const existing = inFlight.get(key);
  if (existing) return existing as Promise<T>;
  const p = run().finally(() => {
    if (inFlight.get(key) === p) inFlight.delete(key);
  });
  inFlight.set(key, p);
  return p;
}
const spaceDedupe = <T>(key: string, run: () => Promise<T>) => dedupe(`space\0${activeSpaceKey}\0${key}`, run);
function dropInFlight(...prefixes: string[]) {
  for (const k of inFlight.keys()) {
    const base = k.startsWith("space\0") ? k.slice(k.indexOf("\0", 6) + 1) : k;
    if (prefixes.some((p) => base === p || base.startsWith(`${p}\0`))) inFlight.delete(k);
  }
}

interface InFlightStream {
  promise: Promise<StreamsResult>;
  listeners: Set<(partial: StreamsResult) => void>;
  latest?: StreamsResult;
}
const inFlightStreams = new Map<string, InFlightStream>();

const SETTINGS_KEYS = ["settings_get", "ratings", "catalog", "meta", "meta_display", "search", "subtitles"];
const ADDON_KEYS = ["addons_list", "addon_catalog", "meta", "meta_display", "catalog", "subtitles"];
const SPACE_DATA_KEYS = ["library_list", "continue_watching", "watch_history", "progress_for", "anime_links"];
const PROGRESS_KEYS = ["progress_for", "continue_watching", "watch_history"];
const ANIME_CACHE_KEYS = ["anime_cache", "anime_home", "anime_shelf", "anime_schedule", "anime_browse", "anime_show_info", "is_anime", "anime_characters", "anime_details"];

const changed = (prefixes: string[]) => <T>(value: T): T => { dropInFlight(...prefixes); inFlightStreams.clear(); settingsChanged(); return value; };
const clearInFlight = (prefixes: string[]) => <T>(value: T): T => { dropInFlight(...prefixes); inFlightStreams.clear(); return value; };
const clearKeys = (...prefixes: string[]) => <T>(value: T): T => { dropInFlight(...prefixes); return value; };
export const clearInFlightStreams = () => inFlightStreams.clear();
const metaCall = (cmd: string, type: ContentType, id: string) =>
  dedupe(`${cmd}\0${type}\0${id}`, () =>
    call<Meta>(cmd, { ty: type, id }).catch((e) => (isKitsuId(id) ? kitsuMeta(type, id) : Promise.reject(e))),
  );

/** Thin typed wrappers over the Rust commands in src-tauri/src/commands.rs. */
export const api = {
  openExternal: (url: string) => call<void>("open_external", { url }),
  passkeyHandoff: (baseUrl: string, mode: "register" | "authenticate", optionsJson: string) =>
    call<string>("passkey_handoff", { baseUrl, mode, optionsJson }),
  passkeyHandoffCancel: () => call<void>("passkey_handoff_cancel"),
  animeCache: () => dedupe("anime_cache", () => call<CacheInfo>("anime_cache")),
  animeCacheClear: () => { dropInFlight(...ANIME_CACHE_KEYS); return call<void>("anime_cache_clear").then(clearKeys(...ANIME_CACHE_KEYS)); },
  animeHome: () => dedupe("anime_home", () => call<AnimeHomeCatalog>("anime_home")),
  animeShelf: (shelf: string, genre?: string, page = 1) =>
    dedupe(`anime_shelf\0${shelf}\0${genre ?? ""}\0${page}`, () => call<AnimeBrowsePage>("anime_shelf", { shelf, genre: genre ?? null, page })),
  animeSchedule: (day?: string) =>
    dedupe(`anime_schedule\0${day ?? ""}`, () => call<AnimeItem[]>("anime_schedule", { day: day ?? null })),
  animeBrowse: (query: AnimeBrowseQuery) =>
    dedupe(`anime_browse\0${JSON.stringify(query)}`, () => call<AnimeBrowsePage>("anime_browse", { query })),
  animeShowInfo: (id: string) => dedupe(`anime_show_info\0${id}`, () => call<AnimeShowInfo>("anime_show_info", { id })),
  isAnime: (id: string) => dedupe(`is_anime\0${id}`, () => call<boolean>("is_anime", { id }).then(Boolean).catch(() => false)),
  animeCharacters: (malId: number) => dedupe(`anime_characters\0${malId}`, () => call<AnimeCharacter[]>("anime_characters", { malId })),
  animeDetails: (anilistId?: number, malId?: number) =>
    dedupe(`anime_details\0${anilistId ?? ""}\0${malId ?? ""}`, () =>
      call<AnimeRichDetails>("anime_details", { anilistId: anilistId ?? null, malId: malId ?? null }),
    ),
  catalog: (type: ContentType, id: string, skip = 0, genre?: string, bound?: { certCountry: string; certMax: string }) =>
    dedupe(`catalog\0${type}\0${id}\0${skip}\0${genre ?? ""}\0${bound ? `${bound.certCountry}:${bound.certMax}` : ""}`, () =>
      call<MetaPreview[]>("catalog", { ty: type, id, skip, genre, ...bound }),
    ),
  recommend: (type: ContentType, id: string) =>
    dedupe(`recommend\0${type}\0${id}`, () => call<MetaPreview[]>("recommend", { ty: type, id })),
  collection: (id: number) => dedupe(`collection\0${id}`, () => call<MetaPreview[]>("collection", { id })),
  search: (query: string) => dedupe(`search\0${query}`, () => call<SearchResults>("search", { query })),
  smartSearch: (query: string, limit = 36) =>
    dedupe(`smart_search\0${limit}\0${query}`, () => call<SmartSearchResponse>("smart_search", { query, limit })),
  /** Smart Search v2: Rust-authoritative intent, removable signals, relaxations, match reasons, and pivot neighbors. */
  smartSearchV2: (req: SmartSearchRequest) =>
    dedupe(`smart_search_v2\0${JSON.stringify(req)}`, () => call<SmartSearchResponseV2>("smart_search_v2", { req })),
  /** Lightweight in-place metadata/artwork hydration for visible Phase A smart-search hits (zero reordering). */
  hydrateSmartHits: (items: HydrateRequestItem[]) =>
    dedupe(`hydrate_smart_hits\0${items.map((i) => i.id).join(",")}`, () =>
      call<HydratedMeta[]>("hydrate_smart_hits", { items }),
    ),
  youtubeEmbedOrigin: () => dedupe("youtube_embed_origin", () => call<string>("youtube_embed_origin")),
  searchMovies: (query: string, year?: number) =>
    dedupe(`search_movies\0${year ?? ""}\0${query}`, () => call<MetaPreview[]>("search_movies", { query, year: year ?? null })),
  meta: (type: ContentType, id: string) => metaCall("meta", type, id),
  metaDisplay: (type: ContentType, id: string) => metaCall("meta_display", type, id),
  imdbForTmdb: (type: ContentType, id: number) =>
    dedupe(`imdb_for_tmdb\0${type}\0${id}`, () => call<string | null>("imdb_for_tmdb", { ty: type, id })),
  episodeOrders: (id: string) => dedupe(`episode_orders\0${id}`, () => call<EpisodeOrderInfo[]>("episode_orders", { id })),
  episodeOrder: (id: string, order: string) =>
    dedupe(`episode_order\0${id}\0${order}`, () => call<EpisodeOrder>("episode_order", { id, order })),
  person: (id: number) => dedupe(`person\0${id}`, () => call<PersonPage>("person", { id })),
  streams: (
    type: ContentType,
    videoId: string,
    onPartial?: (partial: StreamsResult) => void,
    opts?: { bypassCache?: boolean },
  ) => {
    const bypassCache = !!opts?.bypassCache;
    const altIds = playContext.altIds(videoId) ?? null;
    const absolute = playContext.absolute(videoId);
    const seasonNames = playContext.seasonNames(videoId) ?? null;
    const key = `${type}\0${videoId}\0${altIds ? altIds.join(",") : ""}\0${absolute ?? ""}\0${seasonNames ? seasonNames.join(",") : ""}`;
    if (!bypassCache) {
      const existing = inFlightStreams.get(key);
      if (existing) {
        if (onPartial) {
          existing.listeners.add(onPartial);
          if (existing.latest) onPartial(existing.latest);
        }
        return existing.promise;
      }
    }
    const listeners = new Set<(partial: StreamsResult) => void>();
    if (onPartial) listeners.add(onPartial);
    const entry: InFlightStream = { promise: null!, listeners };
    const promise = call<StreamsResult>("streams", {
      ty: type,
      videoId,
      altIds,
      absolute: absolute === undefined ? null : [absolute],
      seasonNames,
      bypassCache,
      partial: channel((partial: StreamsResult) => {
        entry.latest = partial;
        for (const fn of entry.listeners) fn(partial);
      }),
    }).finally(() => {
      if (inFlightStreams.get(key) === entry) inFlightStreams.delete(key);
    });
    entry.promise = promise;
    inFlightStreams.set(key, entry);
    return promise;
  },
  resolveStream: (stream: Stream) => call<Playable>("resolve_stream", { stream }),
  torrentOpen: (
    stream: Stream,
    limits: TorrentLimits,
    stepId: number,
    episodeHint?: { season?: number; episode?: number; absolute?: number[] },
  ) => call<TorrentLink>("torrent_open", { stream, limits, stepId, episodeHint: episodeHint ?? null }),
  torrentClose: (limits: TorrentLimits, stepId?: number) =>
    call<void>("torrent_close", { limits, stepId: stepId ?? null }),
  streamProbe: (url: string, probeId: number, headers: Record<string, string> | null = null, link = false) =>
    call<string>("stream_probe", { url, probeId, headers, link }),
  streamReady: (url: string, headers: Record<string, string> | null = null) =>
    dedupe(`stream_ready\0${url}\0${headers ? JSON.stringify(headers) : ""}`, () => call<Readiness>("stream_ready", { url, headers })),
  subtitles: (type: ContentType, videoId: string, file: VideoFile = {}) =>
    dedupe(`subtitles\0${type}\0${videoId}\0${file.size ?? ""}\0${file.name ?? ""}`, () =>
      call<SubtitleOption[]>("subtitles", { ty: type, videoId, videoSize: file.size ?? null, filename: file.name ?? null }),
    ),
  subtitleVtt: (url: string) => dedupe(`subtitle_vtt\0${url}`, () => call<string>("subtitle_vtt", { url })),
  pictureBytes: (url: string) => dedupe(`picture_bytes\0${url}`, () => call<ArrayBuffer>("picture_bytes", { url })),
  seekPreviews: (videoId: string, durationMs: number) =>
    dedupe(`seek_previews\0${videoId}\0${durationMs}`, () => call<SeekTrack | null>("seek_previews", { videoId, durationMs })),
  skipSegments: (videoId: string) => dedupe(`skip_segments\0${videoId}`, () => call<SkipSegments>("skip_segments", { videoId })),
  seekrValidate: (key: string) => call<string | null>("seekr_validate", { key }),
  ratings: (type: ContentType, id: string) => dedupe(`ratings\0${type}\0${id}`, () => call<ExternalRatings>("ratings", { ty: type, id })),
  episodeRatings: (imdbId: string) => dedupe(`episode_ratings\0${imdbId}`, () => call<EpisodeRating[]>("episode_ratings", { imdbId })),
  letterboxdList: (url: string) => call<LetterboxdList>("letterboxd_list", { url }),
  addons: () => spaceDedupe("addons_list", () => call<InstalledAddon[]>("addons_list")),
  bundledAddons: () => dedupe("addons_bundled", () => call<string[]>("addons_bundled")),
  addonCatalog: (addon: string, type: ContentType, id: string, extra: [string, string][] = []) =>
    dedupe(`addon_catalog\0${addon}\0${type}\0${id}\0${extra.length ? JSON.stringify(extra) : ""}`, () =>
      call<MetaPreview[]>("addon_catalog", { addon, ty: type, id, extra }),
    ),
  previewAddon: (url: string) => dedupe(`addon_preview\0${url}`, () => call<Manifest>("addon_preview", { url })),
  installAddon: (url: string) => { dropInFlight(...ADDON_KEYS); return call<InstalledAddon>("addon_install", { url }).then(changed(ADDON_KEYS)); },
  removeAddon: (id: string) => { dropInFlight(...ADDON_KEYS); return call<void>("addon_remove", { id }).then(changed(ADDON_KEYS)); },
  setAddonEnabled: (id: string, enabled: boolean) => { dropInFlight(...ADDON_KEYS); return call<void>("addon_set_enabled", { id, enabled }).then(clearInFlight(ADDON_KEYS)); },
  reorderAddons: (ids: string[]) => { dropInFlight(...ADDON_KEYS); return call<void>("addon_reorder", { ids }).then(clearInFlight(ADDON_KEYS)); },
  library: () => spaceDedupe("library_list", () => call<LibraryItem[]>("library_list")),
  toggleLibrary: (item: MetaPreview) => { dropInFlight("library_list"); return call<boolean>("library_toggle", { item }).then(clearKeys("library_list")); },
  progressFor: (metaId: string) => spaceDedupe(`progress_for\0${metaId}`, () => call<Progress[]>("progress_for", { metaId })),
  saveProgress: (progress: Progress) => { dropInFlight(...PROGRESS_KEYS); return call<void>("progress_save", { progress }).then(clearKeys(...PROGRESS_KEYS)); },
  saveProgressMany: (progress: Progress[]) => { dropInFlight(...PROGRESS_KEYS); return call<void>("progress_save_many", { progress }).then(clearKeys(...PROGRESS_KEYS)); },
  importLibrary: (library: LibraryItem[], progress: Progress[], space?: string) => {
    dropInFlight(...SPACE_DATA_KEYS);
    return call<Imported>("library_import", space === undefined ? { library, progress } : { library, progress, space }).then(clearKeys(...SPACE_DATA_KEYS));
  },
  exportLibrary: (format: "json" | "csv", playlists: ExportPlaylist[]) => call<string | null>("library_export", { format, playlists }),
  importAnimeLinks: (links: AnimeLink[]) => { dropInFlight("anime_links"); return call<number>("anime_links_import", { links }).then(clearKeys("anime_links")); },
  continueWatching: () => spaceDedupe("continue_watching", () => call<Progress[]>("continue_watching")),
  watchHistory: () => spaceDedupe("watch_history", () => call<Progress[]>("watch_history")),
  linkAnime: (link: Omit<AnimeLink, "updatedAt">) => { dropInFlight("anime_links"); return call<boolean>("link_anime", { link: { ...link, updatedAt: 0 } }).then(clearKeys("anime_links")); },
  unlinkAnime: (anilist: number) => { dropInFlight("anime_links"); return call<boolean>("unlink_anime", { anilist }).then(clearKeys("anime_links")); },
  animeLinks: () => spaceDedupe("anime_links", () => call<AnimeLink[]>("anime_links")),
  activateSpace: (space: string | null) => {
    activeSpaceKey = space ?? "local";
    inFlight.clear();
    inFlightStreams.clear();
    return call<void>("space_activate", { space }).then((v) => { inFlight.clear(); inFlightStreams.clear(); return v; });
  },
  importLocalInto: (space: string) => { dropInFlight(...SPACE_DATA_KEYS); return call<void>("space_import_local", { space }).then(clearKeys(...SPACE_DATA_KEYS)); },
  forgetSpace: (space: string | null) => {
    dropInFlight(...SPACE_DATA_KEYS, ...SETTINGS_KEYS, ...ADDON_KEYS);
    inFlightStreams.clear();
    return call<void>("space_forget", { space }).then((v) => { dropInFlight(...SPACE_DATA_KEYS, ...SETTINGS_KEYS, ...ADDON_KEYS); inFlightStreams.clear(); return v; });
  },
  syncChanges: (space: string) => call<LocalChanges>("sync_changes", { space }),
  syncMarkPushed: (space: string, pushed: Pushed) => call<void>("sync_mark_pushed", { space, pushed }),
  syncApply: (space: string, remote: { library: SyncLibraryItem[]; progress: Progress[]; links: AnimeLink[] | null }, pulledAt: string | null) => {
    dropInFlight(...SPACE_DATA_KEYS);
    return call<boolean>("sync_apply", { space, ...remote, pulledAt }).then(clearKeys(...SPACE_DATA_KEYS));
  },
  untitled: (space: string) => call<TitleRef[]>("space_untitled", { space }),
  fillDisplay: (space: string, found: TitleDisplay[]) => call<boolean>("space_fill_display", { space, found }).then(clearKeys("library_list", ...PROGRESS_KEYS)),
  settings: () => spaceDedupe("settings_get", () => call<Settings>("settings_get")),
  saveSettings: (settings: Settings) => { dropInFlight(...SETTINGS_KEYS); return call<Settings>("settings_set", { settings }).then(changed(SETTINGS_KEYS)); },
  settingsDefaults: () => dedupe("settings_defaults", () => call<Settings>("settings_defaults")),
  resetSettings: () => { dropInFlight(...SETTINGS_KEYS); return call<Settings>("settings_reset").then(changed(SETTINGS_KEYS)); },
  mpvAvailable: () => dedupe("mpv_available", () => call<boolean>("mpv_available")),
  mpvWarm: (userConfig?: boolean) => call<void>("mpv_warm", { userConfig: userConfig ?? false }).catch(() => {}),
  mpvThumbsAvailable: () => dedupe("mpv_thumbs_available", () => call<boolean>("mpv_thumbs_available").catch(() => false)),
  mpvThumb: (timeS: number, durationS: number) =>
    call<ThumbResponse>("mpv_thumb", { timeS, durationS }).catch((): ThumbResponse => ({ status: "unavailable", reason: "no-reader" })),
  screenshot: (title: string, at: number) => call<string>("mpv_screenshot", { title, at }),
  revealScreenshot: () => call<void>("mpv_screenshot_reveal"),
  externalPlayers: () => dedupe("external_players", () => call<{ id: string; name: string }[]>("external_players").catch(() => [])),
  externalPlay: (player: string, url: string, title: string, start: number, headers: Record<string, string> | null) =>
    call<void>("external_play", { player, url, title, start, headers }),
  openMpvFolder: () => call<void>("mpv_config_folder"),
  pickSubtitleFile: () => call<boolean>("mpv_subtitle_pick"),
  mpvLookahead: () => call<LookaheadState | null>("mpv_lookahead").catch(() => null),
  discordAvailable: () => dedupe("discord_available", () => call<boolean>("discord_available").catch(() => false)),
  discordPresence: (activity: DiscordActivity | null) => call<void>("discord_presence", { activity }).catch(() => {}),
  storeProblem: () => dedupe("store_problem", () => call<string | null>("store_problem")),
  secretsPlace: () => dedupe("secrets_place", () => call<SecretsPlace>("secrets_place")),
};
