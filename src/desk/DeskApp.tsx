import { memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType, type ReactNode } from "react";
import { usePlayerLayer } from "../components/PlayerLayer";
import {
  ShellOverlays,
  ShellToasts,
  routeTitle,
  shellCardAttrs,
  useKeptTabs,
  useOverlayRuns,
  usePushedPageMotion,
  useShellKeydown,
  useShellSystemBack,
} from "../components/shared/shell";
import { preloadSourcesOverlay } from "../components/title/SourcePicker";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { Tip } from "../components/ui/Tooltip";
import { animeLinks } from "../lib/anime";
import { clearEpisodeBatchUndo } from "../lib/anime/bingePlan";
import { useT } from "../lib/i18n";
import { clearDismissedContinue } from "../lib/library/continuePrefs";
import { keys, queryClient, useSettings } from "../lib/net";
import { rootTab, useRouter, type Entry, type Route } from "../lib/router";
import { actionFor, getPrefs, isSettingsOpen } from "../lib/settings";
import { canPreloadChunks, dismissDepth, lazyNamed, watchInputModality, whenIdle } from "../lib/ui";
import { IconBack } from "../phone/icons";
import { reduced } from "../phone/motion";
import { watchOrigins } from "../phone/origin";
import { closePickForMe, isPickForMeOpen } from "../lib/library/picker";
import { APP_SHORTCUTS_EVENT, openAppShortcuts } from "../lib/commands/palette";
import { ShortcutsHud } from "../components/player/ShortcutsHud";
import { PickForMeDialog } from "./PickForMeDialog";
import { BarActions, TabBar, TopBar } from "./Bar";
import { CommandPalette } from "./CommandPalette";
import { ContinueUndoToast } from "./ContinueUndoToast";
import "./desk.css";
import { DeskHome, type HomeView } from "./DeskHome";
import { EpisodeBatchUndoToast } from "./EpisodeBatchUndoToast";
import { focusNavSearch, NavBar, useChrome, type Chrome } from "./Nav";
import { Profiles } from "./Profiles";
import { closeWatchStats, isWatchStatsOpen } from "./WatchStatsSheet";

const DeskAnime = lazyNamed(() => import("./DeskAnime"), "DeskAnime");
const DeskAnimeBrowse = lazyNamed(() => import("./DeskAnimeSection"), "DeskAnimeBrowse");
const DeskAnimeSchedule = lazyNamed(() => import("./DeskAnimeSection"), "DeskAnimeSchedule");
const DeskDownloads = lazyNamed(() => import("./DeskDownloads"), "DeskDownloads");
const DeskMy = lazyNamed(() => import("./DeskMy"), "DeskMy");
const DeskSearch = lazyNamed(() => import("./DeskSearch"), "DeskSearch");
const DeskSection = lazyNamed(() => import("./DeskSection"), "DeskSection");
const TitleDialog = lazyNamed(() => import("./TitleDialog"), "TitleDialog");

let dialogWarmed = false;
const UNUSED_HOME_VIEW: HomeView = { kind: "all" };
const NOOP_HOME_VIEW = () => {};

export { openAppShortcuts };

