import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { AnimeCard, BrowseFilters } from "./anime/anilist";
import type { ContentType, MetaPreview, Stream } from "./types";
import { isLinkId } from "./party/links";
import { isFileId } from "./localFiles/ids";
import { isSettingsOpen } from "./settings/overlay";
import { dismissDepth, dismissTop } from "./ui/dismiss";
import { pressEscape } from "./ui/systemBack";

export type TabRoute =
  | { name: "home" }
  | { name: "discover"; type: ContentType; catalog?: string; genre?: string; addon?: string }
  | { name: "anime" }
  | { name: "library" }
  | { name: "calendar" }
  | { name: "search" }
  | { name: "settings"; page?: string };

export type Route =
  | TabRoute
  | { name: "detail"; type: ContentType; id: string; preview?: MetaPreview; entry?: number; episode?: string; season?: number }
  | { name: "anime-detail"; id: number; preview?: AnimeCard }
  | { name: "anime-schedule" }
  | ({ name: "anime-browse"; title?: string } & Partial<Pick<BrowseFilters, "genre" | "tag" | "season" | "year" | "format" | "sort">>)
  | { name: "library-collection"; view: "saved" | "watched" | "playlists" | "downloads" }
  | { name: "playlist"; id: string; fresh?: boolean }
  | { name: "person"; id: number; title?: string }
  | { name: "player"; type: ContentType; metaId: string; videoId: string; stream?: Stream; shuffle?: boolean; startParty?: boolean };

export interface Entry { key: number; route: Route }

interface Router {
  stack: Entry[]; kept: Entry[]; current: Route;
  navigate: (route: Route) => void; tab: (route: TabRoute) => void; replace: (route: Route) => void;
  back: () => void; backTo: (key: number) => void;
}

type RouterActions = Pick<Router, "navigate" | "tab" | "replace" | "back" | "backTo">;
type DeferredDetail = { key: number; route: Route };
type RouterState = { stack: Entry[]; kept: Entry[]; deferred?: DeferredDetail };

const RouterContext = createContext<Router | null>(null);
const ActionsContext = createContext<RouterActions | null>(null);
const MAX_DEPTH = 8;
let nextKey = 100;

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

  const current = stack[stack.length - 1].route;
  const currentRef = useRef(current);
  currentRef.current = current;

  useEffect(() => {
    const onMouse = (e: MouseEvent) => {
      if (e.button !== 3) return;
      e.preventDefault();
      if (dismissDepth() > 0) {
        dismissTop();
        return;
      }
      if (
        isSettingsOpen() ||
        currentRef.current.name === "player" ||
        document.querySelector('[role="menu"]:not([hidden]), [data-slot="popover-content"]:not([hidden])')
      ) {
        pressEscape();
        return;
      }
      back();
    };
    window.addEventListener("mouseup", onMouse);
    return () => window.removeEventListener("mouseup", onMouse);
  }, [back]);

  const actions = useMemo(() => ({ navigate, tab, replace, back, backTo }), [navigate, tab, replace, back, backTo]);
  const value = useMemo(() => ({ stack, kept, current, ...actions }), [stack, kept, current, actions]);
  return (
    <ActionsContext.Provider value={actions}>
      <RouterContext.Provider value={value}>{children}</RouterContext.Provider>
    </ActionsContext.Provider>
  );
}

const requireCtx = <T,>(ctx: React.Context<T | null>, name: string): T => {
  const v = useContext(ctx);
  if (!v) throw new Error(`${name} outside RouterProvider`);
  return v;
};
export const useNavigation = () => requireCtx(ActionsContext, "useNavigation");
export const useRouter = () => requireCtx(RouterContext, "useRouter");

function underlyingDetail(top: Route, route: Route): Route | undefined {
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

const clampStack = (next: Entry[]): Entry[] => (next.length > MAX_DEPTH ? [next[0], ...next.slice(-(MAX_DEPTH - 1))] : next);

export function pushed(stack: Entry[], route: Route, key: () => number): Entry[] {
  const top = stack[stack.length - 1].route;
  const detail = underlyingDetail(top, route);
  const add: Route[] = detail ? [detail, route] : [route];
  return clampStack([...stack, ...add.map((r) => ({ key: key(), route: r }))]);
}
const sectionOf = (r: Route) => (r.name === "discover" ? `discover:${r.type}` : r.name);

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

export const rootTab = (stack: Entry[]): TabRoute => stack[0].route as TabRoute;
