import { Component, memo, startTransition, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType, type CSSProperties, type ErrorInfo, type ReactNode, type UIEvent } from "react";
import "../styles/phone.css";
import "../styles/family-settings-phone.css";
import { Avatar } from "../components/Avatar";
import { usePlayerLayer } from "../components/PlayerLayer";
import { ProfileMenu } from "../components/ProfileMenu";
import {
  ShellOverlays,
  ShellToasts,
  routeTitle,
  shellCardAttrs,
  useEverMounted,
  useKeptTabs,
  useOverlayRuns,
  usePushedPageMotion,
  useShellKeydown,
  useShellSystemBack,
} from "../components/shared/shell";
import { EmptyState } from "../components/ui/EmptyState";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { useAccount } from "../lib/account";
import { ALL_GENRES, BROWSE_GENRES } from "../lib/catalog";
import { useSettings } from "../lib/net";
import { useRouter, type Entry, type Route, type TabRoute } from "../lib/router";
import { usePrefs, useSettingsOverlay } from "../lib/settings";
import { canPreloadChunks, lazyNamed, useDismiss, watchInputModality, whenIdle } from "../lib/ui";
import { createCollapseWriter, TabHeader, type CollapseWriter } from "./Header";
import { IconAnime, IconBack, IconHome, IconSearch } from "./icons";
import { OPEN_MS, reduced } from "./motion";
import { watchOrigins } from "./origin";
import { PhoneHome, type HomeView } from "./PhoneHome";
import { categories, notifications } from "./store";

const ListOverlay = lazyNamed(() => import("./ListOverlay"), "ListOverlay");
const NotificationsSheet = lazyNamed(() => import("./NotificationsSheet"), "NotificationsSheet");
const PhoneMy = lazyNamed(() => import("./PhoneMy"), "PhoneMy");
const PhoneSearch = lazyNamed(() => import("./PhoneSearch"), "PhoneSearch");
const PhoneSection = lazyNamed(() => import("./PhoneSection"), "PhoneSection");
const TitleSheet = lazyNamed(() => import("./TitleSheet"), "TitleSheet");
const SettingsOverlay = lazyNamed(() => import("../components/SettingsOverlay"), "SettingsOverlay");

let titleSheetPreloaded = false;
const preloadTitleSheet = () => {
  if (titleSheetPreloaded) return;
  titleSheetPreloaded = true;
  void TitleSheet.preload().catch(() => {
    titleSheetPreloaded = false;
  });
};

/** Rejects horizontal shelf/tab strips so `onScrollCapture` never reacts to sideways row scrolls. */
function isVerticalScroller(target: EventTarget | null): target is HTMLElement {
  if (!(target instanceof HTMLElement)) return false;
  if (target.scrollHeight - target.clientHeight <= 4) return false;
  if (
    target.classList.contains("ph-strip") ||
    target.classList.contains("ps-ep-strip") ||
    target.classList.contains("row-track") ||
    target.classList.contains("row-viewport") ||
    target.classList.contains("ph-chips")
  ) {
    return false;
  }
  return true;
}

