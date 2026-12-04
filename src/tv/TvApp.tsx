import { memo, useCallback, useEffect, useRef, useState } from "react";
import "../styles/account.css";
import "../styles/anime.css";
import "../styles/detail.css";
import "../styles/screens.css";
import "../styles/title/episode-ratings.css";
import "../styles/tv.css";
import { HiddenTitleToast } from "../components/HiddenTitleToast";
import { ArrowLeft, Desktop } from "../components/icons";
import { PlayerLayer, usePlayerLayer } from "../components/PlayerLayer";
import { ShellNoticeToasts, shellCardAttrs } from "../components/shared/shell";
import { TrailerHost } from "../components/Trailer";
import { ErrorBoundary } from "../components/ui/ErrorBoundary";
import { useFriendsOpen } from "../lib/friends";
import { useSettings } from "../lib/net";
import { useJoinPartyOpen, usePartyMenuOpen } from "../lib/party";
import { leaveApp, systemBack } from "../lib/platform";
import { rootTab, useRouter, type Route } from "../lib/router";
import { actionFor, shortcutText } from "../lib/settings";
import { dismissDepth, dismissTop, onDismissed, pressEscape, useSystemBack } from "../lib/ui";
import { TV_ACTION_EVENT, type TvAction } from "./gamepad";
import { markHeldMove } from "./held";
import { PageActive } from "./shell";
import { playSound } from "./sounds";
import { activeScope, focusEl, focusWhenReady, installFocusMemory, installPointerFocus, KEY_DIRS, landingIn, move, ownsArrows } from "./spatial";
import { TvAnime, TvAnimeDetail } from "./TvAnime";
import { TvCalendar } from "./TvCalendar";
import { TvCardMenuHost, useCardMenuOpen } from "./TvCardMenu";
import { ControllerToast, TvHints, TvMenu, TvNav, sameTab, useTvTabs } from "./TvChrome";
import { TvDetail } from "./TvDetail";
import { TvDownloads } from "./TvDownloads";
import { TvFriendsPanel } from "./TvFriends";
import { TvJoinParty } from "./TvJoinParty";
import { setTvMode } from "./tvMode";
import { TvPartyMenu } from "./TvPartyMenu";
import { TvPerson } from "./TvPerson";
import { TvDiscover, TvHome, TvLibrary, TvSearch } from "./TvScreens";
import { TvSettings } from "./TvSettings";

const TvScreen = memo(function TvScreen({ route }: { route: Route }) {
  switch (route.name) {
    case "home": return <TvHome />;
    case "discover": return <TvDiscover type={route.type} catalog={route.catalog} genre={route.genre} />;
    case "library-collection": return route.view === "downloads" ? <TvDownloads /> : <TvLibrary />;
    case "library":
    case "playlist": return <TvLibrary />;
    case "calendar": return <TvCalendar />;
    case "search": return <TvSearch />;
    case "settings": return <TvSettings page={route.page} />;
    case "detail": return <TvDetail type={route.type} id={route.id} preview={route.preview} entry={route.entry} />;
    case "player": return null;
    case "anime":
    case "anime-schedule":
    case "anime-browse": return <TvAnime />;
    case "anime-detail": return <TvAnimeDetail id={route.id} />;
    case "person": return <TvPerson id={route.id} name={route.title} />;
  }
});

const CURSOR_IDLE_MS = 2500;

