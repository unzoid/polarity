import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { AnimeCard, BrowseFilters } from "./anime/anilist";
import type { ContentType, MetaPreview, Stream } from "./types";
import { isLinkId } from "./party/links";
import { isFileId } from "./localFiles/ids";

export type TabRoute =
  | { name: "home" }
  /** Movies or Series; from a Home shelf's heading, opened at that shelf's catalog and genre (#48). */
  /** `addon`: `catalog` is that add-on's (#206), not one of Polarity's. */
  | { name: "discover"; type: ContentType; catalog?: string; genre?: string; addon?: string }
  | { name: "anime" }
  | { name: "library" }
  | { name: "calendar" }
  | { name: "search" }
  | { name: "settings"; page?: string };

export type Route =
  | TabRoute
  /**
   * `entry`: TV mode with seasons as separate shows (#22), the AniList entry whose episodes the page shows.
   * `episode`: a link to one episode (#163): the page opens on its season with its sources listed.
   * `season`: auto-select this season number inside the unified show view (e.g. when opened from a seasonal anime shelf).
   */
  | { name: "detail"; type: ContentType; id: string; preview?: MetaPreview; entry?: number; episode?: string; season?: number }
  /** An anime's own page, by AniList id. */
  | { name: "anime-detail"; id: number; preview?: AnimeCard }
  | { name: "anime-schedule" }
  /** The anime grid; from a shelf's heading (#48), with that shelf's filters and its title. */
  | ({ name: "anime-browse"; title?: string } & Partial<Pick<BrowseFilters, "genre" | "tag" | "season" | "year" | "format" | "sort">>)
  /** One of Library's collections in full; `fresh`: a playlist just made, its name selected to type over. */
  | { name: "library-collection"; view: "saved" | "watched" | "playlists" | "downloads" }
  | { name: "playlist"; id: string; fresh?: boolean }
  /** A person's page, by TMDB id; `title`: their name, shown until the page loads. */
  | { name: "person"; id: number; title?: string }
  /** `shuffle`: the show's episodes in random order (lib/playback/shuffle.ts), progress left as it was. */
  | { name: "player"; type: ContentType; metaId: string; videoId: string; stream?: Stream; shuffle?: boolean; startParty?: boolean };

export interface Entry {
  key: number;
  route: Route;
}

interface Router {
  stack: Entry[];
  /**
   * The page each section last showed at its root, the current one's included: a section switched back to opens
   * that same page (its key), scrolled where it was, as a phone app's tabs do. App.tsx keeps them mounted on a phone.
   */
  kept: Entry[];
  current: Route;
  navigate: (route: Route) => void;
  /** Switch top-level tab: resets the stack. */
  tab: (route: TabRoute) => void;
  replace: (route: Route) => void;
  back: () => void;
  /** Back to the page `key`, every page over it gone at once (a phone's title sheet closing its stacked titles). */
  backTo: (key: number) => void;
}

/** What changes the stack, without the stack: these never change, so what only navigates never renders again. */
type RouterActions = Pick<Router, "navigate" | "tab" | "replace" | "back" | "backTo">;

const RouterContext = createContext<Router | null>(null);
const ActionsContext = createContext<RouterActions | null>(null);
const MAX_DEPTH = 8;
let nextKey = 100;

/**
 * A stack router. Screens below the top stay mounted (hidden with
 * `content-visibility`), so going back is instant and keeps scroll position —
 * no refetch, no re-layout, no lost place in a long grid.
 */
