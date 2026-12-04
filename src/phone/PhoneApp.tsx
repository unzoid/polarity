import { memo, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState, type ComponentType, type CSSProperties, type ReactNode } from "react";
import "../styles/phone.css";
import "../styles/family-settings-phone.css";
import { Avatar } from "../components/Avatar";
import { useNativeTabs } from "../components/NativeTabs";
import { usePlayerLayer } from "../components/PlayerLayer";
import { ProfileMenu } from "../components/ProfileMenu";
import {
  ShellNativeSwipe,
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
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { useAccount } from "../lib/account";
import { ALL_GENRES, BROWSE_GENRES } from "../lib/catalog";
import type { NavLink } from "../lib/navTabs";
import { useSettings } from "../lib/net";
import { useRouter, type Entry, type Route } from "../lib/router";
import { usePrefs, useSettingsOverlay } from "../lib/settings";
import { canPreloadChunks, lazyNamed, watchInputModality, whenIdle } from "../lib/ui";
import { TabHeader } from "./Header";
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

export function PhoneApp({ Screen }: { Screen: ComponentType<{ route: Route }> }) {
  const { stack, kept, current, back, backTo, tab } = useRouter();
  const { playing, player, leaving: playerLeaving } = usePlayerLayer(current);
  const settingsOverlay = useSettingsOverlay();
  const standaloneSettings = settingsOverlay.open && !settingsOverlay.embedded;
  const settingsMounted = useEverMounted(standaloneSettings);
  const { data: settings } = useSettings();
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const root = pages[0];
  const { shown, origins, finish } = useOverlayRuns(pages, root, "sheet");
  const [homeView, setHomeView] = useState<HomeView>({ kind: "all" });

  useLayoutEffect(() => ((document.documentElement.dataset.phoneUi = ""), () => void delete document.documentElement.dataset.phoneUi), []);
  useEffect(() => watchOrigins(), []);
  useEffect(watchInputModality, []);
  useEffect(() => {
    if (!canPreloadChunks()) return;
    let cancelIdle: (() => void) | undefined;
    const t = window.setTimeout(() => {
      cancelIdle = whenIdle(() => [TitleSheet, PhoneSearch, PhoneMy].forEach((m) => void m.preload().catch(() => {})), 3000);
    }, 3500);
    return () => (window.clearTimeout(t), cancelIdle?.());
  }, []);

  const firstSheet = shown.findIndex((r) => r.kind === "sheet" && !r.leaving);
  const topPage = shown.reduce((at, r, i) => (r.kind !== "sheet" && !r.leaving ? i : at), -1);
  const covered = useCovered(shown.length > 0);
  const barZ = firstSheet >= 0 ? 19 + firstSheet * 2 : 500;

  useShellKeydown({ playing: !!playing, back });
  useShellSystemBack({ playing: !!playing, stack, tab });

  const tabs = useKeptTabs(kept, root);
  const stage = useRef<HTMLDivElement>(null);
  const fadeFrom = useRef(root);
  useLayoutEffect(() => {
    if (fadeFrom.current.key === root.key) return;
    const from = fadeFrom.current;
    fadeFrom.current = root;
    if (document.documentElement.dataset.nativeTabs === "true") return;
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
    <div className="ph app" {...shellCardAttrs(settings)} data-playing={playing ? "" : undefined} data-player-leaving={playerLeaving}>
      <ShellNativeSwipe active={!!playing || stack.length > 1} />
      <div
        className="ph-main"
        data-settings-open={standaloneSettings || undefined}
        inert={!!playing || standaloneSettings || undefined}
        onPointerDownCapture={(e) => (e.target as Element | null)?.closest?.("[data-origin]") && void TitleSheet.preload().catch(() => {})}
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
        <TabBar root={root} z={barZ} covered={firstSheet >= 0} onTop={backTo} />
        {shown.map((r, i) => {
          const z = 20 + i * 2;
          const close = () => {
            const at = stack.findIndex((e) => e.key === r.key);
            if (at > 0) backTo(stack[at - 1].key);
          };
          if (r.kind === "sheet") {
            return (
              <ErrorBoundary key={r.key} where="title sheet">
                <Suspense fallback={null}>
                  <TitleSheet entries={r.entries} leaving={!!r.leaving} playing={!!playing} origin={origins.current.get(r.key)} z={z} onGone={() => finish(r.key)} onClose={close} onBack={back} />
                </Suspense>
              </ErrorBoundary>
            );
          }
          return <PushedPage key={r.key} entry={r.entries[0]} leaving={!!r.leaving} z={z} top={i === topPage} onGone={() => finish(r.key)} onBack={back} Screen={Screen} />;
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
      {settingsMounted && <Suspense fallback={null}><SettingsOverlay /></Suspense>}
      <LazyNotificationsSheet />
      <ShellToasts playing={!!playing} />
      <ShellOverlays playing={!!playing} player={player} playerLeaving={playerLeaving} />
    </div>
  );
}

function useCovered(over: boolean) {
  const [covered, setCovered] = useState(over);
  useEffect(() => {
    if (!over) return setCovered(false);
    const t = window.setTimeout(() => setCovered(true), OPEN_MS);
    return () => window.clearTimeout(t);
  }, [over]);
  return covered;
}

const TabPage = memo(function TabPage({ route, active, homeView, onHomeView, Screen }: { route: Route; active: boolean; homeView: HomeView; onHomeView: (v: HomeView) => void; Screen: ComponentType<{ route: Route }> }) {
  if (route.name === "home") return <PhoneHome view={homeView} onView={onHomeView} />;
  if (route.name === "search" || route.name === "library") return <Suspense fallback={null}>{route.name === "search" ? <PhoneSearch active={active} /> : <PhoneMy />}</Suspense>;
  if (route.name === "anime") return <AnimeTab Screen={Screen} route={route} />;
  return (
    <div className="ph-tab-page ph-other">
      <PageBar title={routeTitle(route, "My Polarity")} />
      <div className="page" data-active="true"><Screen route={route} /></div>
    </div>
  );
});

function TabBar({ root, z, covered, onTop }: { root: Entry; z: number; covered: boolean; onTop: (key: number) => void }) {
  const { stack, tab } = useRouter();
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const at = root.route.name;
  const { animeEnabled } = usePrefs();
  const items: { id: "home" | "search" | "anime" | "library"; label: string; glyph: ReactNode }[] = [
    { id: "home", label: "Home", glyph: <IconHome size={26} /> },
    { id: "search", label: "Search", glyph: <IconSearch size={26} stroke={2} /> },
    ...(animeEnabled ? [{ id: "anime" as const, label: "Anime", glyph: <IconAnime size={26} /> }] : []),
    { id: "library", label: "My Polarity", glyph: <Avatar id={me?.avatar ?? "guest"} className="ph-bar-avatar" /> },
  ];
  const index = items.findIndex((i) => i.id === at);
  const links = useMemo(
    (): NavLink[] => items.map((i) => ({ route: { name: i.id }, label: i.label, icon: i.id === "library" ? "person.crop.circle" : undefined })),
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
          onClick={() => {
            if (it.id !== at) return tab({ name: it.id });
            if (stack.length > 1) return onTop(root.key);
            document.querySelector<HTMLElement>(`.ph-tab[data-tab-key="${root.key}"] .ph-scroll`)?.scrollTo({ top: 0, behavior: "smooth" });
          }}
        >
          <span className="ph-bar-glyph">{it.glyph}</span>
          <span className="ph-bar-label">{it.label}</span>
        </button>
      ))}
    </nav>
  );
}

const PageBar = ({ title, onBack }: { title: string; onBack?: () => void }) => (
  <header className="ph-pagebar">
    {onBack && <button type="button" className="ph-pagebar-back" aria-label="Back" onClick={onBack}><IconBack size={26} stroke={2.2} /></button>}
    <h1>{title}</h1>
  </header>
);

function PushedPage({ entry, leaving, z, top, onGone, onBack, Screen }: { entry: Entry; leaving: boolean; z: number; top: boolean; onGone: () => void; onBack: () => void; Screen: ComponentType<{ route: Route }> }) {
  const el = useRef<HTMLElement>(null);
  usePushedPageMotion({ el, leaving, onGone, underShift: 30, skipClasses: ["ph-bar"] });
  return (
    <section
      ref={el}
      className="page ph-pushed"
      style={{ zIndex: z }}
      data-active={top || leaving}
      data-page-key={entry.key}
      inert={!top || leaving || undefined}
      onScrollCapture={(e) => el.current?.toggleAttribute("data-scrolled", (e.target as HTMLElement).scrollTop > 44)}
    >
      {entry.route.name === "discover" ? (
        <ErrorBoundary where="section">
          <Suspense fallback={null}>
            <PhoneSection type={entry.route.type} catalog={entry.route.catalog} genre={entry.route.genre} addon={entry.route.addon} onBack={onBack} />
          </Suspense>
        </ErrorBoundary>
      ) : (
        <>
          <PageBar title={routeTitle(entry.route, "My Polarity")} onBack={onBack} />
          <ErrorBoundary where={`page ${entry.route.name}`}><Screen route={entry.route} /></ErrorBoundary>
        </>
      )}
    </section>
  );
}

const TAB_ORDER = ["home", "search", "anime", "library"];
const tabIndex = (r: Route) => {
  const i = TAB_ORDER.indexOf(r.name);
  return i < 0 ? TAB_ORDER.length : i;
};

function LazyNotificationsSheet() {
  const everOpened = useEverMounted(notifications.use());
  return everOpened ? <Suspense fallback={null}><NotificationsSheet /></Suspense> : null;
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

function AnimeTab({ Screen, route }: { Screen: ComponentType<{ route: Route }>; route: Route }) {
  const page = useRef<HTMLDivElement>(null);
  const none = useRef<HTMLElement>(null);
  return (
    <div
      className="ph-tab-page ph-anime"
      ref={page}
      onScrollCapture={(e) => page.current?.querySelector<HTMLElement>(":scope > .ph-head")?.style.setProperty("--c", Math.min(1, Math.max(0, (e.target as HTMLElement).scrollTop / 56)).toFixed(3))}
    >
      <TabHeader scroller={none}><h1 className="ph-head-name">Anime</h1></TabHeader>
      <div className="page" data-active="true"><Screen route={route} /></div>
    </div>
  );
}
