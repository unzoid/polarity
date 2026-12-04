import { memo, startTransition, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { MotionConfig } from "motion/react";
import { useEverMounted } from "./components/shared/shell";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { useDeskUi } from "./desk/mode";
import { ProfileSwitchHost } from "./desk/ProfileSwitch";
import { useAccount } from "./lib/account";
import { askPin, setPinAsker, type PinAnswer, type PinRequest } from "./lib/account/unlock";
import { api } from "./lib/api";
import { keys, prefetchMeta, preloadImage, queryClient, useSettings } from "./lib/net";
import { useNotifications } from "./lib/notifications";
import { appWindow, formFactor, guardTaps, isDesktop, longPressMenus, onLongPress, openContextMenu, os } from "./lib/platform";
import { rootTab, RouterProvider, useRouter, type Route } from "./lib/router";
import { actionFor, getPrefs, openSettings, uiFontOf, usePref, useSettingsOverlay } from "./lib/settings";
import { applyAccent, resolveAccent, resolveScheme, useSystemPrefersLight } from "./lib/theme";
import type { ContentType, MetaPreview, Settings as SettingsT } from "./lib/types";
import { canPreloadChunks, detailBackdropUrl, lazyNamed, useFormFactor, usePresence, whenIdle } from "./lib/ui";
import { PROFILES_EXIT_MS } from "./screens/account/profileHandoff";
import {
  LazyAnime, LazyAnimeBrowse, LazyAnimeDetail, LazyAnimeSchedule, LazyCalendar, LazyDetail,
  LazyDiscover, LazyHome, LazyLibrary, LazyLibraryCollection, LazyLibraryPlaylist, LazyPerson, LazySearch, preloadRoute,
} from "./screens/lazyScreens";
import { isTvMode, setTvMode, useTvMode } from "./tv/tvMode";

// Each platform shell, off-boot screen, and non-first-paint host lives in its own chunk so Desk,
// Phone, Classic Desktop and TV never download each other's JS/CSS or modal dependencies on cold start.
const AuthScreen = lazyNamed(() => import("./screens/account/AuthScreen"), "AuthScreen");
const OnboardingScreen = lazyNamed(() => import("./screens/account/OnboardingScreen"), "OnboardingScreen");
const ProfilesScreen = lazyNamed(() => import("./screens/account/ProfilesScreen"), "ProfilesScreen");
const TvApp = lazyNamed(() => import("./tv/TvApp"), "TvApp");
const LazyDeskApp = lazyNamed(() => import("./desk/DeskApp"), "DeskApp");
const LazyPhoneApp = lazyNamed(() => import("./phone/PhoneApp"), "PhoneApp");
const LazyDesktopApp = lazyNamed(() => import("./DesktopApp"), "DesktopApp");
const SettingsOverlay = lazyNamed(() => import("./components/SettingsOverlay"), "SettingsOverlay");
const LazyPartyHost = lazyNamed(
  () => Promise.all([import("./components/party/PartyHost"), import("./styles/party.css")]).then(([m]) => m),
  "PartyHost",
);
const LazyFriendsHost = lazyNamed(
  () => Promise.all([import("./components/friends/FriendsHost"), import("./styles/friends.css")]).then(([m]) => m),
  "FriendsHost",
);
const LazyDeepLinks = lazyNamed(() => import("./components/DeepLinks"), "DeepLinks");
const LazySignOutDialogInner = lazyNamed(
  () => Promise.all([import("./components/SignOutDialog"), import("./styles/party.css")]).then(([m]) => m),
  "SignOutDialog",
);
const LazyPinHostInner = lazyNamed(
  () => Promise.all([import("./components/profileLock/PinHost"), import("./styles/party.css"), import("./styles/pin.css")]).then(([m]) => m),
  "PinHost",
);

let deferredStylesLoaded = false;
/** Loads non-first-paint UI stylesheets right after initial render so cold-boot CSS stays minimal. */
function loadDeferredStyles() {
  if (deferredStylesLoaded) return;
  deferredStylesLoaded = true;
  void Promise.all([
    import("./styles/sheet.css"),
    import("./styles/ui/menu.css"),
    import("./styles/ui/tooltip.css"),
    import("./styles/ui/empty-scene.css"),
    import("./styles/title/more-text.css"),
    import("./styles/title/playlist-checklist.css"),
    import("./styles/title/poster-grid.css"),
    import("./styles/open-files.css"),
    import("./styles/import-playlist.css"),
  ]).catch(() => {
    deferredStylesLoaded = false;
  });
}

/** Starts loading only the active shell chunk in parallel with boot init (no waterfall). */
export function preloadActiveShell() {
  if (isTvMode()) return;
  if (formFactor().form === "phone") return LazyPhoneApp.preload().catch(() => {});
  if (!getPrefs().classicDesktop) return LazyDeskApp.preload().catch(() => {});
  return Promise.all([LazyDesktopApp.preload(), LazyHome.preload()]).catch(() => {});
}

const Screen = memo(function Screen({ route }: { route: Route }) {
  if (route.name === "settings") return <SettingsRoute page={route.page} />;
  if (route.name === "detail") return <TitleRoute type={route.type} id={route.id} preview={route.preview} episode={route.episode} season={route.season} />;
  if (route.name === "player") return null;
  const view =
    route.name === "home" ? <LazyHome /> :
    route.name === "discover" ? <LazyDiscover type={route.type} catalog={route.catalog} genre={route.genre} addon={route.addon} /> :
    route.name === "library" ? <LazyLibrary /> :
    route.name === "library-collection" ? <LazyLibraryCollection view={route.view} /> :
    route.name === "playlist" ? <LazyLibraryPlaylist id={route.id} fresh={!!route.fresh} /> :
    route.name === "calendar" ? <LazyCalendar /> :
    route.name === "search" ? <LazySearch /> :
    route.name === "anime" ? <LazyAnime /> :
    route.name === "anime-detail" ? <LazyAnimeDetail id={route.id} preview={route.preview} /> :
    route.name === "anime-schedule" ? <LazyAnimeSchedule /> :
    route.name === "anime-browse" ? <LazyAnimeBrowse /> :
    <LazyPerson id={route.id} name={route.title} />;
  return <Suspense fallback={null}>{view}</Suspense>;
});

/** Lightweight placeholder while Detail loads (avoids pulling HeroSkeleton into the initial boot chunk). */
const DETAIL_LOADING = <div className="detail detail-pending" aria-busy="true" aria-label="Loading" />;

/**
 * Unified show-first title route: every show, movie, and anime renders directly in Detail
 * without an AniList redirect waterfall. Optional `season` opens a series directly on that season.
 */
function TitleRoute({
  type,
  id,
  preview,
  episode,
  season,
}: {
  type: ContentType;
  id: string;
  preview?: MetaPreview;
  episode?: string;
  season?: number;
}) {
  // On a phone the page opens under the card's picture (lib/ui/cardMotion.ts), which hides it briefly:
  // start preloading the detail backdrop and metadata on frame 0 and mount the full Detail tree in a transition.
  const phone = useFormFactor().form === "phone";
  const [ready, setReady] = useState(!phone);
  useEffect(() => {
    if (!phone) return;
    if (preview?.background) preloadImage(detailBackdropUrl(preview.background, true));
    prefetchMeta(type, id);
  }, [phone, type, id, preview?.background]);
  useEffect(() => {
    if (ready) return;
    const frame = requestAnimationFrame(() => startTransition(() => setReady(true)));
    return () => cancelAnimationFrame(frame);
  }, [ready]);
  if (!ready) return DETAIL_LOADING;
  return (
    <Suspense fallback={DETAIL_LOADING}>
      <LazyDetail type={type} id={id} preview={preview} episode={episode} season={season} />
    </Suspense>
  );
}

function SettingsRoute({ page }: { page?: string }) {
  const { stack, back, tab } = useRouter();
  const done = useRef(false);
  useEffect(() => {
    if (done.current) return;
    done.current = true;
    openSettings(page);
    if (stack.length > 1) back();
    else tab({ name: "home" });
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return null;
}

/** Mounts SignOutDialog only when sign-out is actually blocked so Base UI Dialog never loads on cold start. */
function LazySignOutDialog() {
  const everBlocked = useEverMounted(useAccount().signOutBlocked !== null);
  if (!everBlocked) return null;
  return (
    <Suspense fallback={null}>
      <LazySignOutDialogInner />
    </Suspense>
  );
}

/** Runs after sibling LazyPinHostInner's effects (which call setPinAsker) have committed. */
function PinHostReady({ onReady }: { onReady: () => void }) {
  useEffect(() => {
    onReady();
  }, [onReady]);
  return null;
}

/**
 * Registers a lightweight PIN asker at boot and loads PinHost (plus FamilyTray, Base UI Dialog, and
 * phone family-settings CSS) only when a PIN prompt is actually requested.
 */
function LazyPinHost() {
  const [mounted, setMounted] = useState(false);
  const readyRef = useRef<{ promise: Promise<void>; resolve: () => void } | null>(null);
  const onReady = useCallback(() => {
    readyRef.current?.resolve();
  }, []);

  useEffect(() => {
    let alive = true;
    const stub = async (request: PinRequest): Promise<PinAnswer> => {
      if (!alive) return null;
      if (!readyRef.current) {
        let resolve!: () => void;
        const promise = new Promise<void>((r) => {
          resolve = r;
        });
        readyRef.current = { promise, resolve };
      }
      setMounted(true);
      await readyRef.current.promise;
      if (!alive) return null;
      return askPin(request);
    };
    const unregister = setPinAsker(stub);
    return () => {
      alive = false;
      readyRef.current?.resolve();
      unregister();
    };
  }, []);

  if (!mounted) return null;
  return (
    <Suspense fallback={null}>
      <LazyPinHostInner />
      <PinHostReady onReady={onReady} />
    </Suspense>
  );
}

/**
 * Sign-in and profile picking come before the app itself; sign-out may stop to ask over any of them.
 * Accent, colour scheme, font, card size, spoiler flags and reduced motion sync onto `<html>` before
 * paint so AuthScreen, OnboardingScreen, ProfilesScreen, SignOutDialog, PinHost and portalled menus
 * all receive the user's preferences on frame 0.
 */
export function App() {
  const tv = useTvMode();
  const desk = useDeskUi();
  const { data: settings } = useSettings();
  const scheme = tv ? "dark" : resolveScheme(settings?.colorScheme, useSystemPrefersLight());
  const nativeFrame = isDesktop && os === "windows" && desk;

  useLayoutEffect(() => {
    if (!nativeFrame) return;
    const html = document.documentElement;
    html.dataset.nativeFrame = "";
    void appWindow.setDecorations(true).catch(() => delete html.dataset.nativeFrame);
    return () => (delete html.dataset.nativeFrame, void appWindow.setDecorations(false).catch(() => {}));
  }, [nativeFrame]);

  useEffect(() => {
    if (!isDesktop) return;
    const root = document.documentElement;
    let alive = true;
    let timer = 0;
    const readNow = () =>
      void appWindow.isFullscreen().then((fs) => {
        if (!alive) return;
        if (fs) root.dataset.fullscreen = "";
        else delete root.dataset.fullscreen;
      }).catch(() => {});
    const read = () => !timer && (timer = window.setTimeout(() => ((timer = 0), readNow()), 100));
    readNow();
    window.addEventListener("resize", read);
    const unlisten = appWindow.onResized(read).catch(() => () => {});
    return () => {
      alive = false;
      clearTimeout(timer);
      window.removeEventListener("resize", read);
      void unlisten.then((fn) => fn());
    };
  }, []);

  useLayoutEffect(() => {
    const font = uiFontOf(settings?.uiFont);
    document.documentElement.dataset.font = font;
    if (font === "inter") void import("@fontsource-variable/inter/opsz.css");
  }, [settings?.uiFont]);
  useLayoutEffect(() => {
    if (!settings) return;
    const root = document.documentElement;
    applyAccent(resolveAccent(settings), scheme, root);
    root.dataset.cardSize = settings.cardSize ?? "medium";
    root.dataset.reduceMotion = settings.reduceMotion ?? "system";
    root.dataset.hideThumbs = String(!!settings.hideEpisodeThumbs);
    root.dataset.hideOverviews = String(!!settings.hideEpisodeDescriptions);
  }, [settings, scheme]);

  const reduce = settings?.reduceMotion;
  return (
    <MotionConfig reducedMotion={reduce === "on" ? "always" : reduce === "off" ? "never" : "user"}>
      <Gate />
      <ProfileSwitchHost />
      <LazySignOutDialog />
      <LazyPinHost />
    </MotionConfig>
  );
}

function Gate() {
  const { status, profilesView } = useAccount();
  const picker = usePresence(status === "profiles" ? profilesView : null, PROFILES_EXIT_MS);
  const handingOver = picker.leaving && (status === "ready" || status === "guest");
  return (
    <>
      {status !== "profiles" && <GateScreen />}
      {picker.shown && (status === "profiles" || handingOver) && (
        <Suspense fallback={<div className="account-shell" />}>
          <ProfilesScreen initial={picker.shown} leaving={handingOver} />
        </Suspense>
      )}
    </>
  );
}

function GateScreen() {
  const { status, profile } = useAccount();
  const { data: settings, isFetched } = useSettings();
  const tv = useTvMode();
  const phone = useFormFactor().form === "phone";
  const desk = useDeskUi();
  const shell = <div className="account-shell" />;
  switch (status) {
    case "loading":
      return shell;
    case "signed-out":
      return (
        <Suspense fallback={shell}>
          <AuthScreen />
        </Suspense>
      );
    case "onboarding":
      return (
        <Suspense fallback={shell}>
          <OnboardingScreen />
        </Suspense>
      );
    case "profiles":
      return null;
    case "guest":
    case "ready": {
      // Each profile starts on its start page with its own navigation. Wait
      // for settings (a local read) so it doesn't open on Home and then jump.
      if (!isFetched) return shell;
      const initial = startRoute(settings?.startPage);
      if (!phone && !desk && !tv) preloadRoute(initial);
      return (
        // Phone, Desk, and Classic Desktop all keep section pages mounted (content-visibility: hidden)
        // so switching tabs is instant and preserves scroll position and filters.
        <RouterProvider key={profile?.id ?? "guest"} initial={[initial]} keepSections={!tv}>
          <MainApp />
        </RouterProvider>
      );
    }
  }
}

/** Isolated leaf so 1 Hz download polling in useNotifications never re-renders MainApp or the active shell. */
function NotificationsHost() {
  useNotifications();
  return null;
}

/** Isolated leaf so router navigation never re-renders MainApp. */
function AnimeRouteGuard() {
  const animeEnabled = usePref("animeEnabled");
  const { stack, tab } = useRouter();
  const inAnime = rootTab(stack).name === "anime";
  useEffect(() => {
    if (inAnime && !animeEnabled) tab({ name: "home" });
  }, [inAnime, animeEnabled, tab]);
  return null;
}

/** Fires once the active shell inside Suspense has actually loaded and committed its first paint DOM. */
function ShellReady({ onReady }: { onReady: () => void }) {
  useEffect(() => {
    onReady();
  }, [onReady]);
  return null;
}

/** The desktop app or, in TV mode, the 10-foot one — over the same navigation stack. */
function MainApp() {
  const tv = useTvMode();
  // A phone has its own app (src/phone): Netflix's layout and motion over the same pages and navigation.
  const phone = useFormFactor().form === "phone";
  // A computer or tablet gets the same app in its large-screen form (src/desk), unless Settings asks for the classic one.
  const desk = useDeskUi();

  // Wait until the active shell commits inside Suspense before loading deferred CSS and background hosts
  // (Party, DeepLinks, Friends) so they never contend with the active shell's first-paint critical path.
  const [shellCommitted, setShellCommitted] = useState(false);
  const [hostsReady, setHostsReady] = useState(false);
  const onShellReady = useCallback(() => setShellCommitted(true), []);
  useEffect(() => {
    if (!shellCommitted) return;
    let cancelIdle: (() => void) | undefined;
    const frame = requestAnimationFrame(() => {
      loadDeferredStyles();
      cancelIdle = whenIdle(() => setHostsReady(true), 600);
    });
    return () => {
      cancelAnimationFrame(frame);
      cancelIdle?.();
    };
  }, [shellCommitted]);

  // Interface size is this screen's, so it's a device pref.
  const uiScale = usePref("uiScale");

  useEffect(() => {
    const zoom = uiScale > 0 ? uiScale : 1;
    void appWindow.setZoom(zoom).catch(() => {});
    document.documentElement.style.setProperty("--ui-zoom", String(zoom));
  }, [uiScale]);

  // Look for a new version shortly after launch, then every few hours (TV mode too).
  useEffect(() => {
    let gone = false;
    const cancelIdle = whenIdle(() => {
      void Promise.all([import("./lib/updater"), import("./styles/updates.css")])
        .then(([m]) => {
          if (!gone) m.startUpdateChecks();
        })
        .catch(() => {});
    }, 2500);
    return () => {
      gone = true;
      cancelIdle();
    };
  }, []);

  // Warm the player chunk and mpv probe once the app is idle so pressing Play never waits on them.
  useEffect(() => {
    let cancelIdle: (() => void) | undefined;
    const later = window.setTimeout(() => {
      cancelIdle = whenIdle(() => {
        void queryClient.prefetchQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity }).catch(() => {});
        if (canPreloadChunks()) void import("./screens/Player").catch(() => {});
      }, 5000);
    }, 4000);
    return () => {
      window.clearTimeout(later);
      cancelIdle?.();
    };
  }, []);

  // The webview's own right-click menu (Save image as, Copy image link…) has no
  // place in the app. Titles open their own options instead (CardMenu); text
  // fields and selected text keep the native one for copy and paste.
  useEffect(() => {
    const onMenu = (e: MouseEvent) => {
      if (e.defaultPrevented) return;
      const t = e.target instanceof Element ? e.target : null;
      if (t?.closest("input, textarea, [contenteditable=''], [contenteditable='true']") || window.getSelection()?.toString().trim()) return;
      e.preventDefault();
    };
    document.addEventListener("contextmenu", onMenu);
    return () => document.removeEventListener("contextmenu", onMenu);
  }, []);
  useEffect(() => (longPressMenus ? onLongPress((held) => openContextMenu(held)) : undefined), []);
  useEffect(() => guardTaps(), []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || actionFor(e, "app") !== "toggleTv") return;
      e.preventDefault();
      setTvMode(!isTvMode());
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <>
      <Suspense fallback={null}>
        {tv ? (
          <TvApp />
        ) : phone ? (
          <LazyPhoneApp Screen={Screen} />
        ) : desk ? (
          <LazyDeskApp Screen={Screen} Settings={LazySettingsOverlay} />
        ) : (
          <LazyDesktopApp Screen={Screen} Settings={LazySettingsOverlay} />
        )}
        <ShellReady onReady={onShellReady} />
      </Suspense>
      <NotificationsHost />
      <AnimeRouteGuard />
      {shellCommitted && (
        <Suspense fallback={null}>
          <ErrorBoundary where="deep links" quiet>
            <LazyDeepLinks tv={tv} />
          </ErrorBoundary>
        </Suspense>
      )}
      {hostsReady && (
        <Suspense fallback={null}>
          <ErrorBoundary where="party host" quiet>
            <LazyPartyHost />
          </ErrorBoundary>
          <ErrorBoundary where="friends host" quiet>
            <LazyFriendsHost />
          </ErrorBoundary>
        </Suspense>
      )}
    </>
  );
}

function startRoute(page: SettingsT["startPage"] | undefined): Route {
  if (page === "library") return { name: "library" };
  if (page === "movies") return { name: "discover", type: "movie" };
  if (page === "series") return { name: "discover", type: "series" };
  if (page === "anime" && getPrefs().animeEnabled) return { name: "anime" };
  return { name: "home" };
}

function LazySettingsOverlay() {
  const opened = useEverMounted(useSettingsOverlay().open);
  const phone = useFormFactor().form === "phone";
  useEffect(() => {
    if (!phone && canPreloadChunks()) return whenIdle(() => void SettingsOverlay.preload().catch(() => {}), 1500);
  }, [phone]);
  return opened && !phone ? <Suspense fallback={null}><SettingsOverlay /></Suspense> : null;
}
