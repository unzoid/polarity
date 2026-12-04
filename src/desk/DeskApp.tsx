import { memo, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentType } from "react";
import { AccountFullToast } from "../components/AccountFullToast";
import { ControllerHud } from "../components/ControllerHud";
import { CardMenuHost } from "../components/CardMenu";
import { useNativeSwipe } from "../components/NativeBack";
import { OpenFilesHost } from "../components/OpenFiles";
import { PlayerLayer, usePlayerLayer } from "../components/PlayerLayer";
import { HiddenTitleToast } from "../components/HiddenTitleToast";
import { LockedKeysToast } from "../components/LockedKeysToast";
import { SecretsSyncToast } from "../components/SecretsSyncToast";
import { StoreProblemToast } from "../components/StoreProblemToast";
import { TrailerHost } from "../components/Trailer";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { Tip } from "../components/ui/Tooltip";
import { UpdateToast, WhatsNewSheet } from "../components/Updates";
import { SeriesPickToast } from "../components/anime/SeriesPickToast";
import { animeLinks } from "../lib/anime";
import { keys, queryClient, useSettings } from "../lib/net";
import { leaveApp, systemBack } from "../lib/platform";
import { rootTab, useRouter, type Entry, type Route } from "../lib/router";
import { actionFor, getPrefs, isSettingsOpen } from "../lib/settings";
import { canPreloadChunks, dismissDepth, lazyNamed, onDismissDepth, pressEscape, systemBackAction, useSystemBack, watchInputModality, whenIdle } from "../lib/ui";
import { IconBack } from "../phone/icons";
import { OPEN_MS, OPEN_OMEGA, reduced, samples } from "../phone/motion";
import { takeOrigin, watchOrigins, type Origin } from "../phone/origin";
import { preloadSourcesOverlay } from "../components/title/SourcePicker";
import { BarActions, TabBar, TopBar } from "./Bar";
import { DeskHome, type HomeView } from "./DeskHome";
import { focusNavSearch, NavBar, useChrome, type Chrome } from "./Nav";
import { Profiles } from "./Profiles";
import "./desk.css";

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

type Run = { key: number; kind: "dialog"; entries: Entry[] } | { key: number; kind: "page"; entries: [Entry] };
type Shown = Run & { leaving?: boolean };

const isTitle = (e: Entry) => e.route.name === "detail" || e.route.name === "anime-detail";

/** The pages over a tab's own page: titles one after another share a dialog; anything else is a page of its own. */
function runsOf(overlays: Entry[]): Run[] {
  const runs: Run[] = [];
  for (const e of overlays) {
    const last = runs[runs.length - 1];
    if (isTitle(e) && last?.kind === "dialog") last.entries.push(e);
    else runs.push(isTitle(e) ? { key: e.key, kind: "dialog", entries: [e] } : { key: e.key, kind: "page", entries: [e] });
  }
  return runs;
}

/**
 * The app on a computer or tablet, built as Netflix's iPad app: Home, (Anime), Search and My Polarity behind a
 * floating bar, each keeping its page; a title opening as a dialog out of the poster clicked (titles opened from it
 * stacking in the same dialog); any other page pushed in from the side. The pushed pages (a person, Downloads…) are
 * the app's own screens (`Screen`).
 */
