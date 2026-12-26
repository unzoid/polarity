// Mirrors the Rust types in crates/addon, crates/library and src-tauri/src. Their JSON field names are
// checked against contract/*.json, which the Rust tests write (src/lib/contract.ts, tests/contract.test.ts).

import type { AnimeLink } from "./library/identity";

export type ContentType = "movie" | "series";

/** Where the native side keeps this device's API keys and add-on links (src-tauri/src/keychain.rs, #195). */
export type SecretsPlace = "keychain" | "file" | "unreadable";

/** The app's font (Settings → Appearance). See lib/settings/fonts.ts. */
export type UiFont = "polarity" | "inter" | "system" | "testsans";

export interface MetaPreview {
  id: string;
  type: ContentType;
  name: string;
  poster?: string;
  background?: string;
  logo?: string;
  /** All of the title's logos, `logo` first and the metadata language before the rest, to choose from by contrast (#215). */
  logos?: string[];
  description?: string;
  releaseInfo?: string;
  imdbRating?: string;
  genres?: string[];
  /** The age rating ("PG-13", "TV-14", "12") for the metadata language's region, else the US one; TMDB only. */
  certification?: string;
}

export interface Video {
  id: string;
  title: string;
  season: number;
  episode: number;
  released?: string;
  thumbnail?: string;
  overview?: string;
  rating?: string;
  /** A short note beside the episode number ("Filler"). */
  tag?: string;
}

/** One episode's IMDb rating (src-tauri/src/episode_ratings.rs), by IMDb's season and episode. */
export interface EpisodeRating {
  season: number;
  episode: number;
  /** Out of 10. */
  rating: number;
  /** How many people rated it, when IMDb says. */
  votes?: number | null;
}

/** A public Letterboxd list read from its link (src-tauri/src/letterboxd.rs), its films in the list's order. */
export interface LetterboxdList {
  name: string;
  films: LetterboxdListFilm[];
  /** Longer than a playlist holds: only the first 500 films were read. */
  truncated: boolean;
}

export interface LetterboxdListFilm {
  name: string;
  year?: number;
}

export interface Meta extends MetaPreview {
  runtime?: string;
  cast?: string[];
  director?: string[];
  trailerYtId?: string;
  /** "tmdb" when TMDB's videos chose `trailerYtId` (it then plays before IMDb's file). */
  trailerSource?: "tmdb";
  videos: Video[];
  /** The cast with roles and photos, where the source has them. */
  people?: Person[];
  details?: MetaDetails;
  /** Directors, creators and writers named by TMDB id, `character` holding the job. */
  crew?: Person[];
  /** The title's other videos (featurettes, clips, further trailers), official ones first. */
  extras?: Extra[];
}

export interface Person {
  name: string;
  character?: string;
  photo?: string;
  /** TMDB's id: the person's page opens from it. */
  tmdbId?: number;
}

/** One of a title's other videos, played in the trailer player. */
export interface Extra {
  name: string;
  /** TMDB's kind: "Featurette", "Behind the Scenes", "Clip", "Bloopers", "Teaser", "Trailer"… */
  kind: string;
  /** The YouTube video id. */
  key: string;
}

/** One person returned by search (`/search/person`), opening their {@link PersonPage}. */
export interface PersonHit {
  id: number;
  name: string;
  photo?: string;
  knownFor?: string;
}

/** A person's page (`person`): who they are and their titles, most notable first. */
export interface PersonPage {
  id: number;
  name: string;
  photo?: string;
  biography?: string;
  /** YYYY-MM-DD */
  born?: string;
  /** YYYY-MM-DD */
  died?: string;
  birthplace?: string;
  knownFor?: string;
  acting?: MetaPreview[];
  directing?: MetaPreview[];
  writing?: MetaPreview[];
  /** What they did on each of those titles. */
  roles?: PersonRole[];
}

/** A person's part in one title on their page: the character they play, or the job. */
export interface PersonRole {
  /** The title's id, as in the lists. */
  id: string;
  list: "acting" | "directing" | "writing";
  name?: string;
  /** Episodes of a show they're credited in. */
  episodes?: number;
}

export interface CollectionInfo {
  id: number;
  name: string;
}

