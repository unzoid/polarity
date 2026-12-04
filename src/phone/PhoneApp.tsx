import { memo, startTransition, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentType, type CSSProperties, type ReactNode, type UIEvent } from "react";
import "../styles/phone.css";
import "../styles/family-settings-phone.css";
import { AccountFullToast } from "../components/AccountFullToast";
import { Avatar } from "../components/Avatar";
import { CardMenuHost } from "../components/CardMenu";
import { useNativeSwipe } from "../components/NativeBack";
import { useNativeTabs } from "../components/NativeTabs";
import type { NavLink } from "../lib/navTabs";
import { OpenFilesHost } from "../components/OpenFiles";
import { PlayerLayer, usePlayerLayer } from "../components/PlayerLayer";
import { ProfileMenu } from "../components/ProfileMenu";
import { HiddenTitleToast } from "../components/HiddenTitleToast";
import { LockedKeysToast } from "../components/LockedKeysToast";
import { SecretsSyncToast } from "../components/SecretsSyncToast";
import { StoreProblemToast } from "../components/StoreProblemToast";
import { TrailerHost } from "../components/Trailer";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { UpdateToast, WhatsNewSheet } from "../components/Updates";
import { SeriesPickToast } from "../components/anime/SeriesPickToast";
import { useAccount } from "../lib/account";
import { ALL_GENRES, BROWSE_GENRES } from "../lib/catalog";
import { useSettings } from "../lib/net";
import { leaveApp, systemBack } from "../lib/platform";
import { rootTab, useRouter, type Entry, type Route, type TabRoute } from "../lib/router";
import { isSettingsOpen, usePrefs, useSettingsOverlay } from "../lib/settings";
import { canPreloadChunks, dismissDepth, lazyNamed, onDismissDepth, pressEscape, systemBackAction, useSystemBack, watchInputModality, whenIdle } from "../lib/ui";
import { IconAnime, IconBack, IconHome, IconSearch } from "./icons";
import { OPEN_MS, OPEN_OMEGA, samples, reduced } from "./motion";
import { takeOrigin, watchOrigins, type Origin } from "./origin";
import { PhoneHome, type HomeView } from "./PhoneHome";
import { createCollapseWriter, TabHeader, type CollapseWriter } from "./Header";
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
  if (target.classList.contains("ph-strip") || target.classList.contains("ps-ep-strip") || target.classList.contains("row-track") || target.classList.contains("row-viewport") || target.classList.contains("ph-chips")) {
    return false;
  }
  return true;
}

type Run = { key: number; kind: "sheet"; entries: Entry[] } | { key: number; kind: "page"; entries: [Entry] };
type Shown = Run & { leaving?: boolean };

const isTitle = (e: Entry) => e.route.name === "detail" || e.route.name === "anime-detail";

/** The pages over a tab's own page: titles one after another share a sheet; anything else is a page of its own. */
function runsOf(overlays: Entry[]): Run[] {
  const runs: Run[] = [];
  for (const e of overlays) {
    const last = runs[runs.length - 1];
    if (isTitle(e) && last?.kind === "sheet") last.entries.push(e);
    else runs.push(isTitle(e) ? { key: e.key, kind: "sheet", entries: [e] } : { key: e.key, kind: "page", entries: [e] });
  }
  return runs;
}

/**
 * The phone app, built as Netflix's: three tabs (Home, Search, My Polarity) behind a floating bar, each keeping its
 * page; a title opening as a sheet out of the poster tapped (titles opened from it stacking in the same sheet); any
 * other page pushed in from the side with a back bar. The pages themselves (a person, a genre, Downloads…) are the
 * app's own screens (`Screen`).
 */
