import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { AnimeCard, BrowseFilters } from "./anime/anilist";
import type { ContentType, MetaPreview, Stream } from "./types";
import { isLinkId } from "./party/links";
import { isFileId } from "./localFiles/ids";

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
type RouterState = { stack: Entry[]; kept: Entry[] };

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
  const setStack = useCallback((change: (stack: Entry[]) => Entry[]) => setState((s) => withStack(s, change(s.stack))), []);

  const navigate = useCallback((route: Route) => setStack((s) => pushed(s, route, () => nextKey++)), [setStack]);
  const tab = useCallback((route: TabRoute) => {
    setState((s) => {
      const same = (e: Entry) => JSON.stringify(e.route) === JSON.stringify(route);
      if (s.stack.length === 1 && same(s.stack[0])) return s;
      const own = keep.current ? s.kept.find(same) : undefined;
      return withStack(s, [own ?? { key: nextKey++, route }]);
    });
  }, []);
  const replace = useCallback((route: Route) => setStack((s) => [...s.slice(0, -1), { key: nextKey++, route }]), [setStack]);
  const back = useCallback(() => setStack((s) => (s.length > 1 ? s.slice(0, -1) : s)), [setStack]);
  const backTo = useCallback((key: number) => {
    setStack((s) => {
      const at = s.findIndex((e) => e.key === key);
      return at >= 0 && at < s.length - 1 ? s.slice(0, at + 1) : s;
    });
  }, [setStack]);

  useEffect(() => {
    const onMouse = (e: MouseEvent) => { if (e.button === 3) { e.preventDefault(); back(); } };
    window.addEventListener("mouseup", onMouse);
    return () => window.removeEventListener("mouseup", onMouse);
  }, [back]);

  const actions = useMemo(() => ({ navigate, tab, replace, back, backTo }), [navigate, tab, replace, back, backTo]);
  const value = useMemo(() => ({ stack, kept, current: stack[stack.length - 1].route, ...actions }), [stack, kept, actions]);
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

export function pushed(stack: Entry[], route: Route, key: () => number): Entry[] {
  const top = stack[stack.length - 1].route;
  const add: Route[] = [];
  if (route.name === "player" && !isLinkId(route.metaId) && !isFileId(route.metaId) && top.name !== "player" && top.name !== "anime-detail" && !(top.name === "detail" && top.id === route.metaId))
    add.push({ name: "detail", type: route.type, id: route.metaId });
  add.push(route);
  const next = [...stack, ...add.map((r) => ({ key: key(), route: r }))];
  return next.length > MAX_DEPTH ? [next[0], ...next.slice(-(MAX_DEPTH - 1))] : next;
}

const sectionOf = (r: Route) => (r.name === "discover" ? `discover:${r.type}` : r.name);

export function withStack(state: RouterState, stack: Entry[]): RouterState {
  if (stack === state.stack) return state;
  const root = stack[0];
  if (state.kept.includes(root)) return { ...state, stack };
  return { stack, kept: [...state.kept.filter((e) => sectionOf(e.route) !== sectionOf(root.route)), root] };
}

export const rootTab = (stack: Entry[]): TabRoute => stack[0].route as TabRoute;