export interface MetaDetails {
  tagline?: string;
  status?: string;
  /** YYYY-MM-DD */
  released?: string;
  countries?: string[];
  languages?: string[];
  /** The language it was made in (ISO 639-1, e.g. "ja"), when the source says. */
  originalLanguage?: string;
  /** The title in its original language, when the source says. */
  originalTitle?: string;
  /** What it is called in other countries and languages, when the source says. */
  otherTitles?: string[];
  /** Networks for a show, studios for a movie. */
  studios?: string[];
  writers?: string[];
  awards?: string;
  budget?: number;
  revenue?: number;
  seasons?: number;
  episodes?: number;
  votes?: number;
  tmdbId?: number;
  collection?: CollectionInfo;
}

/** Scores from ratings services (Settings → Services). */
export interface ExternalRatings {
  /** Tomatometer, percent. */
  rottenTomatoes?: number | null;
  /** Rotten Tomatoes audience score, percent. */
  audience?: number | null;
  metacritic?: number | null;
  /** Out of 5. */
  letterboxd?: number | null;
  /** Percent. */
  trakt?: number | null;
  imdb?: number | null;
  imdbVotes?: number | null;
  /** TMDB user score, percent. */
  tmdb?: number | null;
  /** MyAnimeList user score, out of 10. */
  mal?: number | null;
  /** The title's page on each site that has a score, keyed like the scores above. */
  links?: Partial<Record<"rottenTomatoes" | "audience" | "metacritic" | "letterboxd" | "trakt" | "tmdb" | "imdb" | "mal", string>>;
  awards?: string | null;
  rated?: string | null;
}

export interface Stream {
  url?: string;
  ytId?: string;
  externalUrl?: string;
  /** A torrent: its info hash, the file to play (0-based) and `sources` (`tracker:<url>`, `dht:<hash>`). */
  infoHash?: string;
  fileIdx?: number;
  sources?: string[];
  name?: string;
  title?: string;
  description?: string;
  /** The addon's hints as it sent them (`proxyHeaders`, `bingeGroup`…); read by the backend. */
  behaviorHints?: Record<string, unknown>;
}

export interface StreamQuality {
  resolution?: number;
  hdr: boolean;
  /** Dynamic HDR10+ metadata. */
  hdr10Plus?: boolean;
  dolbyVision: boolean;
  codec?: string;
  sizeBytes?: number;
  lowQualitySource: boolean;
  direct: boolean;
  /** Audio languages the source mentions (ISO 639-1, or "multi"); empty when it says nothing. */
  languages?: string[];
  /** Explicitly advertised subtitle tracks, separate from audio. */
  subtitleLanguages?: string[];
  /** "Remux", "Atmos", "HDR10+", "10-bit"… */
  tags?: string[];
  /** The group named in the release ("[Group] Show - 01", "Movie.2024.1080p.WEB-DL-GROUP"). */
  source?: string | null;
}

/** The playing file's size and name, from its stream's `behaviorHints` (`videoSize`, `filename`). */
export interface VideoFile {
  size?: number;
  name?: string;
}

/** Whether a source's link would start now (#21), from one look at it ahead of time. */
export type Readiness =
  | { state: "ready"; ms: number }
  | { state: "notReady"; reason: string }
  /** No answer within the check's few seconds: may still play (a server can take a while to open a file). */
  | { state: "slow"; ms: number }
  | { state: "unchecked" };

/** One reason behind a source's Best Match score (lib/playback/bestMatch.ts): "1080p on a 1080p screen" +35. */
export interface ScoreReason {
  reason: string;
  points: number;
}

export interface RankedStream {
  stream: Stream;
  addon: string;
  quality: StreamQuality;
  label: string;
  /** The id the add-on was asked by (`tt…:1:5`, `kitsu:12:5`): which request brought this source. */
  requestId?: string | null;
  /** What the file's name says it is ("S01E05", "Episode 5"), when it says. */
  fileEpisode?: string | null;
  /** The file names another episode than the one asked for: listed last, never picked by itself. */
  otherEpisode?: boolean;
}

export interface StreamsResult {
  streams: RankedStream[];
  failed: string[];
  /** Left out by the filters in Settings → Sources. */
  hidden?: number;
  /** The add-ons asked, whatever they answered (the player's start log). */
  asked?: string[];
  /** The ids they were asked for: the episode's, then its other ids. */
  ids?: string[];
  /** In an answer still coming in (`partialStreams`): the add-ons yet to answer. */
  waiting?: string[];
}

/** What `search` returns: matches of each kind. */
export interface SearchResults {
  movies: MetaPreview[];
  series: MetaPreview[];
  people?: PersonHit[];
}

export interface SmartPivot {
  anchorId: string;
  anchorTitle?: string | null;
  modifier: string;
}

