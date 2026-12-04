/** The settings pages, in sidebar order. Icons live with the UI (components/settings/pages.ts). */
export const PAGE_LABELS = {
  account: "Account",
  playback: "Playback",
  sources: "Sources",
  subtitles: "Subtitles & Audio",
  appearance: "Appearance",
  browsing: "Browsing",
  anime: "Anime",
  notifications: "Notifications",
  controls: "Controls & TV",
  controller: "Controller",
  marketplace: "Marketplace",
  addons: "Add-ons",
  services: "Services",
  advanced: "Advanced",
  about: "About & Updates",
} as const;

export type PageId = keyof typeof PAGE_LABELS;
export const PAGE_IDS = Object.keys(PAGE_LABELS) as PageId[];

/** A part of a long page with a view of its own: Settings / Playback / Player. */
export type PageSection = { id: string; label: string; caption: string; settings: readonly string[] };

const sec = (id: string, label: string, caption: string, settings: readonly string[]): PageSection => ({ id, label, caption, settings });

/** Pages too long to take in at once, split into sections. */
export const PAGE_SECTIONS: Partial<Record<PageId, readonly PageSection[]>> = {
  playback: [
    sec("autoplay", "Autoplay", "Source selection, next episode and Still Watching", ["autoPickSource", "autoplayNext", "autoplayCountdown", "stillWatchingAfter", "nextUpTiming"]),
    sec("skipping", "Skipping", "Intros, recaps and chapters", ["autoSkip", "autoSkipRecaps", "autoSkipDelay", "preferFileChapters"]),
    sec("resuming", "Resuming", "Resume position and watched threshold", ["resumePlayback", "resumeRewind", "watchedThreshold"]),
    sec("downloads", "Downloads", "Next-episode downloads", ["autoDownloadNext", "autoDownloadRemoveWatched"]),
    sec("player", "Player", "Fullscreen, minimize, speed and Discord", ["startFullscreen", "pauseOnMinimize", "discordPresence", "discordJoin", "rememberSpeed"]),
    sec("controls", "On-Screen Controls", "Clock, skip step, pause behavior, clicks and scroll", [
      "timeDisplay", "showPlayingFormat", "loadingDetails", "seekStep", "controlsHideSecs",
      "pauseShowsControls", "pauseDetails", "holdSpeed", "clickAction", "wheelAction",
    ]),
  ],
  subtitles: [
    sec("languages", "Languages", "Audio, subtitles, SDH and second subtitle", ["audioLanguage", "subtitleLanguage", "subtitleMode", "preferSdh", "secondSubtitles", "secondSubtitleLanguage"]),
    sec("style", "Subtitle Style", "Font, size, colour, position and timing", [
      "subtitleStyle", "subtitleDelay", "subtitleFont", "subtitleSize", "subtitlePosition",
      "subtitleColor", "subtitleOpacity", "subtitleOutline", "subtitleBackground",
    ]),
    sec("sound", "Sound", "Dialogue, volume leveling, dynamic range and passthrough", ["dialogueBoost", "volumeLeveling", "drcProfile", "maxVolume", "passthrough"]),
  ],
  browsing: [
    sec("general", "General", "Start page, language, family and search", ["startPage", "language", "viewingLimit", "viewingHideUnrated", "matureContent", "searchSuggestions", "saveRecentSearches"]),
    sec("pages", "Home & Title Pages", "Carousel, Continue Watching, hidden titles, trailers and calendar", [
      "heroAutoplay", "showContinueWatching", "hideWatched", "hiddenTitles", "trailerAutoplay", "trailerSound", "showCalendar",
    ]),
    sec("cards", "Cards & Episodes", "Cards, ratings, episodes and spoilers", [
      "showCardTitles", "showCardDetails", "showCardRatings", "cardRatingPosition", "ratingColors",
      "episodeLayout", "hideEpisodeThumbs", "hideEpisodeDescriptions",
    ]),
  ],
  anime: [
    sec("language", "Language", "Titles, voices, audio and subtitles", ["animeTitles", "animeVoices", "animeAudioLanguage", "animeSubtitleLanguage"]),
    sec("browsing", "Shelves & Cards", "Shelves, cards, scores and schedule", [
      "animeShelves", "animeCardTitles", "animeCardPeek", "animeCardScores", "animeScoreFormat",
      "animeCardCountdown", "animeSeparateEntries", "animeScheduleAll",
    ]),
    sec("episodes", "Episodes & Sources", "Filler, recaps, franchise and release groups", [
      "animeReadOn", "animeHideUnplayable", "animeSkipFiller", "animeHideRecaps", "animeNo4k", "animeSpoilerTags", "animePreferredGroups",
    ]),
  ],
};

/** The section of `page` that holds the setting `id`, if the page has sections and it's in one. */
export const sectionOf = (page: PageId, id: string) => PAGE_SECTIONS[page]?.find((s) => s.settings.includes(id));