export function PhoneApp({ Screen }: { Screen: ComponentType<{ route: Route }> }) {
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const settingsOverlay = useSettingsOverlay();
  const standaloneSettings = settingsOverlay.open && !settingsOverlay.embedded;
  const settingsMounted = useEverMounted(standaloneSettings);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const { runs, shown, origins, finish } = useOverlayRuns(pages, root, "sheet");
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });
  const notificationsOpen = notifications.use();
  const categoriesOpen = categories.use() !== null;
  const kbOpen = useKeyboardOpen();

  useLayoutEffect(() => ((document.documentElement.dataset.phoneUi = ""), () => void delete document.documentElement.dataset.phoneUi), []);
  useEffect(() => watchOrigins(), []);
  useEffect(watchInputModality, []);
  useEffect(() => {
    if (!canPreloadChunks()) return;
    let cancelIdle: (() => void) | undefined;
    const t = window.setTimeout(() => {
      cancelIdle = whenIdle(() => {
        preloadTitleSheet();
        void PhoneSearch.preload().catch(() => {});
        void PhoneMy.preload().catch(() => {});
      }, 2000);
    }, 1200);
    return () => {
      window.clearTimeout(t);
      cancelIdle?.();
    };
  }, []);

  const stackRef = useRef(stack);
  stackRef.current = stack;
  const runsRef = useRef(runs);
  runsRef.current = runs;
  const finishRef = useRef(finish);
  finishRef.current = finish;
  const runHandlers = useRef(new Map<number, { onGone: () => void; onClose: () => void }>());
  const handlersFor = (key: number) => {
    let h = runHandlers.current.get(key);
    if (!h) {
      h = {
        onGone: () => {
          runHandlers.current.delete(key);
          finishRef.current(key);
        },
        onClose: () => {
          const run = runsRef.current.find((r) => r.key === key);
          const firstKey = run?.entries[0]?.key ?? key;
          const at = stackRef.current.findIndex((e) => e.key === firstKey);
          if (at > 0) backTo(stackRef.current[at - 1].key);
        },
      };
      runHandlers.current.set(key, h);
    }
    return h;
  };

  useEffect(() => {
    const live = new Set(shown.map((r) => r.key));
    for (const k of origins.current.keys()) if (!live.has(k)) origins.current.delete(k);
    for (const k of runHandlers.current.keys()) if (!live.has(k)) runHandlers.current.delete(k);
  }, [root.key, shown, origins]);

  const firstSheet = shown.findIndex((r) => r.kind === "sheet");
  const topPage = shown.reduce((at, r, i) => (r.kind !== "sheet" && !r.leaving ? i : at), -1);
  const topRun = shown.reduce((at, r, i) => (!r.leaving ? i : at), -1);
  const covered = useCovered(shown.length > 0);
  const overlayOpen = shown.length > 0 || !!playing || standaloneSettings || notificationsOpen || categoriesOpen;
  const barZ = firstSheet >= 0 ? 19 + firstSheet * 2 : 500;

  useDismiss(root.route.name === "home" && pages.length === 1 && homeView.kind !== "all", () => setHomeView({ kind: "all" }));
  useShellKeydown({ playing: !!playing, back });
  useShellSystemBack({ playing: !!playing, stack, tab });

  const tabs = useKeptTabs(kept, root);
  const stage = useRef<HTMLDivElement>(null);
  const fadeFrom = useRef(root);
  useLayoutEffect(() => {
    if (fadeFrom.current.key === root.key) return;
    const from = fadeFrom.current;
    fadeFrom.current = root;
    const el = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${root.key}"]`);
    const old = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${from.key}"]`);
    if (!el || reduced()) return;
    const dir = Math.sign(tabIndex(root.route) - tabIndex(from.route)) || 1;
    const ease = "cubic-bezier(0.2, 0.8, 0.2, 1)";
    old?.setAttribute("data-fading", "");
    const out = old?.animate([{ opacity: 1, translate: "0 0" }, { opacity: 0, translate: `${-dir * 36}px 0` }], { duration: 180, easing: ease, fill: "forwards" });
    void el.animate([{ opacity: 0, translate: `${dir * 36}px 0` }, { opacity: 1, translate: "0 0" }], { duration: 240, easing: ease }).finished.finally(() => {
      out?.cancel();
      old?.removeAttribute("data-fading");
    });
  }, [root]);

  return (
    <div className="ph app" {...shellCardAttrs(settings)} data-playing={playing ? "" : undefined} data-player-leaving={playerLeaving} data-kb-open={kbOpen ? "" : undefined}>
      <div
        className="ph-main"
        data-settings-open={standaloneSettings || undefined}
        inert={!!playing || standaloneSettings || undefined}
        onPointerDownCapture={(e) => {
          if (!titleSheetPreloaded && (e.target as Element | null)?.closest?.("[data-origin]")) preloadTitleSheet();
        }}
      >
        <div className="ph-stage" ref={stage}>
          {tabs.map((e) => (
            <section key={e.key} className="ph-tab" data-tab-key={e.key} data-active={e === root} inert={e !== root || covered || undefined}>
              <ErrorBoundary where={`tab ${e.route.name}`}>
                <TabPage
                  route={e.route}
                  active={e === root && !covered && !playing}
                  selected={e === root}
                  overlayOpen={overlayOpen}
                  homeView={homeView}
                  onHomeView={setHomeView}
                  Screen={Screen}
                />
              </ErrorBoundary>
            </section>
          ))}
        </div>
        <TabBar rootKey={root.key} at={root.route.name} z={barZ} hidden={kbOpen} hasOverlays={stack.length > 1} tab={tab} onTop={backTo} />
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          const h = handlersFor(r.key);
          if (r.kind === "sheet") {
            return (
              <SheetErrorBoundary key={r.key} leaving={!!r.leaving} z={z} onClose={h.onClose} onGone={h.onGone}>
                <Suspense fallback={null}>
                  <TitleSheet entries={r.entries} leaving={!!r.leaving} playing={!!playing} origin={origins.current.get(r.key)} z={z} onGone={h.onGone} onClose={h.onClose} onBack={back} />
                </Suspense>
              </SheetErrorBoundary>
            );
          }
          return <PushedPage key={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === topRun} visible={i === topPage} onGone={h.onGone} onBack={back} Screen={Screen} />;
        })}
      </div>
      <Categories
        onPick={(genre, type) => {
          setHomeView({ kind: "genre", genre, type });
          if (root.route.name !== "home") tab({ name: "home" });
          else if (pages.length > 1) backTo(root.key);
        }}
      />
      <div className="sheet-host" />
      <ProfileMenu trigger={false} />
      {settingsMounted && (
        <Suspense fallback={null}>
          <SettingsOverlay />
        </Suspense>
      )}
      <LazyNotificationsSheet />
      <ShellToasts playing={!!playing} />
      <ShellOverlays playing={!!playing} player={player} playerLeaving={playerLeaving} />
    </div>
  );
}