export interface SmartSearchRequest {
  query: string;
  limit?: number;
  excludeSignals?: string[];
  allowAnime?: boolean;
  certMax?: number | null;
  hideUnrated?: boolean;
  pivot?: SmartPivot | null;
}

export type SmartIntent =
  | { kind: "exactTitle"; anchorId: string; anchorTitle: string }
  | { kind: "fuzzyTitle"; anchorId: string; correctedTitle: string }
  | { kind: "person"; name: string }
  | { kind: "pivotLike"; anchorId: string; anchorTitle: string }
  | { kind: "filterBrowse" }
  | { kind: "semanticVibe" };

export interface SmartSignal {
  id: string;
  kind: "tone" | "exclude" | "era" | "country" | "quality" | "media" | "runtime" | "genre" | "entity" | "pivot" | string;
  label: string;
  removable: boolean;
  hardFilter: boolean;
}

export interface SmartRelaxation {
  dropSignalId: string;
  label: string;
  hitCount: number;
}

export interface SmartHit {
  id: string;
  tmdbId?: number | null;
  anilistId?: number | null;
  title: string;
  mediaType: "movie" | "series" | "anime" | string;
  isMovie: boolean;
  year: number;
  runtime: number;
  country: string;
  genres: string[];
  acclaim: number;
  notability: number;
  certBucket: number;
  score: number;
  exactTitle: boolean;
  matchReasons: string[];
  whyTags: string[];
}

export interface SmartSearchItemV2 {
  preview: MetaPreview;
  hit: SmartHit;
}

export interface SmartSearchResponseV2 {
  query: string;
  intent: SmartIntent;
  confidence: number;
  shouldFetchLiveText: boolean;
  mode: "exact" | "fuzzy" | "semantic" | string;
  correctedTitle?: string | null;
  signals: SmartSignal[];
  relaxations: SmartRelaxation[];
  disambiguationQuery?: string | null;
  disambiguationLabel?: string | null;
  hits: SmartSearchItemV2[];
  neighbors: SmartSearchItemV2[];
  elapsedMs: number;
}

export interface HydrateRequestItem {
  id: string;
  mediaType: string;
  tmdbId?: number | null;
  anilistId?: number | null;
}

export interface HydratedMeta {
  id: string;
  poster?: string | null;
  background?: string | null;
  logo?: string | null;
  imdbRating?: string | null;
  certification?: string | null;
  runtime?: number | null;
  description?: string | null;
}

export interface SmartSearchItem {
  preview: MetaPreview;
  mediaType: "movie" | "series" | "anime" | string;
  score: number;
  exactTitle: boolean;
}

export interface SmartSearchResponse {
  hits: SmartSearchItem[];
  mode: "exact" | "fuzzy" | "semantic" | string;
  correctedTitle?: string | null;
  signals: SmartSignal[];
  elapsedMs: number;
}

/** The anime cache folder (fillers.json, anime-list-mini.json) and the size of its files. */
/** What `library_import` added: library items and progress entries. */
export interface Imported {
  library: number;
  progress: number;
}

/** A torrent being played: the loopback link the player opens, and the file's size. */
export interface TorrentLink {
  url: string;
  size: number;
}

export interface CacheInfo {
  path: string;
  bytes: number;
}

export interface AnimeItemTitle {
  english?: string;
  romaji?: string;
  native?: string;
}

export interface AnimeItemAiring {
  airingAt: number;
  label?: string;
  episode?: number;
}

/** Render-ready, show-grouped anime item returned by the Rust backend (zero per-card network calls). */
export interface AnimeItem {
  id: string;
  type: ContentType;
  name: string;
  titles: AnimeItemTitle;
  poster?: string;
  background?: string;
  logo?: string;
  logos?: string[];
  description?: string;
  year?: number;
  score?: number;
  genres?: string[];
  format?: string;
  status?: string;
  episodes?: number;
  duration?: number;
  certification?: string;
  seasonHint?: number;
  seasonLabel?: string;
  airing?: AnimeItemAiring;
  malId?: number;
  anilistId?: number;
  kitsuId?: number;
  tmdbId?: number;
  startDate?: string;
  mature?: boolean;
}

export interface AnimeHomeCatalog {
  season: AnimeItem[];
  trending: AnimeItem[];
  upcoming: AnimeItem[];
  top: AnimeItem[];
  popular: AnimeItem[];
  movies: AnimeItem[];
}