export function PhoneApp({ Screen }: { Screen: ComponentType<{ route: Route }> }) {
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const settingsOverlay = useSettingsOverlay();
  const standaloneSettings = settingsOverlay.open && !settingsOverlay.embedded;
  const [settingsMounted, setSettingsMounted] = useState(standaloneSettings);
  if (standaloneSettings && !settingsMounted) setSettingsMounted(true);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const runs = useMemo(() => runsOf(pages.slice(1)), [pages]);
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });

  useLayoutEffect(() => {
    const html = document.documentElement;
    html.dataset.phoneUi = "";
    return () => void delete html.dataset.phoneUi;
  }, []);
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

  // Each sheet's poster, noted the first time its run is seen (the tap that opened it was just now).
  const origins = useRef(new Map<number, Origin | undefined>());
  for (const r of runs) if (r.kind === "sheet" && !origins.current.has(r.key)) origins.current.set(r.key, takeOrigin());

  // Runs that went (Back, Close) stay drawn while they leave; a tab switch takes them away at once.
  // Derived via state (never mutating refs during render) so concurrent aborts / StrictMode stay sound.
  const [gone, setGone] = useState<{ root: number; prevRuns: Run[]; runs: Shown[] }>(() => ({ root: root.key, prevRuns: runs, runs: [] }));
  if (gone.prevRuns !== runs || gone.root !== root.key) {
    const now = new Set(runs.map((r) => r.key));
    const sameRoot = gone.root === root.key;
    const left = sameRoot ? gone.prevRuns.filter((r) => !now.has(r.key)).map((r) => ({ ...r, leaving: true })) : [];
    setGone({
      root: root.key,
      prevRuns: runs,
      runs: sameRoot ? (left.length ? [...gone.runs, ...left] : gone.runs) : [],
    });
  }
  const leavingRuns = gone.root === root.key ? gone.runs.filter((g) => !runs.some((r) => r.key === g.key)) : [];
  // A run that went keeps its place: under the runs still there that were over it, over those under it.
  const shown: Shown[] = [...runs, ...leavingRuns].sort((a, b) => a.key - b.key);

  const stackRef = useRef(stack);
  stackRef.current = stack;
  const runHandlers = useRef(new Map<number, { onGone: () => void; onClose: () => void }>());
  const finish = useCallback((key: number) => {
    origins.current.delete(key);
    runHandlers.current.delete(key);
    setGone((g) => {
      const next = g.runs.filter((r) => r.key !== key);
      return next.length === g.runs.length ? g : { ...g, runs: next };
    });
  }, []);
  const handlersFor = (key: number) => {
    let h = runHandlers.current.get(key);
    if (!h) {
      h = {
        onGone: () => finish(key),
        onClose: () => {
          const at = stackRef.current.findIndex((e) => e.key === key);
          if (at > 0) backTo(stackRef.current[at - 1].key);
        },
      };
      runHandlers.current.set(key, h);
    }
    return h;
  };
  const firstSheet = shown.findIndex((r) => r.kind === "sheet" && !r.leaving);
  /** The page in view: the last one still there. A title sheet over it doesn't hide it (it shows round the sheet, stepped back). */
  const topPage = shown.reduce((at, r, i) => (r.kind !== "sheet" && !r.leaving ? i : at), -1);
  const covered = useCovered(shown.length > 0);
  const barZ = firstSheet >= 0 ? 19 + firstSheet * 2 : 500;

  // Back: Escape, Android's back, iOS's edge swipe; at a tab's own page, Home, then out of the app.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (playing || isSettingsOpen() || e.defaultPrevented) return;
      if (e.key === "Escape" && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) back();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [playing, back]);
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
  // Kept tab pages, in key order (moving one would reset its scroll); the current one shown.
  const tabs = useMemo(() => [...new Map([...kept, root].map((e) => [e.key, e])).values()].sort((a, b) => a.key - b.key), [kept, root]);
  const stage = useRef<HTMLDivElement>(null);
  const fadeFrom = useRef(root);
  useLayoutEffect(() => {
    if (fadeFrom.current.key === root.key) return;
    const from = fadeFrom.current;
    fadeFrom.current = root;
    // iOS's native tab bar already animates tab selection; switch pages immediately without a second 320ms slide.
    if (document.documentElement.dataset.nativeTabs === "true") return;
    const el = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${root.key}"]`);
    const old = stage.current?.querySelector<HTMLElement>(`:scope > [data-tab-key="${from.key}"]`);
    if (!el || reduced()) return;
    // A cross-fade with a short slide toward where the tab is in the bar: the new page comes from its side, the
    // old one leaves toward the other. The old page stays drawn under the new one meanwhile.
    const dir = Math.sign(tabIndex(root.route) - tabIndex(from.route)) || 1;
    const ease = "cubic-bezier(0.2, 0.8, 0.2, 1)";
    old?.setAttribute("data-fading", "");
    const out = old?.animate([{ opacity: 1, translate: "0 0" }, { opacity: 0, translate: `${-dir * 36}px 0` }], { duration: 180, easing: ease, fill: "forwards" });
    const a = el.animate([{ opacity: 0, translate: `${dir * 36}px 0` }, { opacity: 1, translate: "0 0" }], { duration: 240, easing: ease });
    void a.finished.finally(() => {
      out?.cancel();
      old?.removeAttribute("data-fading");
    });
  }, [root]);

  return (
    <div
      className="ph app"
      data-card-titles={settings?.showCardTitles ?? false}
      data-card-details={settings?.showCardDetails ?? false}
      data-card-ratings={settings?.showCardRatings ?? false}
      data-rating-position={settings?.cardRatingPosition ?? "poster"}
      data-rating-colors={settings?.ratingColors ?? false}
      data-playing={playing ? "" : undefined}
      data-player-leaving={playerLeaving}
    >
      <PhoneNativeSwipe active={!!playing || stack.length > 1} />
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
                <TabPage route={e.route} active={e === root && !covered && !playing} homeView={homeView} onHomeView={setHomeView} Screen={Screen} />
              </ErrorBoundary>
            </section>
          ))}
        </div>
        <TabBar rootKey={root.key} at={root.route.name} z={barZ} covered={firstSheet >= 0} hasOverlays={stack.length > 1} tab={tab} onTop={backTo} />
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          const h = handlersFor(r.key);
          if (r.kind === "sheet")
            return (
              <ErrorBoundary key={r.key} where="title sheet">
                <Suspense fallback={null}>
                  <TitleSheet entries={r.entries} leaving={!!r.leaving} playing={!!playing} origin={origins.current.get(r.key)} z={z} onGone={h.onGone} onClose={h.onClose} onBack={back} />
                </Suspense>
              </ErrorBoundary>
            );
          return <PushedPage key={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === topPage} onGone={h.onGone} onBack={back} Screen={Screen} />;
        })}
      </div>
      <Categories onPick={(genre, type) => {
        setHomeView({ kind: "genre", genre, type });
        if (root.route.name !== "home") tab({ name: "home" });
        else if (pages.length > 1) backTo(root.key);
      }} />
      <div className="sheet-host" />
      <ProfileMenu trigger={false} />
      {settingsMounted && (
        <Suspense fallback={null}>
          <SettingsOverlay />
        </Suspense>
      )}
      <LazyNotificationsSheet />
      <ErrorBoundary where="toasts" quiet>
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