const NON_TEXT_INPUT_TYPES = new Set(["button", "checkbox", "color", "file", "hidden", "image", "radio", "range", "reset", "submit"]);

function isKeyboardInput(el: Element | null): boolean {
  if (!el) return false;
  if (el instanceof HTMLInputElement) return !NON_TEXT_INPUT_TYPES.has(el.type.toLowerCase());
  if (el instanceof HTMLTextAreaElement) return true;
  return el instanceof HTMLElement && el.isContentEditable;
}

/** Tracks whether an on-screen keyboard is likely open on phone so the bottom TabBar hides instead of floating above it. */
function useKeyboardOpen() {
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let baseWidth = window.innerWidth;
    let baseHeight = window.innerHeight;
    let shrunkWhileFocused = false;
    let dismissedAfterShrink = false;
    let blurTimer = 0;

    const currentHeight = () => window.visualViewport?.height ?? window.innerHeight;

    const sync = (fromFocusEvent = false) => {
      const w = window.innerWidth;
      const h = window.innerHeight;
      const vh = currentHeight();
      if (Math.abs(w - baseWidth) > 40) {
        baseWidth = w;
        baseHeight = h;
        shrunkWhileFocused = false;
        dismissedAfterShrink = false;
      } else if (h > baseHeight) {
        baseHeight = h;
      }

      const focused = isKeyboardInput(document.activeElement);
      if (!focused) {
        shrunkWhileFocused = false;
        dismissedAfterShrink = false;
        setOpen(false);
        return;
      }
      if (fromFocusEvent) dismissedAfterShrink = false;

      const shrunk = baseHeight - h > 120 || h - vh > 120;
      if (shrunk) {
        shrunkWhileFocused = true;
        dismissedAfterShrink = false;
        setOpen(true);
      } else if (shrunkWhileFocused) {
        shrunkWhileFocused = false;
        dismissedAfterShrink = true;
        setOpen(false);
      } else {
        setOpen(!dismissedAfterShrink);
      }
    };

    const onFocusIn = () => {
      if (blurTimer) {
        window.clearTimeout(blurTimer);
        blurTimer = 0;
      }
      sync(true);
    };
    const onFocusOut = () => {
      if (blurTimer) window.clearTimeout(blurTimer);
      blurTimer = window.setTimeout(() => {
        blurTimer = 0;
        sync(false);
      }, 0);
    };
    const onResize = () => sync(false);

    document.addEventListener("focusin", onFocusIn, true);
    document.addEventListener("focusout", onFocusOut, true);
    window.addEventListener("resize", onResize);
    window.visualViewport?.addEventListener("resize", onResize);
    sync(false);
    return () => {
      if (blurTimer) window.clearTimeout(blurTimer);
      document.removeEventListener("focusin", onFocusIn, true);
      document.removeEventListener("focusout", onFocusOut, true);
      window.removeEventListener("resize", onResize);
      window.visualViewport?.removeEventListener("resize", onResize);
    };
  }, []);
  return open;
}