export interface AnimeBrowseQuery {
  search?: string;
  genre?: string;
  tag?: string;
  season?: string;
  year?: number;
  format?: string;
  status?: string;
  sort?: string;
  page?: number;
}

export interface AnimeBrowsePage {
  items: AnimeItem[];
  hasNextPage: boolean;
}

export interface AnimeVoiceActor {
  id: number;
  name: string;
  image?: string;
}

export interface AnimeCharacter {
  id: number;
  name: string;
  image?: string;
  role: string;
  voiceJa?: AnimeVoiceActor;
  voiceEn?: AnimeVoiceActor;
}

export interface AnimeRanking {
  rank: number;
  context: string;
  allTime: boolean;
  year?: number;
  season?: string;
}

export interface AnimeTag {
  name: string;
  rank: number;
  description?: string;
  spoiler: boolean;
}

export interface AnimeExternalLink {
  site: string;
  url: string;
  icon?: string;
  color?: string;
  language?: string;
}

export interface AnimeRichDetails {
  anilistId: number;
  malId?: number;
  format?: string;
  episodes?: number;
  duration?: number;
  status?: string;
  season?: string;
  seasonYear?: number;
  startDate?: string;
  endDate?: string;
  source?: string;
  averageScore?: number;
  favourites?: number;
  studios?: string[];
  producers?: string[];
  synonyms?: string[];
  rankings?: AnimeRanking[];
  tags?: AnimeTag[];
  streamingLinks?: AnimeExternalLink[];
  characters?: AnimeCharacter[];
}

export interface AnimeSeasonMapping {
  type?: string;
  anilist_id?: number;
  mal_id?: number;
  kitsu_id?: number;
  anidb_id?: number;
  imdb_id?: string;
  themoviedb_id?: number;
  thetvdb_id?: number;
  season?: { tvdb?: number; tmdb?: number };
  episode_offset?: { tvdb?: number; tmdb?: number };
}

export interface AnimeShowInfo {
  isAnime: boolean;
  malId?: number;
  anilistId?: number;
  kitsuId?: number;
  imdbId?: string;
  seasons?: AnimeSeasonMapping[];
}

export type Playable =
  | { kind: "url"; url: string }
  /** Opened with `api.torrentOpen`. */
  | { kind: "torrent" }
  | { kind: "external"; url: string }
  | { kind: "unsupported"; reason: string };

export interface Progress {
  metaId: string;
  videoId: string;
  type: ContentType;
  name: string;
  background?: string;
  poster?: string;
  season?: number;
  episode?: number;
  episodeTitle?: string;
  stream?: Stream;
  position: number;
  duration: number;
  updatedAt: number;
}

export interface LibraryItem {
  id: string;
  type: ContentType;
  name: string;
  poster?: string;
  addedAt: number;
  /** Last change when it differs from `addedAt` (moved onto its canonical id). */
  updatedAt?: number;
}

/** A library record as it travels over sync: present, or a removal. */
export interface SyncLibraryItem {
  id: string;
  type: ContentType | "";
  name: string;
  poster?: string | null;
  addedAt: number;
  deleted: boolean;
  updatedAt: number;
}

/** A title by id and kind: `space_untitled` lists those pulled without a name. */
export interface TitleRef {
  id: string;
  type: ContentType;
}

/** Names and pictures found on this device for a pulled title (`space_fill_display`). */
export interface TitleDisplay {
  id: string;
  name?: string;
  poster?: string;
  background?: string;
}

export interface LocalChanges {
  library: SyncLibraryItem[];
  progress: Progress[];
  /** Anime links changed since the last push (docs/anime-identity.md). */
  links: AnimeLink[];
  pulledAt: string | null;
}

/** What reached the server, each record with the time it carried (`sync_mark_pushed`). */
export interface Pushed {
  library: [id: string, at: number][];
  progress: [videoId: string, at: number][];
  links: [anilist: number, at: number][];
}

export interface Manifest {
  id: string;
  version: string;
  name: string;
  description?: string;
  logo?: string;
  types: string[];
  resources: (string | { name: string })[];
  /** Null on manifests saved before hints were kept. */
  behaviorHints?: { configurable: boolean; configurationRequired: boolean } | null;
  /** The lists of titles it serves (#206); missing on manifests from before the app read them. */
  catalogs?: ManifestCatalog[];
}

/** One of an add-on's lists of titles (lib/catalog/addonCatalogs.ts reads them). */
export interface ManifestCatalog {
  type: string;
  id: string;
  name?: string | null;
  /** The arguments it takes: `genre` (with its options), `skip` (paging), `search`. */
  extra?: CatalogExtra[];
}

