import { enBundle, t, type MessageBundle, type PlainKey } from "../i18n";

const PAGE_LABEL_KEYS = {
  account: "settings.section.account",
  playback: "settings.section.playback",
  sources: "settings.section.sources",
  subtitles: "settings.page.subtitles",
  appearance: "settings.section.appearance",
  browsing: "settings.section.browsing",
  anime: "settings.section.anime",
  notifications: "settings.section.notifications",
  controls: "settings.page.controls",
  controller: "settings.section.controller",
  marketplace: "settings.page.marketplace",
  addons: "settings.section.addons",
  services: "settings.section.services",
  advanced: "settings.section.advanced",
  about: "settings.page.about",
} as const satisfies Record<string, PlainKey>;

export type PageId = keyof typeof PAGE_LABEL_KEYS;
export const PAGE_IDS = Object.keys(PAGE_LABEL_KEYS) as PageId[];

/** The settings pages, in sidebar order. Icons live with the UI (components/settings/pages.ts). */
export const PAGE_LABELS: Record<PageId, string> = Object.defineProperties(
  {} as Record<PageId, string>,
  Object.fromEntries(
    PAGE_IDS.map((id) => [
      id,
      {
        enumerable: true,
        get: () => t(PAGE_LABEL_KEYS[id]),
      },
    ]),
  ),
);

/** English fallback label for a settings page (used so search works in English from any locale). */
export function englishPageLabel(id: PageId): string {
  const val = (enBundle as MessageBundle)[PAGE_LABEL_KEYS[id]];
  return typeof val === "string" ? val : PAGE_LABELS[id];
}

/** A part of a long page with a view of its own: Settings / Playback / Player. */
export type PageSection = {
  id: string;
  readonly label: string;
  readonly caption: string;
  readonly englishLabel: string;
  settings: readonly string[];
};

const sec = (id: string, labelKey: PlainKey, captionKey: PlainKey, settings: readonly string[]): PageSection => {
  const entry = { id, settings } as PageSection;
  Object.defineProperties(entry, {
    label: { enumerable: true, get: () => t(labelKey) },
    caption: { enumerable: true, get: () => t(captionKey) },
    englishLabel: {
      enumerable: false,
      get: () => {
        const val = (enBundle as MessageBundle)[labelKey];
        return typeof val === "string" ? val : t(labelKey);
      },
    },
  });
  return entry;
};

/** Pages too long to take in at once, split into sections. */
export const PAGE_SECTIONS: Partial<Record<PageId, readonly PageSection[]>> = {
  playback: [
    sec("autoplay", "settings.subsection.playback.autoplay.label", "settings.subsection.playback.autoplay.caption", [
      "autoPickSource", "autoplayNext", "autoplayCountdown", "stillWatchingAfter", "nextUpTiming",
    ]),
    sec("skipping", "settings.subsection.playback.skipping.label", "settings.subsection.playback.skipping.caption", [
      "autoSkip", "autoSkipRecaps", "autoSkipDelay", "preferFileChapters",
    ]),
    sec("resuming", "settings.subsection.playback.resuming.label", "settings.subsection.playback.resuming.caption", [
      "resumePlayback", "resumeRewind", "watchedThreshold",
    ]),
    sec("downloads", "settings.subsection.playback.downloads.label", "settings.subsection.playback.downloads.caption", [
      "autoDownloadNext", "autoDownloadRemoveWatched",
    ]),
    sec("player", "settings.subsection.playback.player.label", "settings.subsection.playback.player.caption", [
      "startFullscreen", "pauseOnMinimize", "discordPresence", "discordJoin", "rememberSpeed",
    ]),
    sec("controls", "settings.subsection.playback.controls.label", "settings.subsection.playback.controls.caption", [
      "timeDisplay", "showPlayingFormat", "loadingDetails", "seekStep", "controlsHideSecs",
      "pauseShowsControls", "pauseDetails", "holdSpeed", "clickAction", "wheelAction",
    ]),
  ],
  subtitles: [
    sec("languages", "settings.subsection.subtitles.languages.label", "settings.subsection.subtitles.languages.caption", [
      "audioLanguage", "subtitleLanguage", "subtitleMode", "preferSdh", "secondSubtitles", "secondSubtitleLanguage",
    ]),
    sec("style", "settings.subsection.subtitles.style.label", "settings.subsection.subtitles.style.caption", [
      "subtitleStyle", "subtitleDelay", "subtitleFont", "subtitleSize", "subtitlePosition",
      "subtitleColor", "subtitleOpacity", "subtitleOutline", "subtitleBackground",
    ]),
    sec("sound", "settings.subsection.subtitles.sound.label", "settings.subsection.subtitles.sound.caption", [
      "dialogueBoost", "volumeLeveling", "drcProfile", "maxVolume", "passthrough",
    ]),
  ],
  browsing: [
    sec("general", "settings.subsection.browsing.general.label", "settings.subsection.browsing.general.caption", [
      "startPage", "displayLanguage", "language", "viewingLimit", "viewingHideUnrated", "matureContent", "searchSuggestions", "saveRecentSearches",
    ]),
    sec("pages", "settings.subsection.browsing.pages.label", "settings.subsection.browsing.pages.caption", [
      "heroAutoplay", "showContinueWatching", "hideWatched", "hiddenTitles", "trailerAutoplay", "trailerSound", "showCalendar",
    ]),
    sec("cards", "settings.subsection.browsing.cards.label", "settings.subsection.browsing.cards.caption", [
      "showCardTitles", "showCardDetails", "showCardRatings", "cardRatingPosition", "ratingColors",
      "episodeLayout", "hideEpisodeThumbs", "hideEpisodeDescriptions",
    ]),
  ],
  anime: [
    sec("language", "settings.subsection.anime.language.label", "settings.subsection.anime.language.caption", [
      "animeTitles", "animeVoices", "animeAudioLanguage", "animeSubtitleLanguage",
    ]),
    sec("browsing", "settings.subsection.anime.browsing.label", "settings.subsection.anime.browsing.caption", [
      "animeShelves", "animeCardTitles", "animeCardPeek", "animeCardScores", "animeScoreFormat",
      "animeCardCountdown", "animeSeparateEntries", "animeScheduleAll",
    ]),
    sec("episodes", "settings.subsection.anime.episodes.label", "settings.subsection.anime.episodes.caption", [
      "animeReadOn", "animeHideUnplayable", "animeSkipFiller", "animeHideRecaps", "animeNo4k", "animeSpoilerTags", "animePreferredGroups",
    ]),
  ],
};

/** The section of `page` that holds the setting `id`, if the page has sections and it's in one. */
export const sectionOf = (page: PageId, id: string) => PAGE_SECTIONS[page]?.find((s) => s.settings.includes(id));
