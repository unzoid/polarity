import type { Shot } from "../components/OpticalStage";

export type { Shot };

export type CardShot = {
  id: string;
  light: string;
  dark: string;
  width: number;
  height: number;
  alt: string;
};

export const STAGE_SHOTS = {
  show: {
    id: "show",
    light: "/shots/show-light-2400.webp",
    dark: "/shots/show-dark-2400.webp",
    lightSm: "/shots/show-light-1200.webp",
    darkSm: "/shots/show-dark-1200.webp",
    width: 2400,
    height: 1500,
    alt: "Polarity’s desktop interface showing Big Buck Bunny in the hero banner above a row of classic public-domain film posters",
  },
  search: {
    id: "search",
    light: "/shots/search-light-2400.webp",
    dark: "/shots/search-dark-2400.webp",
    lightSm: "/shots/search-light-1200.webp",
    darkSm: "/shots/search-dark-1200.webp",
    width: 2400,
    height: 1500,
    alt: "Polarity’s search for “slow burn mystery, not scary”, with Slow burn, Mystery and Not scary as removable filters and a grid of classic public-domain films",
  },
  party: {
    id: "party",
    light: "/shots/party-dark-2400.webp",
    dark: "/shots/party-dark-2400.webp",
    lightSm: "/shots/party-dark-1200.webp",
    darkSm: "/shots/party-dark-1200.webp",
    width: 2400,
    height: 1500,
    alt: "A watch party’s room settings in Polarity over Big Buck Bunny: approve joins, host-only playback controls, wait for everyone, and a Watch a link field",
  },
  tv: {
    id: "tv",
    light: "/shots/tv-dark-2400.webp",
    dark: "/shots/tv-dark-2400.webp",
    lightSm: "/shots/tv-dark-1200.webp",
    darkSm: "/shots/tv-dark-1200.webp",
    width: 2400,
    height: 1350,
    alt: "Polarity’s TV mode: Big Buck Bunny in Continue Watching with large cards and a focus ring, classic film posters below, and a clock",
  },
  anime: {
    id: "anime",
    light: "/shots/anime-light-2400.webp",
    dark: "/shots/anime-dark-2400.webp",
    lightSm: "/shots/anime-light-1200.webp",
    darkSm: "/shots/anime-dark-1200.webp",
    width: 2400,
    height: 1500,
    alt: "An anime’s episode list in Polarity, with filler and recap episodes marked and classic Japanese woodblock art thumbnails",
  },
} satisfies Record<string, Shot>;

export const CARD_SHOTS = {
  profiles: {
    id: "profiles",
    light: "/shots/profiles-card-light.webp",
    dark: "/shots/profiles-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s profile picker (“Who’s watching?”) with Alex (PIN-locked), Sam, Kids, Add Profile and Manage Profiles",
  },
  playlists: {
    id: "playlists",
    light: "/shots/playlists-card-light.webp",
    dark: "/shots/playlists-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s Import Playlist dialog for pasting a public Letterboxd list link over playlists of classic public-domain films",
  },
  timeline: {
    id: "timeline",
    light: "/shots/timeline-card-dark.webp",
    dark: "/shots/timeline-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s video player showing Big Buck Bunny with a timeline frame preview thumbnail and timestamp above the seek bar",
  },
  traktSimkl: {
    id: "trakt-simkl",
    light: "/shots/trakt-simkl-card-light.webp",
    dark: "/shots/trakt-simkl-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s Services settings with Trakt and Simkl linked, watchlist sync enabled, Trakt import and post-watch ratings toggle",
  },
  anilistMal: {
    id: "anilist-mal",
    light: "/shots/anilist-mal-card-light.webp",
    dark: "/shots/anilist-mal-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s Services settings with AniList and MyAnimeList linked and one-click anime list import",
  },
  skip: {
    id: "skip",
    light: "/shots/skip-card-light.webp",
    dark: "/shots/skip-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s Playback Skipping settings showing Skip intros, Skip recaps, a 5-second delay slider and chapter detection",
  },
  order: {
    id: "order",
    light: "/shots/order-card-dark.webp",
    dark: "/shots/order-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s Episode Order menu offering As Aired, DVD Order, Absolute Order and Story Arcs over an episode list",
  },
  palette: {
    id: "palette",
    light: "/shots/palette-card-light.webp",
    dark: "/shots/palette-card-dark.webp",
    width: 1040,
    height: 650,
    alt: "Polarity’s command palette with scope filters, Continue Watching titles and keyboard navigation hints",
  },
} satisfies Record<string, CardShot>;
