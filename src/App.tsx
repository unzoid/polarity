import { memo, startTransition, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { MotionConfig } from "motion/react";
import { actionFor, getPrefs, openSettings, uiFontOf, usePref, useSettingsOverlay } from "./lib/settings";
import type { Settings as SettingsT } from "./lib/types";
import { api } from "./lib/api";
import { keys, prefetchMeta, preloadImage, queryClient, useSettings } from "./lib/net";
import { rootTab, RouterProvider, useRouter, type Route } from "./lib/router";
import {
  LazyAnime,
  LazyAnimeBrowse,
  LazyAnimeDetail,
  LazyAnimeSchedule,
  LazyCalendar,
  LazyDetail,
  LazyDiscover,
  LazyHome,
  LazyLibrary,
  LazyLibraryCollection,
  LazyLibraryPlaylist,
  LazyPerson,
  LazySearch,
  preloadRoute,
} from "./screens/lazyScreens";
import { useAccount } from "./lib/account";
import { askPin, setPinAsker, type PinAnswer, type PinRequest } from "./lib/account/unlock";
import { useNotifications } from "./lib/notifications";
import { isTvMode, setTvMode, useTvMode } from "./tv/tvMode";
import {
  detailBackdropUrl,
  canPreloadChunks,
  lazyNamed,
  useFormFactor,
  usePresence,
  whenIdle,
} from "./lib/ui";
import { PROFILES_EXIT_MS } from "./screens/account/profileHandoff";
import { appWindow, formFactor, guardTaps, isDesktop, longPressMenus, onLongPress, openContextMenu, os } from "./lib/platform";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { ProfileSwitchHost } from "./desk/ProfileSwitch";
import { useDeskUi } from "./desk/mode";
import type { ContentType, MetaPreview } from "./lib/types";
import { applyAccent, resolveAccent, resolveScheme, useSystemPrefersLight } from "./lib/theme";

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
  // TV mode stays behind its own Suspense boundary (as before) so initial focus lands on Continue Watching cleanly.
  if (isTvMode()) return;
  if (formFactor().form === "phone") return LazyPhoneApp.preload().catch(() => {});
  if (!getPrefs().classicDesktop) return LazyDeskApp.preload().catch(() => {});
  return Promise.all([LazyDesktopApp.preload(), LazyHome.preload()]).catch(() => {});
}

