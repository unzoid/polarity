import type { NativeTabsState } from "./platform/nativeTabs";
import { rootTab, type Entry, type Route, type TabRoute } from "./router";

export type NavLink = { route: TabRoute; label: string; icon?: string };

const ICONS: Record<string, string> = {
  home: "house", "discover:series": "tv", "discover:movie": "film",
  anime: "sparkles", library: "books.vertical", search: "magnifyingglass",
};

export const MAX_NATIVE_TABS = 5;

export const tabId = (route: TabRoute): string => (route.name === "discover" ? `discover:${route.type}` : route.name);

export function nativeTabsState(links: NavLink[], stack: Entry[], covered: boolean, fade = false): NativeTabsState {
  const tabs = links.slice(0, MAX_NATIVE_TABS).map((l) => ({ id: tabId(l.route), title: l.label, icon: l.icon ?? ICONS[tabId(l.route)] ?? "square" }));
  const root = tabId(rootTab(stack));
  const playing = stack[stack.length - 1].route.name === "player";
  const faded = covered && fade && !playing;
  return { tabs, selected: tabs.some((t) => t.id === root) ? root : null, hidden: playing || (covered && !faded), ...(faded ? { covered: true } : {}) };
}

export const tabRoute = (links: NavLink[], id: string): TabRoute | undefined => links.find((l) => tabId(l.route) === id)?.route;

const COLLECTIONS = { saved: "Saved", watched: "Watched", playlists: "Playlists", downloads: "Downloads" } as const;
const STATIC_TITLES: Partial<Record<Route["name"], string>> = {
  home: "Home", anime: "Anime", library: "Library", calendar: "Calendar",
  search: "Search", settings: "Settings", "anime-schedule": "Schedule", playlist: "Playlist", player: "Player",
};

export function routeTitle(route: Route): string {
  const fixed = STATIC_TITLES[route.name];
  if (fixed) return fixed;
  if (route.name === "discover") return route.type === "movie" ? "Movies" : "Series";
  if (route.name === "detail") return route.preview?.name ?? (route.type === "movie" ? "Movie" : "Series");
  if (route.name === "anime-detail") return route.preview?.title.english ?? route.preview?.title.romaji ?? "Anime";
  if (route.name === "anime-browse") return route.title ?? "Anime";
  if (route.name === "library-collection") return COLLECTIONS[route.view];
  if (route.name === "person") return route.title ?? "Person";
  return "";
}

export const backHistory = (stack: Entry[]): string[] => stack.slice(0, -1).reverse().map((e) => routeTitle(e.route));