/** Keeps iOS's edge-back swipe synchronized without forcing PhoneApp to re-render when any tray/menu opens. */
/**
 * Whether a sheet or page is over the tabs, for making them inert and Home inactive: set once one has finished coming
 * in, cleared once the last has gone (a leaving one counts until it's gone). Never in the frame a sheet or page
 * starts moving: both restyle and re-render every card on the page, which held that frame back and the motion, timed
 * from the tap, first showed partway through. Meanwhile the sheet's dim and catch take the touches.
 */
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

function PhoneNativeSwipe({ active }: { active: boolean }) {
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  useNativeSwipe(active || layers > 0);
  return null;
}

const TabPage = memo(function TabPage({
  route,
  active,
  homeView,
  onHomeView,
  Screen,
}: {
  route: Route;
  active: boolean;
  homeView: HomeView;
  onHomeView: (v: HomeView) => void;
  Screen: ComponentType<{ route: Route }>;
}) {
  if (route.name === "home") return <PhoneHome view={homeView} onView={onHomeView} active={active} />;
  if (route.name === "search")
    return (
      <Suspense fallback={null}>
        <PhoneSearch active={active} />
      </Suspense>
    );
  if (route.name === "library")
    return (
      <Suspense fallback={null}>
        <PhoneMy />
      </Suspense>
    );
  if (route.name === "anime") return <AnimeTab Screen={Screen} route={route} />;
  // Another section opened as a tab (the start page, a link): the app's own screen under a plain bar.
  return (
    <div className="ph-tab-page ph-other">
      <PageBar title={titleOf(route)} />
      {/* Shown whenever its tab is (a sheet over it keeps it drawn); the tab itself hides it otherwise. */}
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
  covered,
  hasOverlays,
  tab,
  onTop,
}: {
  rootKey: number;
  at: Route["name"];
  z: number;
  covered: boolean;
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
    // Anime, when it's switched on (Settings → Anime): a section of its own, as on the big screens.
    ...(animeEnabled ? [{ id: "anime" as const, label: "Anime", glyph: <IconAnime size={26} /> }] : []),
    { id: "library", label: "My Polarity", glyph: <Avatar id={me?.avatar ?? "guest"} className="ph-bar-avatar" /> },
  ];
  const index = items.findIndex((i) => i.id === at);
  // On iOS the same places are iOS's own tab bar (Liquid Glass on iOS 26), and this one hides (phone.css).
  const links = useMemo(
    (): NavLink[] => items.map((i) => ({ route: { name: i.id }, label: i.label, icon: i.id === "library" ? "person.crop.circle" : undefined })),
    // `items` is new each render; what it holds changes with the Anime setting alone.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [animeEnabled],
  );
  useNativeTabs(links, covered);
  return (
    <nav className="ph-bar" style={{ zIndex: z, "--n": items.length, "--at": Math.max(0, index) } as CSSProperties} aria-label="Sections">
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
            document.querySelector<HTMLElement>(`.ph-tab[data-tab-key="${rootKey}"] .ph-scroll`)?.scrollTo({ top: 0, behavior: "smooth" });
          }}
        >
          <span className="ph-bar-glyph">{it.glyph}</span>
          <span className="ph-bar-label">{it.label}</span>
        </button>
      ))}
    </nav>
  );
});