export function RouterProvider({ children, initial, keepSections = false }: { children: ReactNode; initial?: Route[]; keepSections?: boolean }) {
  const keep = useRef(keepSections);
  keep.current = keepSections;
  const [{ stack, kept }, setState] = useState<RouterState>(() => {
    const stack = (initial ?? [{ name: "home" }]).map((route, key) => ({ key, route }));
    return { stack, kept: [stack[0]] };
  });

  const navigate = useCallback((route: Route) => {
    setState((s) => {
      const top = s.stack[s.stack.length - 1].route;
      const detail = underlyingDetail(top, route);
      const playerKey = nextKey++;
      // Defer mounting an auto-inserted detail route until playback exits (`back`), so playing directly
      // from Home/Continue Watching never mounts a hidden Detail tree competing with Video Frame 1.
      const next = clampStack([...s.stack, { key: playerKey, route }]);
      const base = withStack(s, next);
      return { ...base, deferred: detail ? { key: playerKey, route: detail } : undefined };
    });
  }, []);
  const tab = useCallback((route: TabRoute) => {
    setState((s) => {
      if (s.stack.length === 1 && sameRoute(s.stack[0].route, route)) return s;
      // On a phone (`keepSections`), the section's own page again, where it was left (its pushed pages go);
      // otherwise, or a section opened otherwise, a new page.
      const own = keep.current ? s.kept.find((e) => sameRoute(e.route, route)) : undefined;
      return { ...withStack(s, [own ?? { key: nextKey++, route }]), deferred: undefined };
    });
  }, []);
  const replace = useCallback((route: Route) => {
    setState((s) => {
      const top = s.stack[s.stack.length - 1];
      const key = nextKey++;
      let deferred: DeferredDetail | undefined;
      if (s.deferred && top.key === s.deferred.key && route.name === "player") {
        const under = s.stack.length > 1 ? s.stack[s.stack.length - 2].route : undefined;
        const nextDetail = under ? underlyingDetail(under, route) : undefined;
        if (nextDetail) deferred = { key, route: nextDetail };
      }
      const next = [...s.stack.slice(0, -1), { key, route }];
      return { ...withStack(s, next), deferred };
    });
  }, []);
  const back = useCallback(() => {
    setState((s) => {
      if (s.stack.length <= 1) return s;
      const top = s.stack[s.stack.length - 1];
      if (s.deferred && top.key === s.deferred.key) {
        const next = [...s.stack.slice(0, -1), { key: nextKey++, route: s.deferred.route }];
        return { ...withStack(s, next), deferred: undefined };
      }
      return { ...withStack(s, s.stack.slice(0, -1)), deferred: undefined };
    });
  }, []);
  const backTo = useCallback((key: number) => {
    setState((s) => {
      const at = s.stack.findIndex((e) => e.key === key);
      if (at < 0 || at >= s.stack.length - 1) return s;
      return { ...withStack(s, s.stack.slice(0, at + 1)), deferred: undefined };
    });
  }, []);

  // Mouse "back" button, like every native app.
  useEffect(() => {
    const onMouse = (e: MouseEvent) => {
      if (e.button === 3) {
        e.preventDefault();
        back();
      }
    };
    window.addEventListener("mouseup", onMouse);
    return () => window.removeEventListener("mouseup", onMouse);
  }, [back]);

  const actions = useMemo(() => ({ navigate, tab, replace, back, backTo }), [navigate, tab, replace, back, backTo]);
  const value = useMemo(
    () => ({ stack, kept, current: stack[stack.length - 1].route, ...actions }),
    [stack, kept, actions],
  );
  return (
    <ActionsContext.Provider value={actions}>
      <RouterContext.Provider value={value}>{children}</RouterContext.Provider>
    </ActionsContext.Provider>
  );
}

/**
 * Navigation only, for what opens or leaves pages but doesn't show where it is (every card): unlike `useRouter`,
 * a page change doesn't render it again. A tap on a card then renders the new page, not every card on the old one.
 */
export function useNavigation() {
  const ctx = useContext(ActionsContext);
  if (!ctx) throw new Error("useNavigation outside RouterProvider");
  return ctx;
}

export function useRouter() {
  const ctx = useContext(RouterContext);
  if (!ctx) throw new Error("useRouter outside RouterProvider");
  return ctx;
}

function underlyingDetail(top: Route, route: Route): Route | undefined {
  // A pasted link (#136) and a file on this device (#204) have no title page.
  if (
    route.name === "player" &&
    !isLinkId(route.metaId) &&
    !isFileId(route.metaId) &&
    top.name !== "player" &&
    top.name !== "anime-detail" &&
    !(top.name === "detail" && top.id === route.metaId)
  ) {
    return { name: "detail", type: route.type, id: route.metaId };
  }
  return undefined;
}

function clampStack(next: Entry[]): Entry[] {
  return next.length > MAX_DEPTH ? [next[0], ...next.slice(-(MAX_DEPTH - 1))] : next;
}

/**
 * `stack` with `route` on top. The player always goes over its title's page, so Back from it lands
 * there whatever started it (Continue Watching, Downloads, a card's menu: test report 1, item 5);
 * a second Back returns to where you were. Deep stacks drop their oldest pushed pages, never the
 * tab at the bottom (rootTab reads it).
 */
export function pushed(stack: Entry[], route: Route, key: () => number): Entry[] {
  const top = stack[stack.length - 1].route;
  const detail = underlyingDetail(top, route);
  const add: Route[] = detail ? [detail, route] : [route];
  return clampStack([...stack, ...add.map((r) => ({ key: key(), route: r }))]);
}

type DeferredDetail = { key: number; route: Route };
type RouterState = { stack: Entry[]; kept: Entry[]; deferred?: DeferredDetail };

/** Which section a root page is (navTabs.ts tabId, for any route): one page kept for each. */
const sectionOf = (r: Route) => (r.name === "discover" ? `discover:${r.type}` : r.name);

/** `state` with `stack`, its root kept as its section's page. */
export function withStack(state: RouterState, stack: Entry[]): RouterState {
  if (stack === state.stack) return state;
  const root = stack[0];
  if (state.kept.includes(root)) return { ...state, stack };
  return { ...state, stack, kept: [...state.kept.filter((e) => sectionOf(e.route) !== sectionOf(root.route)), root] };
}

function sameRoute(a: Route, b: Route): boolean {
  if (a === b) return true;
  if (a.name !== b.name) return false;
  switch (a.name) {
    case "discover": {
      const o = b as Extract<Route, { name: "discover" }>;
      return a.type === o.type && a.catalog === o.catalog && a.genre === o.genre && a.addon === o.addon;
    }
    case "settings":
      return a.page === (b as Extract<Route, { name: "settings" }>).page;
    case "home":
    case "anime":
    case "library":
    case "calendar":
    case "search":
    case "anime-schedule":
      return true;
    default:
      return JSON.stringify(a) === JSON.stringify(b);
  }
}

/** Which top-level nav item a route belongs to. */
export function rootTab(stack: Entry[]): TabRoute {
  return stack[0].route as TabRoute;
}