/** A page. Its route never changes for its entry, so a change of motion or player around it doesn't render it again. */
const Screen = memo(function Screen({ route }: { route: Route }) {
  switch (route.name) {
    case "home":
      return (
        <Suspense fallback={null}>
          <LazyHome />
        </Suspense>
      );
    case "discover":
      return (
        <Suspense fallback={null}>
          <LazyDiscover type={route.type} catalog={route.catalog} genre={route.genre} addon={route.addon} />
        </Suspense>
      );
    case "library":
      return (
        <Suspense fallback={null}>
          <LazyLibrary />
        </Suspense>
      );
    case "library-collection":
      return (
        <Suspense fallback={null}>
          <LazyLibraryCollection view={route.view} />
        </Suspense>
      );
    case "playlist":
      return (
        <Suspense fallback={null}>
          <LazyLibraryPlaylist id={route.id} fresh={!!route.fresh} />
        </Suspense>
      );
    case "calendar":
      return (
        <Suspense fallback={null}>
          <LazyCalendar />
        </Suspense>
      );
    case "search":
      return (
        <Suspense fallback={null}>
          <LazySearch />
        </Suspense>
      );
    case "settings":
      return <SettingsRoute page={route.page} />;
    case "detail":
      return <TitleRoute type={route.type} id={route.id} preview={route.preview} episode={route.episode} season={route.season} />;
    case "anime":
      return (
        <Suspense fallback={null}>
          <LazyAnime />
        </Suspense>
      );
    case "anime-detail":
      return (
        <Suspense fallback={null}>
          <LazyAnimeDetail id={route.id} preview={route.preview} />
        </Suspense>
      );
    case "anime-schedule":
      return (
        <Suspense fallback={null}>
          <LazyAnimeSchedule />
        </Suspense>
      );
    case "anime-browse":
      return (
        <Suspense fallback={null}>
          <LazyAnimeBrowse />
        </Suspense>
      );
    case "person":
      return (
        <Suspense fallback={null}>
          <LazyPerson id={route.id} name={route.title} />
        </Suspense>
      );
    case "player":
      return null; // rendered as a full-window layer below
  }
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

/**
 * Desktop settings are an overlay, not a screen. The settings route only comes from TV (switching to desktop on
 * TV's settings screen): open the overlay on that page and step off the route.
 */
function SettingsRoute({ page }: { page?: string }) {
  const { stack, back, tab } = useRouter();
  const done = useRef(false); // StrictMode runs the effect twice; leave the route once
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
  const blocked = useAccount().signOutBlocked !== null;
  const [everBlocked, setEverBlocked] = useState(blocked);
  if (blocked && !everBlocked) setEverBlocked(true);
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
  const prefersLight = useSystemPrefersLight();
  const scheme = tv ? "dark" : resolveScheme(settings?.colorScheme, prefersLight);

  // On Windows, the desk layout keeps the system's native title bar across the entire app
  // (Sign In, Who's watching? / Manage Profiles, and DeskApp) so in-app window buttons never
  // reappear when switching profiles. Classic desktop and TV mode keep a frameless window.
  const nativeFrame = isDesktop && os === "windows" && desk;
  useLayoutEffect(() => {
    if (!nativeFrame) return;
    const html = document.documentElement;
    html.dataset.nativeFrame = "";
    void appWindow.setDecorations(true).catch(() => delete html.dataset.nativeFrame);
    return () => {
      delete html.dataset.nativeFrame;
      void appWindow.setDecorations(false).catch(() => {});
    };
  }, [nativeFrame]);

  // Fullscreen, on the root: macOS hides the traffic lights then, so the bars stop making room for them (shell.css).
  // Kept on App (not MainApp) so Sign In, Onboarding and Profiles also track fullscreen transitions.
  useEffect(() => {
    if (!isDesktop) return;
    const root = document.documentElement;
    let alive = true;
    let timer = 0;
    const readNow = () =>
      void appWindow
        .isFullscreen()
        .then((fs) => {
          if (!alive) return;
          if (fs) root.dataset.fullscreen = "";
          else delete root.dataset.fullscreen;
        })
        .catch(() => {});
    const read = () => {
      if (timer) return;
      timer = window.setTimeout(() => {
        timer = 0;
        readNow();
      }, 100);
    };
    readNow();
    window.addEventListener("resize", read);
    const unlisten = appWindow.onResized(read).catch(() => () => {});
    return () => {
      alive = false;
      if (timer) clearTimeout(timer);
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
  // Going in from the profile screen, it stays on top of the app a moment to hand over (ProfilesScreen).
  // Anywhere else (signing out) it goes at once.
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

/** What the account's status shows, but the profile screen (Gate keeps that one in its own place). */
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
    // The page's zoom, for what has to stay put on screen whatever it is: room for macOS's traffic lights (shell.css).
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
      if (t?.closest("input, textarea, [contenteditable=''], [contenteditable='true']")) return;
      if (window.getSelection()?.toString().trim()) return;
      e.preventDefault();
    };
    document.addEventListener("contextmenu", onMenu);
    return () => document.removeEventListener("contextmenu", onMenu);
  }, []);

  // iOS sends no contextmenu for a finger held down: a long press on a title opens its options all the same.
  useEffect(() => (longPressMenus ? onLongPress((held) => openContextMenu(held)) : undefined), []);
  // A touch that scrolled, or stopped a list gliding after a fling, opens nothing (#459).
  useEffect(() => guardTaps(), []);

  // Switching modes works from anywhere, the player included (Settings → Controls to rebind).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (actionFor(e, "app") !== "toggleTv") return;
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
      {hostsReady && (
        <Suspense fallback={null}>
          <ErrorBoundary where="party host" quiet>
            <LazyPartyHost />
          </ErrorBoundary>
          <ErrorBoundary where="deep links" quiet>
            <LazyDeepLinks tv={tv} />
          </ErrorBoundary>
          <ErrorBoundary where="friends host" quiet>
            <LazyFriendsHost />
          </ErrorBoundary>
        </Suspense>
      )}
    </>
  );
}

/** Settings → Browsing → "Open the app on". */
function startRoute(page: SettingsT["startPage"] | undefined): Route {
  switch (page) {
    case "library":
      return { name: "library" };
    case "movies":
      return { name: "discover", type: "movie" };
    case "series":
      return { name: "discover", type: "series" };
    case "anime":
      return getPrefs().animeEnabled ? { name: "anime" } : { name: "home" };
    default:
      return { name: "home" };
  }
}

/** The Settings window, loaded the first time it opens, then kept (it animates its own closing). */
function LazySettingsOverlay() {
  const { open } = useSettingsOverlay();
  const [opened, setOpened] = useState(open);
  if (open && !opened) setOpened(true);
  // A phone's Settings is a view of the profile sheet (ProfileMenu.tsx), not a window of its own.
  const phone = useFormFactor().form === "phone";
  // Warm Settings when the main thread goes idle so first-paint work finishes cleanly before pulling its chunk.
  useEffect(() => {
    if (phone || !canPreloadChunks()) return;
    return whenIdle(() => void SettingsOverlay.preload().catch(() => {}), 1500);
  }, [phone]);
  if (!opened || phone) return null;
  return (
    <Suspense fallback={null}>
      <SettingsOverlay />
    </Suspense>
  );
}