export function DeskApp({ Screen, Settings }: { Screen: ComponentType<{ route: Route }>; Settings: ComponentType }) {
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const runs = useMemo(() => runsOf(pages.slice(1)), [pages]);
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });
  const chrome = useChrome();

  useLayoutEffect(() => {
    const html = document.documentElement;
    html.dataset.deskUi = "";
    html.dataset.deskChrome = chrome;
    return () => {
      delete html.dataset.deskUi;
      delete html.dataset.deskChrome;
    };
  }, [chrome]);
  useEffect(() => watchOrigins(), []);
  useEffect(watchInputModality, []);
  // Warm primary overlay & tab chunks once the main thread goes idle after Home's first paint,
  // avoiding a simultaneous JS/CSS parse storm during boot and first interaction.
  useEffect(() => {
    if (getPrefs().animeEnabled) {
      void queryClient.prefetchQuery({ queryKey: keys.animeLinks, queryFn: animeLinks, staleTime: Infinity });
    }
    if (!canPreloadChunks()) return;
    return whenIdle(() => {
      void TitleDialog.preload()
        .then(() => import("./TitleView").then((m) => m.preloadAnimeTitleView()))
        .catch(() => {});
      preloadSourcesOverlay();
      void DeskSearch.preload().catch(() => {});
      void DeskMy.preload().catch(() => {});
      if (getPrefs().animeEnabled) {
        void DeskAnime.preload().catch(() => {});
        void DeskAnimeBrowse.preload().catch(() => {});
      }
      void DeskSection.preload().catch(() => {});
    }, 1500);
  }, []);

  const origins = useRef(new Map<number, Origin | undefined>());
  for (const r of runs) if (r.kind === "dialog" && !origins.current.has(r.key)) origins.current.set(r.key, takeOrigin());

  // Runs that went (Back, Close) stay drawn on the very same render so they animate out without unmounting first.
  const [gone, setGone] = useState<{ root: number; runs: Shown[] }>({ root: root.key, runs: [] });
  const prevRuns = useRef<Run[]>(runs);
  const prevRoot = useRef(root.key);
  let nextGone = gone;
  if (prevRuns.current !== runs || prevRoot.current !== root.key) {
    const now = new Set(runs.map((r) => r.key));
    const sameRoot = prevRoot.current === root.key;
    const left = sameRoot ? prevRuns.current.filter((r) => !now.has(r.key)).map((r) => ({ ...r, leaving: true })) : [];
    prevRuns.current = runs;
    prevRoot.current = root.key;
    if (left.length || !sameRoot) {
      nextGone = { root: root.key, runs: [...(sameRoot ? gone.runs : []), ...left] };
      setGone(nextGone);
    }
  }
  const leavingRuns = nextGone.root === root.key ? nextGone.runs.filter((g) => !runs.some((r) => r.key === g.key)) : [];
  const shown: Shown[] = [...runs, ...leavingRuns].sort((a, b) => a.key - b.key);
  const finish = useCallback((key: number) => {
    origins.current.delete(key);
    setGone((g) => ({ ...g, runs: g.runs.filter((r) => r.key !== key) }));
  }, []);

  const stackRef = useRef(stack);
  stackRef.current = stack;
  const closeRun = useCallback(
    (key: number) => {
      const s = stackRef.current;
      const at = s.findIndex((e) => e.key === key);
      if (at > 0) backTo(s[at - 1].key);
    },
    [backTo],
  );

  // Escape goes back, unless something with its own Escape has the keyboard (a dialog, a field with text in it).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (playing || isSettingsOpen() || e.defaultPrevented) return;
      const t = e.target instanceof Element ? e.target : null;
      const typing = t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement;
      if (e.key === "Escape" && !typing && !t?.closest(".dk-dlg-frame, [data-slot='dialog-content'], [data-slot='popover-content']")) back();
      if (actionFor(e, "app") === "search" && (!typing || e.ctrlKey || e.metaKey || e.altKey)) {
        e.preventDefault();
        if (chrome === "nav") focusNavSearch();
        else if (rootTab(stackRef.current).name !== "search") {
          keyedTab.current = true;
          tab({ name: "search" });
        }
        else document.querySelector<HTMLInputElement>(".dk-search .dk-field input")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [playing, back, tab, chrome]);
  const open = () => !!playing || isSettingsOpen() || dismissDepth() > 0;
  useSystemBack(
    () => {
      const action = systemBackAction({ open: open(), pushed: stack.length - 1, atHome: rootTab(stack).name === "home", swipe: systemBack === "swipe" });
      if (action === "escape") pressEscape();
      else if (action === "home") tab({ name: "home" });
      else if (action === "leave") void leaveApp();
    },
    () => undefined,
  );

  const tabs = useMemo(() => [...new Map([...kept, root].map((e) => [e.key, e])).values()].sort((a, b) => a.key - b.key), [kept, root]);
  const stage = useRef<HTMLDivElement>(null);
  const navBlurRef = useRef<HTMLElement | null>(null);
  const navState = useRef<{ c: string; scrolled: boolean }>({ c: "", scrolled: false });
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
  const keyedTab = useRef(false);
  const hasPushed = runs.some((r) => r.kind === "page");
  useLayoutEffect(() => {
    // Switching tabs can unmount a PushedPage or TitleDialog without a leaving transition: clear any
    // fill-forwards stage animations ("under" slide or "recede" scale) so the stage always lands at 0.
    stage.current?.getAnimations().forEach((a) => {
      if (a.id === "under" || a.id === "recede") a.cancel();
    });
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
    // Asked for from the keyboard (the search shortcut): it's there at once, as a key press expects.
    const keyed = keyedTab.current;
    keyedTab.current = false;
    if (!el || keyed || reduced()) return;
    // Switching tabs is the app's most frequent move: a quick cross-fade, no slide. The new page (opaque, on top)
    // fades in over the old one held still under it, so nothing dims through to the window between them.
    old?.setAttribute("data-fading", "");
    const a = el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
    void a.finished.finally(() => old?.removeAttribute("data-fading"));
  }, [root, chrome, hasPushed]);

  // The bar goes under the first dialog, or the first page laid over the window (a person's, PushedPage `overlay`).
  const firstDialog = shown.findIndex((r) => (r.kind === "dialog" || r.entries[0]?.route.name === "person") && !r.leaving);
  const barZ = firstDialog >= 0 ? 19 + firstDialog * 2 : 500;

  return (
    <div
      className="dk app"
      data-card-titles={settings?.showCardTitles ?? false}
      data-card-details={settings?.showCardDetails ?? false}
      data-card-ratings={settings?.showCardRatings ?? false}
      data-rating-position={settings?.cardRatingPosition ?? "poster"}
      data-rating-colors={settings?.ratingColors ?? false}
      data-player-leaving={playerLeaving}
      data-playing={!!playing || undefined}
    >
      <div
        className="dk-main"
        inert={!!playing || undefined}
        onPointerDownCapture={(e) => {
          if (dialogWarmed) return;
          const target = e.target as Element | null;
          if (target?.closest?.("[data-origin]")) {
            dialogWarmed = true;
            void TitleDialog.preload().catch(() => {});
            void import("./TitleView").then((m) => m.preloadAnimeTitleView()).catch(() => {});
            preloadSourcesOverlay();
          }
        }}
        // Under the computer's top bar, the bar takes its progressive blur as either the active tab or an open section scrolls under it.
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
                    active={isSearch ? isActive : false}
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
          <NavBar root={root} pages={pages} homeView={homeView} onHomeView={setHomeView} z={barZ} />
        ) : (
          <div className="dk-tabs-layer" style={{ zIndex: barZ }}>
            <TabBar root={root} hidden={!!playing} onTop={backTo} />
          </div>
        )}
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          if (r.kind === "dialog")
            return (
              <ErrorBoundary key={r.key} where="title dialog" action={{ label: "Close", onClick: () => closeRun(r.key) }}>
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
          // A title dialog (or a person's page) blurs the page under it rather than covering it: that page stays drawn.
          const above = shown[i + 1];
          const seenThrough = !!above && (above.kind === "dialog" || above.entries[0]?.route.name === "person");
          return <PushedPage key={r.key} runKey={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === shown.length - 1} seenThrough={seenThrough} onFinish={finish} onBack={back} Screen={Screen} chrome={chrome} />;
        })}
      </div>
      <DeskNativeSwipe active={!!playing || stack.length > 1} />
      <div className="sheet-host" />
      <Profiles />
      <ErrorBoundary where="toasts" quiet>
        {/* At the top of the window, over everything (portalled): a controller coming or going. */}
        <ControllerHud />
        <div className="toast-stack">
          <SeriesPickToast />
          <HiddenTitleToast tv={false} />
          <UpdateToast hidden={!!playing} />
        </div>
      </ErrorBoundary>
      <ErrorBoundary where="what's new" quiet>
        <WhatsNewSheet />
      </ErrorBoundary>
      <PlayerLayer player={player} leaving={playerLeaving} />
      <Settings />
      <ErrorBoundary where="notices" quiet>
        <div className="toast-stack toast-stack-notice">
          <StoreProblemToast tv={false} />
          <AccountFullToast tv={false} />
          <SecretsSyncToast tv={false} />
          <LockedKeysToast tv={false} />
        </div>
      </ErrorBoundary>
      <ErrorBoundary where="card menu" quiet>
        {!playing && <CardMenuHost />}
      </ErrorBoundary>
      <ErrorBoundary where="trailer" quiet>
        <TrailerHost />
      </ErrorBoundary>
      <ErrorBoundary where="open files" quiet>
        <OpenFilesHost />
      </ErrorBoundary>
    </div>
  );
}

