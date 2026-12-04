import { memo, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType } from "react";
import { usePlayerLayer } from "../components/PlayerLayer";
import {
  ShellNativeSwipe,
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
import { keys, queryClient, useSettings } from "../lib/net";
import { rootTab, useRouter, type Entry, type Route } from "../lib/router";
import { getPrefs } from "../lib/settings";
import { canPreloadChunks, lazyNamed, watchInputModality, whenIdle } from "../lib/ui";
import { IconBack } from "../phone/icons";
import { reduced } from "../phone/motion";
import { watchOrigins } from "../phone/origin";
import { BarActions, TabBar, TopBar } from "./Bar";
import "./desk.css";
import { DeskHome, type HomeView } from "./DeskHome";
import { focusNavSearch, NavBar, useChrome, type Chrome } from "./Nav";
import { Profiles } from "./Profiles";

const DeskAnime = lazyNamed(() => import("./DeskAnime"), "DeskAnime");
const DeskAnimeBrowse = lazyNamed(() => import("./DeskAnimeSection"), "DeskAnimeBrowse");
const DeskAnimeSchedule = lazyNamed(() => import("./DeskAnimeSection"), "DeskAnimeSchedule");
const DeskDownloads = lazyNamed(() => import("./DeskDownloads"), "DeskDownloads");
const DeskMy = lazyNamed(() => import("./DeskMy"), "DeskMy");
const DeskSearch = lazyNamed(() => import("./DeskSearch"), "DeskSearch");
const DeskSection = lazyNamed(() => import("./DeskSection"), "DeskSection");
const TitleDialog = lazyNamed(() => import("./TitleDialog"), "TitleDialog");

export function DeskApp({ Screen, Settings }: { Screen: ComponentType<{ route: Route }>; Settings: ComponentType }) {
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const { runs, shown, origins, finish } = useOverlayRuns(pages, root, "dialog");
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });
  const chrome = useChrome();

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

  const keyedTab = useRef(false);
  useShellKeydown({
    playing: !!playing,
    back,
    escapeSkip: (t) => !!t?.closest(".dk-dlg-frame, [data-slot='dialog-content'], [data-slot='popover-content']"),
    onSearch: () => {
      if (chrome === "nav") focusNavSearch();
      else if (rootTab(stack).name !== "search") ((keyedTab.current = true), tab({ name: "search" }));
      else document.querySelector<HTMLInputElement>(".dk-search .dk-field input")?.focus();
    },
  });
  useShellSystemBack({ playing: !!playing, stack, tab });

  const tabs = useKeptTabs(kept, root);
  const stage = useRef<HTMLDivElement>(null);
  const navRef = useRef<HTMLElement | null>(null);
  const navState = useRef({ c: "", scrolled: false });
  const navRaf = useRef(0);
  const navTarget = useRef<HTMLElement | null>(null);
  const syncNavScroll = (top: number) => {
    let nav = navRef.current;
    if (!nav || !nav.isConnected) nav = navRef.current = document.querySelector<HTMLElement>(".dk-nav");
    if (!nav) return;
    const c = Math.min(1, Math.max(0, top / 48)).toFixed(3);
    const scrolled = top > 8;
    if (navState.current.c !== c) nav.style.setProperty("--c", (navState.current.c = c));
    if (navState.current.scrolled !== scrolled) {
      navState.current.scrolled = scrolled;
      if (scrolled) nav.dataset.scrolled = "true";
      else delete nav.dataset.scrolled;
    }
  };
  useEffect(() => () => cancelAnimationFrame(navRaf.current), []);

  const fadeFrom = useRef(root);
  useLayoutEffect(() => {
    stage.current?.getAnimations().forEach((a) => (a.id === "under" || a.id === "recede") && a.cancel());
    if (!document.querySelector(".dk-layer:not([data-leaving])")) stage.current?.removeAttribute("data-recede");
    if (chrome === "nav") syncNavScroll(stage.current?.querySelector<HTMLElement>(`.dk-tab-page[data-tab-key="${root.key}"] .dk-scroll`)?.scrollTop ?? 0);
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
  }, [root, chrome]);

  const hasPushed = runs.some((r) => r.kind === "page");
  useLayoutEffect(() => {
    if (chrome !== "nav") return;
    const scroller = hasPushed
      ? document.querySelector<HTMLElement>(".dk-pushed[data-active='true'] .dk-scroll")
      : stage.current?.querySelector<HTMLElement>(`.dk-tab-page[data-tab-key="${root.key}"] .dk-scroll`);
    syncNavScroll(scroller?.scrollTop ?? 0);
  }, [chrome, root.key, hasPushed]);

  const firstDialog = shown.findIndex((r) => (r.kind === "dialog" || r.entries[0]?.route.name === "person") && !r.leaving);
  const barZ = firstDialog >= 0 ? 19 + firstDialog * 2 : 500;

  return (
    <div className="dk app" {...shellCardAttrs(settings)} data-player-leaving={playerLeaving} data-playing={!!playing || undefined}>
      <div
        className="dk-main"
        inert={!!playing || undefined}
        onPointerDownCapture={(e) => {
          if (!(e.target as Element | null)?.closest?.("[data-origin]")) return;
          void TitleDialog.preload().catch(() => {});
          void import("./TitleView").then((m) => m.preloadAnimeTitleView()).catch(() => {});
          preloadSourcesOverlay();
        }}
        onScrollCapture={(e) => {
          if (chrome !== "nav") return;
          const t = e.target as HTMLElement;
          if ((!t.classList?.contains("dk-scroll") && !t.classList?.contains("scroll")) || !t.closest?.(".dk-tab-page[data-active='true'], .dk-pushed[data-active='true']:not(.dk-overlay)")) return;
          navTarget.current = t;
          if (!navRaf.current) {
            navRaf.current = requestAnimationFrame(() => ((navRaf.current = 0), navTarget.current && syncNavScroll(navTarget.current.scrollTop)));
          }
        }}
      >
        <div className="dk-stage" ref={stage}>
          {tabs.map((e) => (
            <section key={e.key} className="dk-tab-page" data-tab-key={e.key} data-active={e === root && !runs.length && !playing} data-shown={e === root} inert={e !== root || runs.length > 0 || undefined}>
              <ErrorBoundary where={`tab ${e.route.name}`}>
                <TabPage route={e.route} active={e === root && !runs.length && !playing} homeView={homeView} onHomeView={setHomeView} Screen={Screen} chrome={chrome} />
              </ErrorBoundary>
            </section>
          ))}
        </div>
        {chrome === "nav" ? (
          <NavBar root={root} pages={pages} homeView={homeView} onHomeView={setHomeView} z={barZ} />
        ) : (
          <div className="dk-tabs-layer" style={{ zIndex: barZ }}><TabBar root={root} hidden={!!playing} onTop={backTo} /></div>
        )}
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          const close = () => {
            const at = stack.findIndex((e) => e.key === r.key);
            if (at > 0) backTo(stack[at - 1].key);
          };
          if (r.kind === "dialog") {
            return (
              <ErrorBoundary key={r.key} where="title dialog" action={{ label: "Close", onClick: close }}>
                <Suspense fallback={null}>
                  <TitleDialog entries={r.entries} leaving={!!r.leaving} suspended={!!playing} origin={origins.current.get(r.key)} z={z} onGone={() => finish(r.key)} onClose={close} onBack={back} />
                </Suspense>
              </ErrorBoundary>
            );
          }
          const above = shown[i + 1];
          const seenThrough = !!above && (above.kind === "dialog" || above.entries[0]?.route.name === "person");
          return <PushedPage key={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === shown.length - 1} seenThrough={seenThrough} onGone={() => finish(r.key)} onBack={back} Screen={Screen} chrome={chrome} />;
        })}
      </div>
      <ShellNativeSwipe active={!!playing || stack.length > 1} />
      <div className="sheet-host" />
      <Profiles />
      <ShellToasts playing={!!playing} controllerHud />
      <ShellOverlays playing={!!playing} player={player} playerLeaving={playerLeaving} settings={<Settings />} />
    </div>
  );
}