export interface CatalogExtra {
  name: string;
  options?: string[];
  isRequired?: boolean;
}

export interface InstalledAddon {
  manifestUrl: string;
  manifest: Manifest;
  /** Switched off on this device: kept, but asked for nothing. */
  disabled?: boolean;
}

export type EpisodeLayout = "row" | "list" | "grid";

/** Per-feature toggles for TMDB metadata when a TMDB API key is set. */
export interface TmdbModules {
  trailers: boolean;
  artwork: boolean;
  basicInfo: boolean;
  details: boolean;
  credits: boolean;
  productions: boolean;
  networks: boolean;
  episodes: boolean;
  moreLikeThis: boolean;
  collections: boolean;
}

/** Which external ratings providers (MDBList / OMDb) are shown. */
export interface RatingsProviders {
  imdb: boolean;
  tmdb: boolean;
  rottenTomatoes: boolean;
  metacritic: boolean;
  trakt: boolean;
  letterboxd: boolean;
  audience: boolean;
  mal: boolean;
}

export interface Settings {
  tmdbKey?: string | null;
  /** TMDB is used (its key kept either way): off, the app runs as it does without a key. */
  tmdbEnabled: boolean;
  /** Use TMDB Discover for evergreen anime shelves when a TMDB key is set; off uses AniList. */
  tmdbAnimeCatalogs: boolean;
  /** Per-feature TMDB metadata module switches. */
  tmdbModules: TmdbModules;
  /** TMDB metadata & regional age-certification language (e.g. `"en-US"`). */
  language: string;
  /** UI display language (BCP 47 code, e.g. `"ar"`, `"pt-BR"`, `"zh-Hans"`); empty = follow OS locale. */
  displayLanguage: string;
  autoplayNext: boolean;
  /** Seekr (seekr.tv) API key — enables seek-bar thumbnails. */
  seekrKey?: string | null;
  seekPreviews: boolean;
  /** Skip intros & recaps automatically (IntroDB timings). */
  autoSkip: boolean;
  /** Preferred audio language (`en`); empty = the file's default. */
  audioLanguage: string;
  /** Preferred subtitle language; empty = off. */
  subtitleLanguage: string;
  /** Settings → Anime: audio language for anime. "same" = `audioLanguage`, "original" = the show's own, else as `audioLanguage`. */
  animeAudioLanguage: string;
  /** Settings → Anime: subtitle language for anime. "same" = `subtitleLanguage`, else as `subtitleLanguage`. */
  animeSubtitleLanguage: string;
  /** Seconds the arrow keys jump. */
  seekStep: number;
  /** Play the best source immediately; off = show the source list first. */
  autoPickSource: boolean;
  /** Title under each poster/thumbnail. */
  showCardTitles: boolean;
  /** Type · genre · year under those titles. */
  showCardDetails: boolean;
  /** IMDb rating badge under each poster. */
  showCardRatings?: boolean;
  /** Tint IMDb scores by band; off = always IMDb yellow. */
  ratingColors?: boolean;
  /** A season's episodes as a horizontal shelf or a vertical list. */
  episodeLayout: EpisodeLayout;
  /** "polarity" (bundled Polarity Sans, default), "inter" (bundled) or "system" (Segoe UI Variable on Windows). */
  uiFont: UiFont;
  subtitleStyle: SubtitleStyle;
  metadataSource?: string;

  // Playback
  /** Seconds the "Up next" countdown runs. */
  autoplayCountdown: number;
  /** Ask "Still watching?" after this many autoplayed episodes in a row. 0 = never. */
  stillWatchingAfter: number;
  nextUpTiming: "credits" | "end";
  /** Skip recaps automatically; null = same as `autoSkip`. */
  autoSkipRecaps?: boolean | null;
  resumePlayback: boolean;
  /** Seconds to back up when resuming. */
  resumeRewind: number;
  /** Percent watched before a video counts as watched. */
  watchedThreshold: number;
  startFullscreen: boolean;
  timeDisplay: "remaining" | "elapsed" | "endsAt";
  controlsHideSecs: number;
  wheelAction: "volume" | "seek" | "none";
  clickAction: "toggle" | "controls";
  rememberSpeed: boolean;
  playbackSpeed: number;