class SheetErrorBoundary extends Component<
  { leaving: boolean; z: number; onClose: () => void; onGone: () => void; children: ReactNode },
  { failed: boolean }
> {
  state = { failed: false };
  private notifiedGone = false;

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("[title sheet] render failed", error, info.componentStack);
    if (this.props.leaving && !this.notifiedGone) {
      this.notifiedGone = true;
      this.props.onGone();
    }
  }

  componentDidUpdate() {
    if (this.state.failed && this.props.leaving && !this.notifiedGone) {
      this.notifiedGone = true;
      this.props.onGone();
    }
  }

  render() {
    if (!this.state.failed) return this.props.children;
    if (this.props.leaving) return null;
    return (
      <div className="ps-layer" style={{ zIndex: this.props.z }}>
        <div className="ps-scrim" onClick={this.props.onClose} aria-hidden />
        <div className="ps-sheet" role="dialog" aria-modal aria-label="Title">
          <EmptyState action={{ label: "Close", onClick: this.props.onClose }}>Something went wrong here.</EmptyState>
        </div>
      </div>
    );
  }
}

function useCovered(over: boolean) {
  const [covered, setCovered] = useState(over);
  useEffect(() => {
    if (!over) return setCovered(false);
    // Stagger past TitleSheet's OPEN_MS settle frame so `inert` style invalidation never collides with Episode/MLT mount.
    const t = window.setTimeout(() => startTransition(() => setCovered(true)), OPEN_MS + 120);
    return () => window.clearTimeout(t);
  }, [over]);
  return covered;
}

const TabPage = memo(function TabPage({
  route,
  active,
  selected,
  overlayOpen,
  homeView,
  onHomeView,
  Screen,
}: {
  route: Route;
  active: boolean;
  selected: boolean;
  overlayOpen: boolean;
  homeView: HomeView;
  onHomeView: (v: HomeView) => void;
  Screen: ComponentType<{ route: Route }>;
}) {
  if (route.name === "home") return <PhoneHome view={homeView} onView={onHomeView} active={active} />;
  if (route.name === "search" || route.name === "library") {
    return <Suspense fallback={null}>{route.name === "search" ? <PhoneSearch active={selected} overlayOpen={overlayOpen} /> : <PhoneMy />}</Suspense>;
  }
  if (route.name === "anime") return <AnimeTab Screen={Screen} route={route} />;
  return (
    <div className="ph-tab-page ph-other">
      <PageBar title={routeTitle(route, "My Polarity")} />
      <div className="page" data-active="true">
        <Screen route={route} />
      </div>
    </div>
  );
});