/** Isolated leaf so dismissDepth changes (opening/closing menus/tooltips/popovers) never re-render DeskApp or kept tabs. */
function DeskNativeSwipe({ active }: { active: boolean }) {
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  useNativeSwipe(active || layers > 0);
  return null;
}

const TabPage = memo(function TabPage({ route, active, homeView, onHomeView, Screen, chrome }: { route: Route; active: boolean; homeView: HomeView; onHomeView: (v: HomeView) => void; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
  if (route.name === "home") return <DeskHome view={homeView} onView={onHomeView} chrome={chrome} />;
  if (route.name === "anime")
    return (
      <Suspense fallback={null}>
        <DeskAnime chrome={chrome} />
      </Suspense>
    );
  if (route.name === "search")
    return (
      <Suspense fallback={null}>
        <DeskSearch active={active} chrome={chrome} />
      </Suspense>
    );
  if (route.name === "library")
    return (
      <Suspense fallback={null}>
        <DeskMy chrome={chrome} />
      </Suspense>
    );
  return <ScreenTab route={route} Screen={Screen} chrome={chrome} />;
});

/** A tab that's one of the app's own screens (Anime, the start page, a link): under the tab's bar, which takes its backing as the screen scrolls. */
function ScreenTab({ route, Screen, chrome }: { route: Route; Screen: ComponentType<{ route: Route }>; chrome: Chrome }) {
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
      {chrome === "tabs" && <TopBar title={titleOf(route)} scroller={none} />}
      <div className="page" data-active="true">
        <Screen route={route} />
      </div>
    </div>
  );
}

