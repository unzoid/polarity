import { getPrefs, setPrefs, usePrefs } from "../settings/prefs";

export const ANIME_SHELVES = [
  { id: "hero", label: "Featured" }, { id: "today", label: "Airing Today" }, { id: "season", label: "This Season" },
  { id: "trending", label: "Trending Now" }, { id: "upcoming", label: "Next Season" }, { id: "top", label: "Highest Rated" },
  { id: "popular", label: "Most Popular" }, { id: "movies", label: "Movies" }, { id: "genres", label: "Genres" },
] as const;

export type AnimeShelfId = (typeof ANIME_SHELVES)[number]["id"];
const hiddenIn = (value: string) => new Set(value.split(",").filter(Boolean));

export const useShelfVisible = () => {
  const hidden = hiddenIn(usePrefs().animeHiddenShelves);
  return (id: AnimeShelfId) => !hidden.has(id);
};

export function setShelfVisible(id: AnimeShelfId, visible: boolean) {
  const hidden = hiddenIn(getPrefs().animeHiddenShelves);
  visible ? hidden.delete(id) : hidden.add(id);
  setPrefs({ animeHiddenShelves: [...hidden].join(",") });
}

/** Splits comma-separated preferred release groups, most preferred first. */
export const preferredGroups = (setting: string): string[] => setting.split(",").map((g) => g.trim()).filter(Boolean);