const TabPage = memo(function TabPage({ route, active, homeView, onHomeView, Screen, chrome }: { route: Route; active: boolean; homeView: HomeView; onHomeView: (v: HomeView) => void; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  if (route.name === "home") return <DeskHome view={homeView} onView={onHomeView} chrome={chrome} />;
  if (route.name === "anime" || route.name === "search" || route.name === "library") {
    return <Suspense fallback={null}>{route.name === "anime" ? <DeskAnime chrome={chrome} /> : route.name === "search" ? <DeskSearch active={active} chrome={chrome} /> : <DeskMy chrome={chrome} />}</Suspense>;
  }
  return <ScreenTab route={route} Screen={Screen} chrome={chrome} />;
});

function ScreenTab({ route, Screen, chrome }: { route: Route; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  const page = useRef<HTMLDivElement>(null);
  const none = useRef<HTMLElement>(null);
  return (
    <div
      className="dk-page dk-screen-tab"
      ref={page}
      onScrollCapture={(e) => page.current?.querySelector<HTMLElement>(":scope > .dk-bar")?.style.setProperty("--c", Math.min(1, Math.max(0, (e.target as HTMLElement).scrollTop / 48)).toFixed(3))}
    >
      {chrome === "tabs" && <TopBar title={routeTitle(route)} scroller={none} />}
      <div className="page" data-active="true"><Screen route={route} /></div>
    </div>
  );
}

function PushedPage({ entry, leaving, z, top, seenThrough, onGone, onBack, Screen, chrome }: { entry: Entry; leaving: boolean; z: number; top: boolean; seenThrough: boolean; onGone: () => void; onBack: () => void; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  const el = useRef<HTMLElement>(null);
  const r = entry.route;
  const overlay = r.name === "person";
  usePushedPageMotion({ el, leaving, onGone, underShift: 12, skipClasses: ["dk-tabs-layer", "dk-nav"], overlay, navChrome: chrome === "nav", dimUnder: true });
  const ownHead = chrome === "nav" && (r.name === "playlist" || (r.name === "library-collection" && r.view !== "downloads"));
  const underNav = chrome === "nav" && (r.name === "discover" || r.name === "anime-browse" || r.name === "anime-schedule");

  const lazy = (where: string, node: React.ReactNode) => (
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
      onScrollCapture={overlay ? (e) => el.current?.toggleAttribute("data-scrolled", (e.target as HTMLElement).scrollTop > 160) : undefined}
    >
      <div className="dk-pushed-body">
        {r.name === "discover"
          ? lazy("section", <DeskSection type={r.type} catalog={r.catalog} genre={r.genre} addon={r.addon} onBack={onBack} chrome={chrome} />)
          : r.name === "anime-browse"
            ? lazy("anime section", <DeskAnimeBrowse title={r.title} from={{ genre: r.genre, tag: r.tag, year: r.year, season: r.season, format: r.format, sort: r.sort }} onBack={onBack} chrome={chrome} />)
            : r.name === "anime-schedule"
              ? lazy("anime schedule", <DeskAnimeSchedule onBack={onBack} chrome={chrome} />)
              : r.name === "library-collection" && r.view === "downloads"
                ? lazy("downloads", <DeskDownloads onBack={onBack} chrome={chrome} />)
                : (
                  <>
                    {!ownHead && (
                      <header className="dk-bar dk-pagebar" data-tauri-drag-region>
                        <div className="dk-bar-lead" data-tauri-drag-region>
                          <Tip content="Back" shortcut="Esc" side="bottom">
                            <button type="button" className="dk-round dk-back" aria-label="Back" onClick={onBack}><IconBack size={22} stroke={2.2} /></button>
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
}