export function DeskApp({ Screen, Settings }: { Screen: ComponentType<{ route: Route }>; Settings: ComponentType }) {
  const t = useT();
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const { runs, shown, origins, finish } = useOverlayRuns(pages, root, "dialog");
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });
  const [paletteOpen, setPaletteOpen] = useState(false);
  const paletteOpenRef = useRef(false);
  paletteOpenRef.current = paletteOpen;
  const closePalette = useCallback(() => setPaletteOpen(false), []);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const shortcutsOpenRef = useRef(false);
  shortcutsOpenRef.current = shortcutsOpen;
  const openShortcuts = useCallback(() => {
    if (playing || isSettingsOpen()) return;
    closeWatchStats();
    closePickForMe();
    setShortcutsOpen(true);
  }, [playing]);
  const closeShortcuts = useCallback(() => setShortcutsOpen(false), []);
  const chrome = useChrome();

  useEffect(() => () => {
    clearEpisodeBatchUndo();
    clearDismissedContinue();
  }, []);

  useEffect(() => {
    if (playing) {
      setPaletteOpen(false);
      setShortcutsOpen(false);
      closePickForMe();
      closeWatchStats();
    }
  }, [playing]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (playing || isSettingsOpen() || e.defaultPrevented) return;
      if (actionFor(e, "app") === "commandPalette") {
        e.preventDefault();
        const nextOpen = !paletteOpenRef.current;
        if (nextOpen) {
          setShortcutsOpen(false);
          closePickForMe();
          closeWatchStats();
        }
        setPaletteOpen(nextOpen);
        return;
      }
      if (e.key === "?" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.repeat && !e.isComposing) {
        if (paletteOpenRef.current || shortcutsOpenRef.current || isPickForMeOpen() || isWatchStatsOpen() || dismissDepth() > 0) return;
        const target = e.target as HTMLElement | null;
        const tag = target?.tagName;
        if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target?.isContentEditable) return;
        e.preventDefault();
        setShortcutsOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [playing]);

  useEffect(() => {
    const onOpenShortcuts = () => {
      if (playing || isSettingsOpen()) return;
      setPaletteOpen(false);
      closeWatchStats();
      closePickForMe();
      setShortcutsOpen(true);
    };
    window.addEventListener(APP_SHORTCUTS_EVENT, onOpenShortcuts);
    return () => window.removeEventListener(APP_SHORTCUTS_EVENT, onOpenShortcuts);
  }, [playing]);

  useLayoutEffect(() => {
    const html = document.documentElement;
    html.dataset.deskUi = "";
    html.dataset.deskChrome = chrome;
    return () => (delete html.dataset.deskUi, delete html.dataset.deskChrome, undefined);
  }, [chrome]);
  useEffect(() => watchOrigins(), []);
  useEffect(watchInputModality, []);
  useEffect(() => {
    if (getPrefs().animeEnabled) void queryClient.prefetchQuery({ queryKey: keys.animeLinks, queryFn: animeLinks, staleTime: Infinity });
    if (!canPreloadChunks()) return;
    return whenIdle(() => {
      void TitleDialog.preload().then(() => import("./TitleView").then((m) => m.preloadAnimeTitleView())).catch(() => {});
      preloadSourcesOverlay();
      [DeskSearch, DeskMy, DeskSection, ...(getPrefs().animeEnabled ? [DeskAnime, DeskAnimeBrowse] : [])].forEach((m) => void m.preload().catch(() => {}));
    }, 1500);
  }, []);

  const stackRef = useRef(stack);
  stackRef.current = stack;
  const runsRef = useRef(runs);
  runsRef.current = runs;
  const closeRun = useCallback(
    (key: number) => {
      const run = runsRef.current.find((r) => r.key === key);
      const firstKey = run?.entries[0]?.key ?? key;
      const s = stackRef.current;
      const at = s.findIndex((e) => e.key === firstKey);
      if (at > 0) backTo(s[at - 1].key);
    },
    [backTo],
  );

  const firstDialog = shown.findIndex((r) => (r.kind === "dialog" || r.entries[0]?.route.name === "person") && !r.leaving);
  const hasOverlayRef = useRef(false);
  hasOverlayRef.current = firstDialog >= 0;

  const keyedTab = useRef(false);
  const openSearch = useCallback(() => {
    if (chrome === "nav") focusNavSearch();
    else if (rootTab(stackRef.current).name !== "search") ((keyedTab.current = true), tab({ name: "search" }));
    else document.querySelector<HTMLInputElement>(".dk-search .dk-field input")?.focus();
  }, [chrome, tab]);
  useShellKeydown({
    playing: !!playing,
    back,
    escapeSkip: (t) => !!t?.closest(".dk-dlg-frame, .dk-cmd-panel, .shud-dialog, [data-slot='dialog-content'], [data-slot='popover-content']"),
    onSearch: () => {
      if (
        !paletteOpenRef.current &&
        !shortcutsOpenRef.current &&
        !isPickForMeOpen() &&
        !isWatchStatsOpen() &&
        dismissDepth() === 0 &&
        !hasOverlayRef.current
      ) {
        openSearch();
      }
    },
  });
  useShellSystemBack({ playing: !!playing, stack, tab });

  const tabs = useKeptTabs(kept, root);
  const stage = useRef<HTMLDivElement>(null);
  const navBlurRef = useRef<HTMLElement | null>(null);
  const navState = useRef({ c: "", scrolled: false });
  const navRaf = useRef(0);
  const navTarget = useRef<HTMLElement | null>(null);
  const tabScrollTops = useRef(new Map<number, number>());
  const syncNavScroll = (top: number) => {
    let blur = navBlurRef.current;
    if (!blur || !blur.isConnected) blur = navBlurRef.current = document.querySelector<HTMLElement>(".dk-nav-blur");
    if (!blur) return;
    const c = Math.min(1, Math.max(0, top / 48)).toFixed(3);
    const scrolled = top > 8;
    if (navState.current.c !== c) {
      navState.current.c = c;
      blur.style.setProperty("--c", c);
    }
    if (navState.current.scrolled !== scrolled) {
      navState.current.scrolled = scrolled;
      if (scrolled) blur.dataset.scrolled = "true";
      else delete blur.dataset.scrolled;
    }
  };
  useEffect(() => () => cancelAnimationFrame(navRaf.current), []);

  const fadeFrom = useRef(root);
  const hasPushed = runs.some((r) => r.kind === "page");
  useLayoutEffect(() => {
    stage.current?.getAnimations().forEach((a) => (a.id === "under" || a.id === "recede") && a.cancel());
    if (!document.querySelector(".dk-layer:not([data-leaving])")) stage.current?.removeAttribute("data-recede");
    if (chrome === "nav") {
      if (hasPushed) {
        if (!navRaf.current) {
          navRaf.current = requestAnimationFrame(() => {
            navRaf.current = 0;
            const scroller = document.querySelector<HTMLElement>(".dk-pushed[data-active='true'] .dk-scroll");
            syncNavScroll(scroller?.scrollTop ?? 0);
          });
        }
      } else {
        syncNavScroll(tabScrollTops.current.get(root.key) ?? 0);
      }
    }
    if (fadeFrom.current.key === root.key) return;
    const from = fadeFrom.current;
    fadeFrom.current = root;
    const el = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${root.key}"]`);
    const old = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${from.key}"]`);
    const keyed = keyedTab.current;
    keyedTab.current = false;
    if (!el || keyed || reduced()) return;
    old?.setAttribute("data-fading", "");
    void el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "cubic-bezier(0.23, 1, 0.32, 1)" }).finished.finally(() => old?.removeAttribute("data-fading"));
  }, [root, chrome, hasPushed]);

  const barZ = firstDialog >= 0 ? 19 + firstDialog * 2 : 500;

  return (
    <div className="dk app" {...shellCardAttrs(settings)} data-player-leaving={playerLeaving} data-playing={!!playing || undefined}>
      <div
        className="dk-main"
        inert={!!playing || undefined}
        onPointerDownCapture={(e) => {
          if (dialogWarmed) return;
          if (!(e.target as Element | null)?.closest?.("[data-origin]")) return;
          dialogWarmed = true;
          void TitleDialog.preload().catch(() => {});
          void import("./TitleView").then((m) => m.preloadAnimeTitleView()).catch(() => {});
          preloadSourcesOverlay();
        }}
        onScrollCapture={(e) => {
          if (chrome !== "nav") return;
          const t = e.target as HTMLElement;
          if (!t.classList?.contains("dk-scroll") && !t.classList?.contains("scroll")) return;
          const host = t.closest?.<HTMLElement>(".dk-tab-page[data-active='true'], .dk-pushed[data-active='true']:not(.dk-overlay)");
          if (!host) return;
          navTarget.current = t;
          if (!navRaf.current) {
            navRaf.current = requestAnimationFrame(() => {
              navRaf.current = 0;
              const cur = navTarget.current;
              if (!cur) return;
              const top = cur.scrollTop;
              const tabKey = cur.closest<HTMLElement>(".dk-tab-page[data-tab-key]")?.dataset.tabKey;
              if (tabKey) tabScrollTops.current.set(Number(tabKey), top);
              syncNavScroll(top);
            });
          }
        }}
      >
        <div className="dk-stage" ref={stage}>
          {tabs.map((e) => {
            const isHome = e.route.name === "home";
            const isSearch = e.route.name === "search";
            const isActive = e === root && !runs.length && !playing;
            return (
              <section key={e.key} className="dk-tab-page" data-tab-key={e.key} data-active={isActive} data-shown={e === root} inert={e !== root || runs.length > 0 || undefined}>
                <ErrorBoundary where={`tab ${e.route.name}`}>
                  <TabPage
                    route={e.route}
                    active={isSearch || e.route.name === "library" ? isActive : false}
                    homeView={isHome ? homeView : UNUSED_HOME_VIEW}
                    onHomeView={isHome ? setHomeView : NOOP_HOME_VIEW}
                    Screen={Screen}
                    chrome={chrome}
                  />
                </ErrorBoundary>
              </section>
            );
          })}
        </div>
        {chrome === "nav" ? (
          <NavBar root={root} pages={pages} homeView={homeView} onHomeView={setHomeView} z={barZ} inert={firstDialog >= 0} />
        ) : (
          <div className="dk-tabs-layer" style={{ zIndex: barZ }} inert={firstDialog >= 0 || undefined}><TabBar root={root} hidden={!!playing} onTop={backTo} /></div>
        )}
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          if (r.kind === "dialog") {
            return (
              <ErrorBoundary key={r.key} where="title dialog" action={{ label: t("common.close"), onClick: () => closeRun(r.key) }}>
                <Suspense fallback={null}>
                  <TitleDialog
                    entries={r.entries}
                    leaving={!!r.leaving}
                    suspended={!!playing}
                    origin={origins.current.get(r.key)}
                    z={z}
                    onGone={() => finish(r.key)}
                    onClose={() => closeRun(r.key)}
                    onBack={back}
                  />
                </Suspense>
              </ErrorBoundary>
            );
          }
          const above = shown[i + 1];
          const seenThrough = !!above && (above.kind === "dialog" || above.entries[0]?.route.name === "person");
          return <PushedPage key={r.key} runKey={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === shown.length - 1} seenThrough={seenThrough} onFinish={finish} onBack={back} Screen={Screen} chrome={chrome} />;
        })}
      </div>
      <div className="sheet-host" />
      <Profiles />
      <PickForMeDialog />
      <ShortcutsHud open={shortcutsOpen && !playing} onClose={closeShortcuts} />
      <CommandPalette open={paletteOpen && !playing} onClose={closePalette} onHomeView={setHomeView} onSearch={openSearch} onShortcuts={openShortcuts} />
      <ContinueUndoToast primary />
      <EpisodeBatchUndoToast primary />
      <ShellToasts playing={!!playing} controllerHud />
      <ShellOverlays playing={!!playing} player={player} playerLeaving={playerLeaving} settings={<Settings />} />
    </div>
  );
}