/** The bar's three places. My Polarity's glyph is the profile's picture, as My Netflix's is. */
const TabBar = memo(function TabBar({
  rootKey,
  at,
  z,
  hidden = false,
  hasOverlays,
  tab,
  onTop,
}: {
  rootKey: number;
  at: Route["name"];
  z: number;
  hidden?: boolean;
  hasOverlays: boolean;
  tab: (route: TabRoute) => void;
  onTop: (key: number) => void;
}) {
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const { animeEnabled } = usePrefs();
  const items: { id: "home" | "search" | "anime" | "library"; label: string; glyph: ReactNode }[] = [
    { id: "home", label: "Home", glyph: <IconHome size={26} /> },
    { id: "search", label: "Search", glyph: <IconSearch size={26} stroke={2} /> },
    ...(animeEnabled ? [{ id: "anime" as const, label: "Anime", glyph: <IconAnime size={26} /> }] : []),
    { id: "library", label: "My Polarity", glyph: <Avatar id={me?.avatar ?? "guest"} className="ph-bar-avatar" /> },
  ];
  const index = items.findIndex((i) => i.id === at);
  return (
    <nav className="ph-bar" style={{ zIndex: z, "--n": items.length, "--at": Math.max(0, index) } as CSSProperties} aria-label="Sections" aria-hidden={hidden || undefined} inert={hidden || undefined}>
      <span className="ph-bar-lens" data-hidden={index < 0 || undefined} aria-hidden />
      {items.map((it) => (
        <button
          key={it.id}
          type="button"
          className="ph-bar-item"
          aria-current={it.id === at ? "page" : undefined}
          onPointerDown={() => {
            if (it.id === "search") void PhoneSearch.preload().catch(() => {});
            else if (it.id === "library") void PhoneMy.preload().catch(() => {});
          }}
          onClick={() => {
            if (it.id !== at) return tab({ name: it.id });
            // The tab you're on: back to its page, or to the page's top.
            if (hasOverlays) return onTop(rootKey);
            document.querySelector<HTMLElement>(`.ph-tab[data-tab-key="${rootKey}"] :is(.ph-scroll, .scroll)`)?.scrollTo({ top: 0, behavior: "smooth" });
          }}
        >
          <span className="ph-bar-glyph">{it.glyph}</span>
          <span className="ph-bar-label">{it.label}</span>
        </button>
      ))}
    </nav>
  );
});

const PageBar = ({ title, onBack }: { title: string; onBack?: () => void }) => (
  <header className="ph-pagebar">
    {onBack && (
      <button type="button" className="ph-pagebar-back" aria-label="Back" onClick={onBack}>
        <IconBack size={26} stroke={2.2} />
      </button>
    )}
    <h1>{title}</h1>
  </header>
);

const PushedPage = memo(function PushedPage({
  entry,
  leaving,
  z,
  top,
  visible,
  onGone,
  onBack,
  Screen,
}: {
  entry: Entry;
  leaving: boolean;
  z: number;
  top: boolean;
  visible: boolean;
  onGone: () => void;
  onBack: () => void;
  Screen: ComponentType<{ route: Route }>;
}) {
  const el = useRef<HTMLElement>(null);
  const scrollRaf = useRef(0);
  const scrollSource = useRef<HTMLElement | null>(null);
  const lastScrolled = useRef(false);

  useEffect(() => () => cancelAnimationFrame(scrollRaf.current), []);
  usePushedPageMotion({ el, leaving, onGone, underShift: 30, skipClasses: ["ph-bar"] });

  const onScrollCapture = useCallback((e: UIEvent<HTMLElement>) => {
    if (!isVerticalScroller(e.target)) return;
    scrollSource.current = e.target;
    if (scrollRaf.current) return;
    scrollRaf.current = requestAnimationFrame(() => {
      scrollRaf.current = 0;
      const src = scrollSource.current;
      if (!src || !el.current) return;
      const scrolled = src.scrollTop > 44;
      if (scrolled === lastScrolled.current) return;
      lastScrolled.current = scrolled;
      el.current.toggleAttribute("data-scrolled", scrolled);
    });
  }, []);

  return (
    <section
      ref={el}
      className="page ph-pushed"
      style={{ zIndex: z }}
      data-active={visible || leaving}
      data-page-key={entry.key}
      inert={!top || leaving || undefined}
      // The page's own large title scrolled away: the bar takes its name (iOS's large titles).
      onScrollCapture={onScrollCapture}
    >
      {entry.route.name === "discover" ? (
        <ErrorBoundary where="section">
          <Suspense fallback={null}>
            <PhoneSection type={entry.route.type} catalog={entry.route.catalog} genre={entry.route.genre} addon={entry.route.addon} onBack={onBack} active={top && !leaving} />
          </Suspense>
        </ErrorBoundary>
      ) : (
        <>
          <PageBar title={routeTitle(entry.route, "My Polarity")} onBack={onBack} />
          <ErrorBoundary where={`page ${entry.route.name}`}>
            <Screen route={entry.route} />
          </ErrorBoundary>
        </>
      )}
    </section>
  );
});