/** A pushed page's bar: Back and the page's name, over the page as the app's screens expect (`--nav-h`). */
function PageBar({ title, onBack }: { title: string; onBack?: () => void }) {
  return (
    <header className="ph-pagebar">
      {onBack && (
        <button type="button" className="ph-pagebar-back" aria-label="Back" onClick={onBack}>
          <IconBack size={26} stroke={2.2} />
        </button>
      )}
      <h1>{title}</h1>
    </header>
  );
}

/** A page pushed over the tabs (a person, a genre, Downloads…): in from the right, out to it, on the same spring. */
const PushedPage = memo(function PushedPage({
  entry,
  leaving,
  z,
  top,
  onGone,
  onBack,
  Screen,
}: {
  entry: Entry;
  leaving: boolean;
  z: number;
  top: boolean;
  onGone: () => void;
  onBack: () => void;
  Screen: ComponentType<{ route: Route }>;
}) {
  const el = useRef<HTMLElement>(null);
  /** What this page came in over (the tabs, a sheet or another page): it slides a third of the way off and back. */
  const under = useRef<HTMLElement | null>(null);
  const scrollRaf = useRef(0);
  const scrollSource = useRef<HTMLElement | null>(null);
  const lastScrolled = useRef(false);

  useEffect(() => () => cancelAnimationFrame(scrollRaf.current), []);

  useLayoutEffect(() => {
    const node = el.current;
    let below = node?.previousElementSibling as HTMLElement | null;
    while (below && below.classList.contains("ph-bar")) below = below.previousElementSibling as HTMLElement | null;
    under.current = below;
    if (reduced() || !node) return;
    node.setAttribute("data-animating", "");
    below?.setAttribute("data-animating", "");
    const frames = samples(OPEN_OMEGA, OPEN_MS);
    const a = node.animate(
      frames.map(({ offset, p }) => ({ offset, transform: `translateX(${((1 - p) * 100).toFixed(3)}%)` })),
      { duration: OPEN_MS, easing: "linear" },
    );
    below?.animate(
      frames.map(({ offset, p }) => ({ offset, translate: `${(-UNDER_SHIFT * p).toFixed(3)}% 0` })),
      { duration: OPEN_MS, easing: "linear", fill: "forwards", id: "under" },
    );
    void a.finished.finally(() => {
      node.removeAttribute("data-animating");
      below?.removeAttribute("data-animating");
    });
    // However this page goes (a tab switch takes it away at once, with no leaving), what's under it is put back:
    // the held shift otherwise stayed on the tabs for good.
    return () => {
      node.removeAttribute("data-animating");
      below?.removeAttribute("data-animating");
      below?.getAnimations().forEach((anim) => anim.id === "under" && anim.cancel());
    };
  }, []);
  useLayoutEffect(() => {
    if (!leaving) return;
    const node = el.current;
    const below = under.current;
    const settle = () => {
      node?.removeAttribute("data-animating");
      below?.removeAttribute("data-animating");
      below?.getAnimations().forEach((a) => a.id === "under" && a.cancel());
      onGone();
    };
    if (reduced() || !node) return settle();
    node.setAttribute("data-animating", "");
    below?.setAttribute("data-animating", "");
    const ease = { duration: 280, easing: "cubic-bezier(0.32, 0.72, 0, 1)", fill: "forwards" } as const;
    const a = node.animate([{ transform: "none" }, { transform: "translateX(100%)" }], ease);
    below?.getAnimations().forEach((x) => x.id === "under" && x.cancel());
    below?.animate([{ translate: `-${UNDER_SHIFT}% 0` }, { translate: "0 0" }], { ...ease, id: "under" });
    void a.finished.finally(settle);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);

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
      // Drawn while it's the page in view and while it slides away (hidden then, it vanished at the tap and only
      // the page under it was seen moving).
      data-active={top || leaving}
      data-page-key={entry.key}
      inert={!top || leaving || undefined}
      // The page's own large title scrolled away: the bar takes its name (iOS's large titles).
      onScrollCapture={onScrollCapture}
    >
      {entry.route.name === "discover" ? (
        // A section: the phone's own page for it, with its own bar.
        <ErrorBoundary where="section">
          <Suspense fallback={null}>
            <PhoneSection type={entry.route.type} catalog={entry.route.catalog} genre={entry.route.genre} addon={entry.route.addon} onBack={onBack} active={top && !leaving} />
          </Suspense>
        </ErrorBoundary>
      ) : (
        <>
          <PageBar title={titleOf(entry.route)} onBack={onBack} />
          <ErrorBoundary where={`page ${entry.route.name}`}>
            <Screen route={entry.route} />
          </ErrorBoundary>
        </>
      )}
    </section>
  );
});