const TabPage = memo(function TabPage({ route, active, homeView, onHomeView, Screen, chrome }: { route: Route; active: boolean; homeView: HomeView; onHomeView: (v: HomeView) => void; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  if (route.name === "home") return <DeskHome view={homeView} onView={onHomeView} chrome={chrome} />;
  if (route.name === "anime" || route.name === "search" || route.name === "library") {
    return <Suspense fallback={null}>{route.name === "anime" ? <DeskAnime chrome={chrome} /> : route.name === "search" ? <DeskSearch active={active} chrome={chrome} /> : <DeskMy active={active} chrome={chrome} />}</Suspense>;
  }
  return <ScreenTab route={route} Screen={Screen} chrome={chrome} />;
});

function ScreenTab({ route, Screen, chrome }: { route: Route; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  useT();
  const page = useRef<HTMLDivElement>(null);
  const none = useRef<HTMLElement>(null);
  const barRef = useRef<HTMLElement | null>(null);
  const raf = useRef(0);
  const scrollTarget = useRef<HTMLElement | null>(null);
  const lastC = useRef("");
  useEffect(() => () => cancelAnimationFrame(raf.current), []);
  return (
    <div
      className="dk-page dk-screen-tab"
      ref={page}
      onScrollCapture={(e) => {
        if (chrome !== "tabs") return;
        scrollTarget.current = e.target as HTMLElement;
        if (!raf.current) {
          raf.current = requestAnimationFrame(() => {
            raf.current = 0;
            const target = scrollTarget.current;
            if (!target) return;
            const c = Math.min(1, Math.max(0, target.scrollTop / 48)).toFixed(3);
            if (c === lastC.current) return;
            lastC.current = c;
            let bar = barRef.current;
            if (!bar || !bar.isConnected) bar = barRef.current = page.current?.querySelector<HTMLElement>(":scope > .dk-bar") ?? null;
            bar?.style.setProperty("--c", c);
          });
        }
      }}
    >
      {chrome === "tabs" && <TopBar title={routeTitle(route)} scroller={none} />}
      <div className="page" data-active="true"><Screen route={route} /></div>
    </div>
  );
}

const PushedPage = memo(function PushedPage({
  runKey,
  entry,
  leaving,
  z,
  top,
  seenThrough,
  onFinish,
  onBack,
  Screen,
  chrome,
}: {
  runKey: number;
  entry: Entry;
  leaving: boolean;
  z: number;
  top: boolean;
  seenThrough: boolean;
  onFinish: (key: number) => void;
  onBack: () => void;
  Screen: ComponentType<{ route: Route }>;
  chrome: Chrome;
}) {
  const t = useT();
  const el = useRef<HTMLElement>(null);
  const scrollRaf = useRef(0);
  const scrollEl = useRef<HTMLElement | null>(null);
  const personScrolled = useRef(false);
  useEffect(() => () => cancelAnimationFrame(scrollRaf.current), []);
  const onGone = useCallback(() => onFinish(runKey), [onFinish, runKey]);
  const r = entry.route;
  const overlay = r.name === "person";
  usePushedPageMotion({ el, leaving, onGone, underShift: 12, skipClasses: ["dk-tabs-layer", "dk-nav"], overlay, navChrome: chrome === "nav", dimUnder: true });
  const ownHead = chrome === "nav" && (r.name === "playlist" || (r.name === "library-collection" && r.view !== "downloads"));
  const underNav = chrome === "nav" && (r.name === "discover" || r.name === "anime-browse" || r.name === "anime-schedule");

  const lazy = (where: string, node: ReactNode) => (
    <ErrorBoundary where={where}><Suspense fallback={null}>{node}</Suspense></ErrorBoundary>
  );

  return (
    <section
      ref={el}
      className={overlay ? "page dk-pushed dk-overlay scheme-dark" : "page dk-pushed"}
      style={{ zIndex: z }}
      data-active={top && !leaving}
      data-seen-through={seenThrough || undefined}
      data-page-key={entry.key}
      data-own-head={ownHead || undefined}
      data-under-nav={underNav || undefined}
      data-route={r.name}
      inert={!top || leaving || undefined}
      onScrollCapture={
        overlay
          ? (e) => {
              scrollEl.current = e.target as HTMLElement;
              if (!scrollRaf.current) {
                scrollRaf.current = requestAnimationFrame(() => {
                  scrollRaf.current = 0;
                  const next = (scrollEl.current?.scrollTop ?? 0) > 160;
                  if (next === personScrolled.current) return;
                  personScrolled.current = next;
                  el.current?.toggleAttribute("data-scrolled", next);
                });
              }
            }
          : undefined
      }
    >
      <div className="dk-pushed-body">
        {r.name === "discover"
          ? lazy("section", <DeskSection type={r.type} catalog={r.catalog} genre={r.genre} addon={r.addon} onBack={onBack} chrome={chrome} />)
          : r.name === "anime-browse"
            ? lazy(
                "anime section",
                <DeskAnimeBrowse
                  title={r.title}
                  from={{
                    ...(r.genre !== undefined && { genre: r.genre }),
                    ...(r.tag !== undefined && { tag: r.tag }),
                    ...(r.year !== undefined && { year: r.year }),
                    ...(r.season !== undefined && { season: r.season }),
                    ...(r.format !== undefined && { format: r.format }),
                    ...(r.sort !== undefined && { sort: r.sort }),
                  }}
                  onBack={onBack}
                  chrome={chrome}
                />,
              )
            : r.name === "anime-schedule"
              ? lazy("anime schedule", <DeskAnimeSchedule onBack={onBack} chrome={chrome} />)
              : r.name === "library-collection" && r.view === "downloads"
                ? lazy("downloads", <DeskDownloads onBack={onBack} chrome={chrome} />)
                : (
                  <>
                    {!ownHead && (
                      <header className="dk-bar dk-pagebar" data-tauri-drag-region>
                        <div className="dk-bar-lead" data-tauri-drag-region>
                          <Tip content={t("nav.back")} shortcut="Esc" side="bottom">
                            <button type="button" className="dk-round dk-back" aria-label={t("nav.back")} onClick={onBack}><IconBack size={22} stroke={2.2} /></button>
                          </Tip>
                          <h1 className="dk-bar-title">{routeTitle(r)}</h1>
                        </div>
                        {chrome === "tabs" && <BarActions />}
                      </header>
                    )}
                    <ErrorBoundary where={`page ${r.name}`}><Screen route={r} /></ErrorBoundary>
                  </>
                )}
      </div>
    </section>
  );
});