  // Sources
  /** 0 = any. */
  maxResolution: number;
  /** GB; 0 = any. */
  maxMovieSizeGb: number;
  maxEpisodeSizeGb: number;
  hideCam: boolean;
  /** Comma-separated. */
  excludeKeywords: string;
  sourceSort: SourceSort;
  /** Tag filters the source list turns on by itself when some source has them ("dv", "hdr"…). */
  sourceAutoTags?: string[];
  /** Rank sources sharper than this screen below ones that match it. */
  preferScreenResolution?: boolean;
  /** Source filters hide what doesn't match (else matches go first, the rest below). */
  sourceFiltersHide?: boolean;

  // Services
  mdblistKey?: string | null;
  omdbKey?: string | null;
  /** The ratings services are used (their keys kept either way): off, no scores are fetched. */
  ratingsEnabled: boolean;
  /** Show external ratings (MDBList / OMDb) on the home hero billboard. */
  ratingsOnHero: boolean;
  /** Which external ratings providers to display. */
  ratingsProviders: RatingsProviders;

  // Subtitles
  subtitleMode: "always" | "foreign";

  // Appearance & browsing
  /** From before themes: only read while `theme` is still "dark" or "black" (lib/theme). */
  accentColor: string;
  /** A built-in theme's id, "custom:<id>" for one of `customThemes`, or "dark" / "black" from before themes. */
  theme: string;
  customThemes: CustomTheme[];
  /** "dark", "light" or "system" (follow the system's appearance). */
  colorScheme: "dark" | "light" | "system";
  cardSize: "small" | "medium" | "large";
  reduceMotion: "system" | "on" | "off";
  heroAutoplay: boolean;
  showContinueWatching: boolean;
  hideEpisodeThumbs: boolean;
  hideEpisodeDescriptions: boolean;
  startPage: "home" | "library" | "movies" | "series" | "anime";
  /** Play a title's trailer behind its page after a few seconds. */
  trailerAutoplay?: boolean;
  /** …with sound. */
  trailerSound?: boolean;
  /** Where a card's IMDb rating sits. */
  cardRatingPosition?: "poster" | "below";
  /** The Calendar section (opt-in). */
  showCalendar?: boolean;
}

export type SourceSort = "best" | "quality" | "sizeDesc" | "sizeAsc";

export interface SubtitleOption {
  id: string;
  url: string;
  lang: string;
  addon: string;
}

/** One seek-bar thumbnail: a tile within a sprite sheet. */
export interface SeekCue {
  startMs: number;
  endMs: number;
  sheet: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface SeekTrack {
  cues: SeekCue[];
  sourceDurationMs: number;
}

/** Why keyless native scrub thumbnails (`polar_player::thumbs::ThumbUnavailable`) cannot run on this load. */
export type ThumbUnavailable = "this-device" | "no-reader" | "no-source" | "torrent" | "live" | "not-opened" | "no-seeking" | "stopped";

/** Wire response from `mpv_thumb` (`polar_player::thumbs::ThumbResponse`). */
export type ThumbResponse =
  | { status: "ready"; dataUrl: string; width: number; height: number; pts: number; bucket: number }
  | { status: "superseded" }
  | { status: "unavailable"; reason: ThumbUnavailable };

/** A timed segment, in seconds. */
export interface Span {
  start: number;
  end: number;
}

/** IntroDB skip segments for one movie or episode. */
export interface SkipSegments {
  intro?: Span | null;
  recap?: Span | null;
  outro?: Span | null;
  postCredits?: Span | null;
}

/** A theme the user made (store.rs `CustomTheme`); lib/theme checks it before use. */
export interface CustomTheme {
  id: string;
  name: string;
  /** `#RRGGBB`. */
  accent: string;
  /** `#RRGGBB`, a near-black. */
  base: string;
  /** Percent of the accent mixed into the greys. */
  tint: number;
}

/** How subtitles look in the player (store.rs `SubtitleStyle`). */
export interface SubtitleStyle {
  /** Percent of normal size. */
  size: number;
  /** Percent of the picture height above the usual spot. */
  raise: number;
  color: string;
  /** Percent. */
  opacity: number;
  outline: "none" | "thin" | "medium" | "thick";
  outlineColor: string;
  /** Opacity of a dark box behind the text, percent (0 = none). */
  background: number;
  /** System font family name (older saved styles may lack it): plain-text subtitles always use it, styled ones only when `fontFromSubtitles` is false. */
  font?: string;
  /** Styled subtitles keep their release's font ("From the subtitles"). Missing in styles saved before the choice: see SubtitleSettings' `keepsReleaseFont`. */
  fontFromSubtitles?: boolean;
}