export function TvApp() {
  const { stack, current, back, tab } = useRouter();
  const { playing, player, leaving } = usePlayerLayer(current);
  const pages = stack.filter((e) => e.route.name !== "player");
  const topPage = pages[pages.length - 1];
  const atRoot = pages.length === 1;
  const activeTab = rootTab(stack);
  const [menuOpen, setMenuOpen] = useState(false);
  const cardMenuOpen = useCardMenuOpen();
  const appRef = useRef<HTMLDivElement>(null);
  const pageEls = useRef(new Map<number, HTMLElement>());
  const { data: settings } = useSettings();
  const tabs = useTvTabs();
  const joinPartyOpen = useJoinPartyOpen();
  const partyMenuOpen = usePartyMenuOpen();
  const friendsOpen = useFriendsOpen();

  useEffect(installFocusMemory, []);
  useEffect(installPointerFocus, []);
  useSystemBack(() => {
    const onlyMenu = menuOpen && dismissDepth() === 1 && !playing && stack.length === 1 && activeTab.name === "home";
    if (onlyMenu && systemBack === "button") void leaveApp();
    else pressEscape();
  });
  useEffect(() => {
    const t = setTimeout(() => playSound("startup"), 300);
    return () => clearTimeout(t);
  }, []);

  const goBack = useCallback(() => (stack.length > 1 ? back() : activeTab.name !== "home" ? tab({ name: "home" }) : setMenuOpen(true)), [stack.length, back, tab, activeTab]);

  useEffect(() => {
    if (playing) return;
    const offDismissed = onDismissed(() => playSound("back"));
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      const dir = KEY_DIRS[e.key];
      if (dir) {
        if (ownsArrows(e.target)) return;
        e.preventDefault();
        if (e.repeat) markHeldMove();
        return playSound(move(dir) ? "move" : "edge");
      }
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
      if (e.key === "Enter" && !typing && e.target !== document.body) return playSound("select");
      if (e.key === "Escape" || e.key === "GoBack" || e.key === "BrowserBack" || (e.key === "Backspace" && !typing)) {
        e.preventDefault();
        if (!dismissTop()) (playSound("back"), goBack());
        return;
      }
      if (!typing && actionFor(e, "app") === "search") (e.preventDefault(), tab({ name: "search" }));
    };
    window.addEventListener("keydown", onKey);
    return () => (offDismissed(), window.removeEventListener("keydown", onKey));
  }, [playing, goBack, tab]);

  useEffect(() => {
    if (playing || cardMenuOpen) return;
    const onAction = (e: Event) => {
      const action = (e as CustomEvent<TvAction>).detail;
      if (action === "menu") {
        if (dismissDepth() > 0 && !menuOpen) return;
        playSound(menuOpen ? "back" : "select");
        return setMenuOpen((o) => !o);
      }
      if (menuOpen || !atRoot || dismissDepth() > 0) return;
      if (action === "search") return activeTab.name !== "search" ? (playSound("move"), tab({ name: "search" })) : undefined;
      const i = tabs.findIndex((t) => sameTab(t.route, activeTab));
      const j = Math.min(tabs.length - 1, Math.max(0, i + (action === "nextTab" ? 1 : -1)));
      playSound(j !== i ? "move" : "edge");
      if (j !== i) tab(tabs[j].route);
    };
    window.addEventListener(TV_ACTION_EVENT, onAction);
    return () => window.removeEventListener(TV_ACTION_EVENT, onAction);
  }, [playing, menuOpen, cardMenuOpen, atRoot, tab, activeTab, tabs]);

  useEffect(() => (!playing && !menuOpen ? focusWhenReady(pageEls.current.get(topPage.key) ?? null, { respectKeep: true }) : undefined), [topPage.key, playing, menuOpen]);

  const playingRef = useRef(!!playing);
  playingRef.current = !!playing;
  useEffect(() => {
    const onFocusOut = (e: FocusEvent) =>
      !e.relatedTarget &&
      requestAnimationFrame(() => {
        if (playingRef.current || (document.activeElement && document.activeElement !== document.body)) return;
        const scope = activeScope();
        const target = scope && landingIn(scope);
        if (target) focusEl(target, false);
      });
    document.addEventListener("focusout", onFocusOut);
    return () => document.removeEventListener("focusout", onFocusOut);
  }, []);

  useEffect(() => {
    let t = 0;
    let hidden = true;
    const setHidden = (next: boolean) => {
      if (hidden === next) return;
      hidden = next;
      if (appRef.current) appRef.current.dataset.cursor = next ? "hidden" : "shown";
    };
    const onMove = () => (setHidden(false), window.clearTimeout(t), (t = window.setTimeout(() => setHidden(true), CURSOR_IDLE_MS)));
    const onKey = () => setHidden(true);
    window.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("keydown", onKey);
    return () => (window.clearTimeout(t), window.removeEventListener("pointermove", onMove), window.removeEventListener("keydown", onKey));
  }, []);

  return (
    <div ref={appRef} className="app tv" data-player-leaving={leaving} data-cursor="hidden" {...shellCardAttrs(settings, false)}>
      <main className="main tv-main" data-nav-scope>
        {pages.map((entry) => {
          const isTop = entry === topPage;
          return (
            <section
              key={entry.key}
              ref={(el) => void (el ? pageEls.current.set(entry.key, el) : pageEls.current.delete(entry.key))}
              className={entry.route.name === "detail" ? "tv-page tv-page-pushed" : "tv-page"}
              data-nav-memory
              data-nav-home={(isTop && !playing) || undefined}
              data-active={isTop && !playing}
              data-under-player={(isTop && !!player) || undefined}
              inert={!isTop || !!playing}
            >
              <PageActive.Provider value={isTop && !playing && !menuOpen && !cardMenuOpen}>
                <ErrorBoundary where={`tv page ${entry.route.name}`} variant="tv"><TvScreen route={entry.route} /></ErrorBoundary>
              </PageActive.Provider>
            </section>
          );
        })}
        {atRoot && <TvNav onMenu={() => setMenuOpen(true)} />}
        {!atRoot && !playing && !menuOpen && (
          <button className="tv-back" tabIndex={-1} aria-label="Back" onClick={() => !dismissTop() && (playSound("back"), goBack())}>
            <ArrowLeft size={20} />
            Back
          </button>
        )}
        {!playing && <TvCardMenuHost />}
        <TvMenu open={menuOpen} onClose={() => setMenuOpen(false)} />
        {joinPartyOpen && !playing && <TvJoinParty />}
        {partyMenuOpen && !playing && <TvPartyMenu />}
        {friendsOpen && !playing && <TvFriendsPanel />}
        {!playing && <ErrorBoundary where="trailer" variant="tv"><TrailerHost /></ErrorBoundary>}
        <TvHints />
        {!playing && (
          <button className="tv-exit" tabIndex={-1} onClick={() => setTvMode(false)}>
            <Desktop size={20} />
            Exit TV Mode
            {shortcutText("toggleTv") && <kbd>{shortcutText("toggleTv")}</kbd>}
          </button>
        )}
        <ControllerToast tv />
        <ShellNoticeToasts tv />
        <HiddenTitleToast tv />
      </main>
      <PlayerLayer player={player} leaving={leaving} />
    </div>
  );
}