const TAB_ORDER = ["home", "search", "anime", "library"];
const tabIndex = (r: Route) => {
  const i = TAB_ORDER.indexOf(r.name);
  return i < 0 ? TAB_ORDER.length : i;
};

function LazyNotificationsSheet() {
  const everOpened = useEverMounted(notifications.use());
  return everOpened ? (
    <Suspense fallback={null}>
      <NotificationsSheet />
    </Suspense>
  ) : null;
}

function Categories({ onPick }: { onPick: (genre: string, type?: "movie" | "series") => void }) {
  const scope = categories.use();
  if (!useEverMounted(scope !== null)) return null;
  const list = scope === "movie" || scope === "series" ? BROWSE_GENRES[scope] : ALL_GENRES;
  return (
    <Suspense fallback={null}>
      <ListOverlay
        open={scope !== null}
        label="Categories"
        options={list.map((g) => ({ id: g, label: g }))}
        onPick={(g) => (categories.set(null), onPick(String(g), scope === "movie" || scope === "series" ? scope : undefined))}
        onClose={() => categories.set(null)}
      />
    </Suspense>
  );
}

/**
 * The Anime tab: the app's Anime page under the same bar as the other tabs (its name, Downloads, the bell and
 * Settings), which takes its backing as the page scrolls under it.
 */
const AnimeTab = memo(function AnimeTab({ Screen, route }: { Screen: ComponentType<{ route: Route }>; route: Route }) {
  const page = useRef<HTMLDivElement>(null);
  // The Anime page scrolls inside itself, mounted later (a lazy chunk): its vertical scroll is read as it bubbles up.
  const none = useRef<HTMLElement>(null);
  const writerRef = useRef<CollapseWriter | null>(null);
  const scrollRaf = useRef(0);
  const scrollSource = useRef<HTMLElement | null>(null);
  const lastC = useRef(-1);

  useEffect(() => {
    const head = page.current?.querySelector<HTMLElement>(":scope > .ph-head");
    writerRef.current = head ? createCollapseWriter(head) : null;
    writerRef.current?.(0);
    lastC.current = 0;
    return () => {
      cancelAnimationFrame(scrollRaf.current);
      writerRef.current = null;
    };
  }, []);

  const onScrollCapture = useCallback((e: UIEvent<HTMLDivElement>) => {
    if (!isVerticalScroller(e.target)) return;
    scrollSource.current = e.target;
    if (scrollRaf.current) return;
    scrollRaf.current = requestAnimationFrame(() => {
      scrollRaf.current = 0;
      const src = scrollSource.current;
      const write = writerRef.current;
      if (!src || !write) return;
      const c = Math.min(1, Math.max(0, src.scrollTop / 56));
      if (c === lastC.current) return;
      lastC.current = c;
      write(c);
    });
  }, []);

  return (
    <div className="ph-tab-page ph-anime" ref={page} onScrollCapture={onScrollCapture}>
      <TabHeader scroller={none}>
        <h1 className="ph-head-name">Anime</h1>
      </TabHeader>
      <div className="page" data-active="true">
        <Screen route={route} />
      </div>
    </div>
  );
});