/** A page pushed over the tabs (a person, a genre, Downloads…): in from the right on the open spring, out to it. */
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
  const el = useRef<HTMLElement>(null);
  const under = useRef<HTMLElement | null>(null);
  const scrollRaf = useRef(0);
  const scrollEl = useRef<HTMLElement | null>(null);
  const personScrolled = useRef(false);
  useEffect(() => () => cancelAnimationFrame(scrollRaf.current), []);
  const onGone = useCallback(() => onFinish(runKey), [onFinish, runKey]);
  // A person's page lies over the one it came from, dark and blurred, as Sources does: it fades in and out on the
  // spot, the page under it seen through it and left where it is.
  const overlay = entry.route.name === "person";
  useLayoutEffect(() => {
    let below = el.current?.previousElementSibling as HTMLElement | null;
    while (below && (below.classList.contains("dk-tabs-layer") || below.classList.contains("dk-nav"))) below = below.previousElementSibling as HTMLElement | null;
    under.current = below;
    const clearUnder = () => below?.getAnimations().forEach((a) => a.id === "under" && a.cancel());
    if (reduced()) {
      el.current?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 140, easing: "ease-out" });
      return clearUnder;
    }
    const easeOut = "cubic-bezier(0.23, 1, 0.32, 1)";
    if (overlay) {
      el.current?.animate(
        [
          { opacity: 0, transform: "translateY(14px) scale(0.985)" },
          { opacity: 1, transform: "translateY(0px) scale(1)" },
        ],
        { duration: 240, easing: easeOut },
      );
      return clearUnder;
    }
    if (chrome === "nav") {
      el.current?.animate(
        [
          { opacity: 0, transform: "translateX(28px)" },
          { opacity: 1, transform: "translateX(0px)" },
        ],
        { duration: 250, easing: easeOut },
      );
      return clearUnder;
    }
    const frames = samples(OPEN_OMEGA, OPEN_MS);
    el.current?.animate(
      frames.map(({ offset, p }) => ({ offset, transform: `translateX(${((1 - p) * 100).toFixed(3)}%)` })),
      { duration: OPEN_MS, easing: "linear" },
    );
    below?.animate(
      frames.map(({ offset, p }) => ({ offset, translate: `${(-UNDER_SHIFT * p).toFixed(3)}% 0`, opacity: 1 - 0.4 * p })),
      { duration: OPEN_MS, easing: "linear", fill: "forwards", id: "under" },
    );
    return clearUnder;
  }, []);
  useLayoutEffect(() => {
    if (!leaving) return;
    const below = under.current;
    const settle = () => {
      below?.getAnimations().forEach((a) => a.id === "under" && a.cancel());
      onGone();
    };
    if (!el.current) return settle();
    if (reduced()) {
      void el.current.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, easing: "ease-out", fill: "forwards" }).finished.finally(settle);
      return;
    }
    const easeOut = "cubic-bezier(0.23, 1, 0.32, 1)";
    if (overlay) {
      void el.current
        .animate(
          [
            { opacity: 1, transform: "translateY(0px) scale(1)" },
            { opacity: 0, transform: "translateY(12px) scale(0.985)" },
          ],
          { duration: 200, easing: easeOut, fill: "forwards" },
        )
        .finished.finally(settle);
      return;
    }
    if (chrome === "nav") {
      void el.current
        .animate(
          [
            { opacity: 1, transform: "translateX(0px)" },
            { opacity: 0, transform: "translateX(28px)" },
          ],
          { duration: 200, easing: easeOut, fill: "forwards" },
        )
        .finished.finally(settle);
      return;
    }
    const ease = { duration: 320, easing: "cubic-bezier(0.32, 0.72, 0, 1)", fill: "forwards" } as const;
    const a = el.current.animate([{ transform: "none" }, { transform: "translateX(100%)" }], ease);
    below?.getAnimations().forEach((x) => x.id === "under" && x.cancel());
    below?.animate([{ translate: `-${UNDER_SHIFT}% 0`, opacity: 0.6 }, { translate: "0 0", opacity: 1 }], { ...ease, id: "under" });
    void a.finished.finally(settle);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);
  // Library's own pages (Playlists, a playlist, My List, Watched) head themselves: their back link over the page's
  // big title. On a computer that's the only heading, as on a website, rather than a second bar above it.
  const ownHead = chrome === "nav" && (entry.route.name === "playlist" || (entry.route.name === "library-collection" && entry.route.view !== "downloads"));
  // Native Desk sections flow cleanly under the desktop top NavBar (ambient tint + progressive blur).
  const underNav = chrome === "nav" && (entry.route.name === "discover" || entry.route.name === "anime-browse" || entry.route.name === "anime-schedule");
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
      data-route={entry.route.name}
      inert={!top || leaving || undefined}
      // A person's page heads itself with their name: the bar takes it once that has scrolled away.
      onScrollCapture={
        entry.route.name === "person"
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
        {entry.route.name === "discover" ? (
          <ErrorBoundary where="section">
            <Suspense fallback={null}>
              <DeskSection type={entry.route.type} catalog={entry.route.catalog} genre={entry.route.genre} addon={entry.route.addon} onBack={onBack} chrome={chrome} />
            </Suspense>
          </ErrorBoundary>
        ) : entry.route.name === "anime-browse" ? (
          <ErrorBoundary where="anime section">
            <Suspense fallback={null}>
              <DeskAnimeBrowse
                title={entry.route.title}
                from={{
                  genre: entry.route.genre,
                  tag: entry.route.tag,
                  year: entry.route.year,
                  season: entry.route.season,
                  format: entry.route.format,
                  sort: entry.route.sort,
                }}
                onBack={onBack}
                chrome={chrome}
              />
            </Suspense>
          </ErrorBoundary>
        ) : entry.route.name === "anime-schedule" ? (
          <ErrorBoundary where="anime schedule">
            <Suspense fallback={null}>
              <DeskAnimeSchedule onBack={onBack} chrome={chrome} />
            </Suspense>
          </ErrorBoundary>
        ) : entry.route.name === "library-collection" && entry.route.view === "downloads" ? (
          <ErrorBoundary where="downloads">
            <Suspense fallback={null}>
              <DeskDownloads onBack={onBack} chrome={chrome} />
            </Suspense>
          </ErrorBoundary>
        ) : (
          <>
            {!ownHead && (
              <header className="dk-bar dk-pagebar" data-tauri-drag-region>
                <div className="dk-bar-lead" data-tauri-drag-region>
                  <Tip content="Back" shortcut="Esc" side="bottom">
                    <button type="button" className="dk-round dk-back" aria-label="Back" onClick={onBack}>
                      <IconBack size={22} stroke={2.2} />
                    </button>
                  </Tip>
                  <h1 className="dk-bar-title">{titleOf(entry.route)}</h1>
                </div>
                {chrome === "tabs" && <BarActions />}
              </header>
            )}
            <ErrorBoundary where={`page ${entry.route.name}`}>
              <Screen route={entry.route} />
            </ErrorBoundary>
          </>
        )}
      </div>
    </section>
  );
});

const UNDER_SHIFT = 12;

function titleOf(route: Route): string {
  switch (route.name) {
    case "discover":
      return route.genre ?? (route.type === "movie" ? "Movies" : "Shows");
    case "library-collection":
      return { saved: "My List", watched: "Watched", playlists: "Playlists", downloads: "Downloads" }[route.view];
    case "playlist":
      return "Playlist";
    case "person":
      return route.title ?? "";
    case "calendar":
      return "Calendar";
    case "anime":
      return "Anime";
    case "anime-schedule":
      return "Schedule";
    case "anime-browse":
      return route.title ?? "Browse";
    case "settings":
      return "Settings";
    case "home":
      return "Home";
    case "search":
      return "Search";
    case "library":
      return "Library";
    default:
      return "";
  }
}
