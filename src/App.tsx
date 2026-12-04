import { memo, startTransition, Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { MotionConfig } from "motion/react";
import { DeepLinks } from "./components/DeepLinks";
import { FriendsHost } from "./components/friends/FriendsHost";
import { PartyHost } from "./components/party/PartyHost";
import { preloadPlayer } from "./components/PlayerLayer";
import { PinHost } from "./components/profileLock/PinHost";
import { useEverMounted } from "./components/shared/shell";
import { SignOutDialog } from "./components/SignOutDialog";
import { DetailPending } from "./components/title/HeroSkeleton";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { useDeskUi } from "./desk/mode";
import { ProfileSwitchHost } from "./desk/ProfileSwitch";
import { useAccount } from "./lib/account";
import { preloadImage, useSettings } from "./lib/net";
import { useNotifications } from "./lib/notifications";
import { appWindow, formFactor, guardTaps, isDesktop, longPressMenus, onLongPress, openContextMenu, os } from "./lib/platform";
import { rootTab, RouterProvider, useRouter, type Route } from "./lib/router";
import { actionFor, getPrefs, openSettings, uiFontOf, usePref, useSettingsOverlay } from "./lib/settings";
import { applyAccent, resolveAccent, resolveScheme, useSystemPrefersLight } from "./lib/theme";
import type { ContentType, MetaPreview, Settings as SettingsT } from "./lib/types";
import { canPreloadChunks, detailBackdropUrl, lazyNamed, useFormFactor, usePresence, whenIdle } from "./lib/ui";
import { startUpdateChecks } from "./lib/updater";
import { PROFILES_EXIT_MS } from "./screens/account/profileHandoff";
import {
  LazyAnime, LazyAnimeBrowse, LazyAnimeDetail, LazyAnimeSchedule, LazyCalendar, LazyDetail,
  LazyDiscover, LazyLibrary, LazyLibraryCollection, LazyLibraryPlaylist, LazyPerson, LazySearch, preloadRoute,
} from "./screens/lazyScreens";
import { isTvMode, setTvMode, useTvMode } from "./tv/tvMode";

const AuthScreen = lazyNamed(() => import("./screens/account/AuthScreen"), "AuthScreen");
const OnboardingScreen = lazyNamed(() => import("./screens/account/OnboardingScreen"), "OnboardingScreen");
const ProfilesScreen = lazyNamed(() => import("./screens/account/ProfilesScreen"), "ProfilesScreen");
const TvApp = lazyNamed(() => import("./tv/TvApp"), "TvApp");
const LazyDeskApp = lazyNamed(() => import("./desk/DeskApp"), "DeskApp");
const LazyPhoneApp = lazyNamed(() => import("./phone/PhoneApp"), "PhoneApp");
const LazyDesktopApp = lazyNamed(() => import("./DesktopApp"), "DesktopApp");
const LazyHome = lazyNamed(() => import("./screens/Home"), "Home");
const SettingsOverlay = lazyNamed(() => import("./components/SettingsOverlay"), "SettingsOverlay");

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

function TitleRoute({ type, id, preview, episode, season }: { type: ContentType; id: string; preview?: MetaPreview; episode?: string; season?: number }) {
  const phone = useFormFactor().form === "phone";
  const [ready, setReady] = useState(!phone);
  useEffect(() => {
    if (phone && preview?.background) preloadImage(detailBackdropUrl(preview.background, true));
  }, [phone, preview?.background]);
  useEffect(() => {
    if (ready) return;
    const frame = requestAnimationFrame(() => startTransition(() => setReady(true)));
    return () => cancelAnimationFrame(frame);
  }, [ready]);
  const loading = <DetailPending />;
  return ready ? <Suspense fallback={loading}><LazyDetail type={type} id={id} preview={preview} episode={episode} season={season} /></Suspense> : loading;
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

  useLayoutEffect(() => void (document.documentElement.dataset.font = uiFontOf(settings?.uiFont)), [settings?.uiFont]);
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
      <SignOutDialog />
      <PinHost />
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
  const phone = useFormFactor().form === "phone";
  const desk = useDeskUi();
  const shell = <div className="account-shell" />;
  if (status === "loading") return shell;
  if (status === "signed-out") return <Suspense fallback={shell}><AuthScreen /></Suspense>;
  if (status === "onboarding") return <Suspense fallback={shell}><OnboardingScreen /></Suspense>;
  if (status === "profiles") return null;
  if (!isFetched) return shell;
  const initial = startRoute(settings?.startPage);
  if (!phone && !desk && !isTvMode()) preloadRoute(initial);
  return <RouterProvider key={profile?.id ?? "guest"} initial={[initial]} keepSections={phone || desk}><MainApp /></RouterProvider>;
}

function MainApp() {
  const tv = useTvMode();
  const phone = useFormFactor().form === "phone";
  const desk = useDeskUi();
  const uiScale = usePref("uiScale");
  const animeEnabled = usePref("animeEnabled");
  const { stack, tab } = useRouter();
  const inAnime = rootTab(stack).name === "anime";
  useNotifications();

  useEffect(() => {
    if (inAnime && !animeEnabled) tab({ name: "home" });
  }, [inAnime, animeEnabled, tab]);

  useEffect(() => {
    const zoom = uiScale > 0 ? uiScale : 1;
    void appWindow.setZoom(zoom).catch(() => {});
    document.documentElement.style.setProperty("--ui-zoom", String(zoom));
  }, [uiScale]);

  useEffect(() => startUpdateChecks(), []);
  useEffect(() => preloadPlayer(), []);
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
        {tv ? <TvApp /> : phone ? <LazyPhoneApp Screen={Screen} /> : desk ? <LazyDeskApp Screen={Screen} Settings={LazySettingsOverlay} /> : <LazyDesktopApp Screen={Screen} Settings={LazySettingsOverlay} />}
      </Suspense>
      <ErrorBoundary where="party host" quiet><PartyHost /></ErrorBoundary>
      <ErrorBoundary where="deep links" quiet><DeepLinks tv={tv} /></ErrorBoundary>
      <ErrorBoundary where="friends host" quiet><FriendsHost /></ErrorBoundary>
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
