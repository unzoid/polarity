import { lazyNamed } from "../lib/ui";

export const LazyDiscover = lazyNamed(() => import("./Discover"), "Discover");
export const LazyLibrary = lazyNamed(() => import("./Library"), "Library");
export const LazyLibraryCollection = lazyNamed(() => import("./Library"), "LibraryCollection");
export const LazyLibraryPlaylist = lazyNamed(() => import("./Library"), "LibraryPlaylist");
export const LazyCalendar = lazyNamed(() => import("./Calendar"), "Calendar");
export const LazySearch = lazyNamed(() => import("./Search"), "Search");
export const LazyPerson = lazyNamed(() => import("./Person"), "Person");
export const LazyAnime = lazyNamed(() => import("./Anime"), "Anime");
export const LazyAnimeBrowse = lazyNamed(() => import("./Anime"), "AnimeBrowse");
export const LazyAnimeSchedule = lazyNamed(() => import("./Anime"), "AnimeSchedule");