/** How far (% of its width) a page slides away under one pushed over it, as iOS's do. */
const UNDER_SHIFT = 30;

/** The tabs' order, for which way a switch slides. */
const TAB_ORDER = ["home", "search", "anime", "library"];
const tabIndex = (r: Route) => {
  const i = TAB_ORDER.indexOf(r.name);
  return i < 0 ? TAB_ORDER.length : i;
};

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
      return "My Polarity";
    default:
      return "";
  }
}

/** Notifications sheet, loaded the first time the bell is tapped. */
function LazyNotificationsSheet() {
  const open = notifications.use();
  const [everOpened, setEverOpened] = useState(open);
  if (open && !everOpened) setEverOpened(true);
  if (!everOpened) return null;
  return (
    <Suspense fallback={null}>
      <NotificationsSheet />
    </Suspense>
  );
}

/** Home's Categories: the genres for what Home shows (all, Shows or Movies), in Netflix's full-screen list. */
function Categories({ onPick }: { onPick: (genre: string, type?: "movie" | "series") => void }) {
  const scope = categories.use();
  const [everOpened, setEverOpened] = useState(scope !== null);
  if (scope !== null && !everOpened) setEverOpened(true);
  if (!everOpened) return null;
  const list = scope === "movie" || scope === "series" ? BROWSE_GENRES[scope] : ALL_GENRES;
  return (
    <Suspense fallback={null}>
      <ListOverlay
        open={scope !== null}
        label="Categories"
        options={list.map((g) => ({ id: g, label: g }))}
        onPick={(g) => {
          categories.set(null);
          onPick(String(g), scope === "movie" || scope === "series" ? scope : undefined);
        }}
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
