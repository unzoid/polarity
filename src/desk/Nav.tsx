import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import logo from "../assets/polarity-white.png";
import { Tip } from "../components/ui/Tooltip";
import { WindowControls } from "../components/WindowControls";
import { addRecentSearch, clearSearchPivot, setSearchText, useSearchActivity, useSearchPivot, useSearchText } from "../lib/catalog";
import { useSettings } from "../lib/net";
import { useRouter, type Entry } from "../lib/router";
import { shortcutText, usePrefs } from "../lib/settings";
import { accentSpectrum, resolveAccent, useAppliedScheme } from "../lib/theme";
import { preloadGlass, useExpandingGlass, useFormFactor, whenIdle } from "../lib/ui";
import { IconSearch } from "../phone/icons";
import { DownloadsButton, Notifications, TvModeButton } from "./Bar";
import type { HomeView } from "./DeskHome";
import { ProfileButton } from "./Profiles";
import { QueueDrawer } from "./QueueDrawer";

export type Chrome = "nav" | "tabs";
export const useChrome = (): Chrome => (useFormFactor().form === "desktop" ? "nav" : "tabs");
export const focusNavSearch = () => window.dispatchEvent(new Event("dk-search"));

/**
 * The bar along the top on a computer, as Netflix's web app has it: the wordmark, the sections as words (the one
 * you're on in a soft pill), then search, Downloads, the bell and your profile. Clear over the page's top; once
 * the page scrolls under it, it takes the page's colour (`--c`, set by DeskApp).
 */
export const NavBar = memo(function NavBar({ root, pages, homeView, onHomeView, z, suspended = false, inert = false }: { root: Entry; pages: Entry[]; homeView: HomeView; onHomeView: (v: HomeView) => void; z: number; suspended?: boolean; inert?: boolean }) {
  const { tab, backTo } = useRouter();
  const { animeEnabled } = usePrefs();
  const { data: settings } = useSettings();
  const at = root.route.name;
  const toRoot = () => pages.length > 1 && backTo(root.key);
  const home = (view: HomeView) => {
    const sameView =
      at === "home" &&
      pages.length === 1 &&
      homeView.kind === view.kind &&
      (view.kind === "all" || (homeView.kind === "type" && view.kind === "type" && homeView.type === view.type));
    if (sameView) {
      document.querySelector<HTMLElement>(".dk-tab-page[data-active='true'] .dk-scroll")?.scrollTo({ top: 0, behavior: "smooth" });
      return;
    }
    onHomeView(view);
    if (at !== "home") tab({ name: "home" });
    else toRoot();
  };
  const section = (name: "anime" | "library" | "calendar") => (at === name ? toRoot() : tab({ name }));
  const topPage = pages[pages.length - 1];
  const pushedRoute = pages.length > 1 && topPage.route.name !== "detail" && topPage.route.name !== "anime-detail" ? topPage.route : null;
  const activeTab = pushedRoute
    ? pushedRoute.name === "discover" ? pushedRoute.type
    : pushedRoute.name === "anime-browse" || pushedRoute.name === "anime-schedule" ? "anime"
    : (pushedRoute.name === "library-collection" && pushedRoute.view !== "downloads") || pushedRoute.name === "playlist" ? "library"
    : null
    : at === "home" ? (homeView.kind === "all" ? "all" : (homeView.type ?? "all")) : at;
  const links = [
    { id: "home", label: "Home", current: activeTab === "all", go: () => home({ kind: "all" }) },
    { id: "series", label: "Shows", current: activeTab === "series", go: () => home({ kind: "type", type: "series" }) },
    { id: "movie", label: "Movies", current: activeTab === "movie", go: () => home({ kind: "type", type: "movie" }) },
    ...(animeEnabled ? [{ id: "anime", label: "Anime", current: activeTab === "anime", go: () => section("anime") }] : []),
    { id: "library", label: "Library", current: activeTab === "library", go: () => section("library") },
    ...(settings?.showCalendar ? [{ id: "calendar", label: "Calendar", current: activeTab === "calendar", go: () => section("calendar") }] : []),
  ];
  return (
    <header className="dk-nav" style={{ zIndex: z } as CSSProperties} inert={inert || undefined} data-tauri-drag-region>
      <div className="dk-nav-blur" aria-hidden />
      <div className="dk-nav-bg" aria-hidden />
      <button type="button" className="dk-nav-logo" aria-label="Polarity, Home" onClick={() => home({ kind: "all" })}>
        <img src={logo} alt="" draggable={false} />
      </button>
      <nav className="dk-nav-links" aria-label="Sections">
        {links.map((l) => (
          <button key={l.id} type="button" className="dk-nav-link" aria-current={l.current ? "page" : undefined} onClick={l.go}>{l.label}</button>
        ))}
      </nav>
      <span className="dk-flex" data-tauri-drag-region />
      <div className="dk-nav-actions">
        <NavSearch onSearch={at === "search"} suspended={suspended} />
        <QueueDrawer />
        <DownloadsButton />
        <Notifications />
        <TvModeButton />
        <ProfileButton />
        <WindowControls />
      </div>
    </header>
  );
});

export function NavSearch({ onSearch, suspended = false }: { onSearch: boolean; suspended?: boolean }) {
  const text = useSearchText();
  const pivot = useSearchPivot();
  const activity = useSearchActivity();
  const { data: settings } = useSettings();
  const accent = settings ? resolveAccent(settings) : "#5E5CE6";
  const spectrumStyle = useMemo(() => {
    const [sp1, sp2, sp3] = accentSpectrum(accent);
    return { "--sp-1": sp1, "--sp-2": sp2, "--sp-3": sp3 } as CSSProperties;
  }, [accent]);
  const { tab } = useRouter();
  const input = useRef<HTMLInputElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const innerRef = useRef<HTMLDivElement>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(onSearch || !!text || !!pivot);
  const shown = open || onSearch || !!text || !!pivot;
  const hasQuery = shown && (!!text.trim() || !!pivot);
  const phase = hasQuery ? activity.phase : "idle";
  const showDoneRing = phase === "settled" && activity.doneSeq > 0;
  const canClear = shown && (!!text || !!pivot || onSearch);
  const appearance = useAppliedScheme();
  useExpandingGlass(wrap, {
    open: shown,
    suspended,
    appearance,
    material: "regular",
    tintAmount: "clear",
    specular: true,
    adaptive: true,
    radius: "capsule",
    root: () => wrap.current?.closest<HTMLElement>(".dk-main") ?? document.body,
    closedWidth: () => btnRef.current?.offsetWidth || wrap.current?.offsetHeight || 40,
    onFrame: ({ progress, x }) => {
      if (innerRef.current) innerRef.current.style.clipPath = `inset(0 0 0 ${x}px round 999px)`;
      if (btnRef.current) btnRef.current.style.transform = `translateX(${x}px)`;
      if (input.current) input.current.style.opacity = String(Math.min(1, Math.max(0, (progress - 0.35) / 0.65)));
    },
    onReset: () => {
      if (innerRef.current) innerRef.current.style.clipPath = "";
      if (btnRef.current) btnRef.current.style.transform = "";
      if (input.current) input.current.style.opacity = "";
    },
  });
  useEffect(() => whenIdle(preloadGlass, 800), []);
  useEffect(() => {
    const focus = () => { setOpen(true); requestAnimationFrame(() => input.current?.focus()); };
    window.addEventListener("dk-search", focus);
    return () => window.removeEventListener("dk-search", focus);
  }, []);
  useEffect(() => {
    if (onSearch) {
      setOpen(true);
      input.current?.focus({ preventScroll: true });
    } else if (!text && !pivot) {
      setOpen(false);
    }
  }, [onSearch, text, pivot]);
  const leave = () => {
    setSearchText("");
    clearSearchPivot();
    setOpen(false);
    input.current?.blur();
    if (onSearch) tab({ name: "home" });
  };
  const placeholder = pivot?.anchorTitle
    ? `Refine like ${pivot.anchorTitle}…`
    : "Titles, vibes, or describe a plot…";
  return (
    <div
      ref={wrap}
      className="dk-nav-search"
      data-open={shown || undefined}
      data-phase={phase !== "idle" ? phase : undefined}
      style={spectrumStyle}
    >
      {phase === "searching" && <span className="dk-search-beam" data-lg-ignore="" aria-hidden />}
      {showDoneRing && (
        <span key={activity.doneSeq} className="dk-search-done-ring" data-lg-ignore="" aria-hidden />
      )}
      <div ref={innerRef} className="dk-nav-search-inner" data-lg-ignore="">
        <Tip content="Search" shortcut={shortcutText("search")} side="bottom" disabled={shown}>
          <button
            ref={btnRef}
            type="button" className="dk-nav-search-btn" aria-label={shown ? "Focus search" : "Search"} aria-expanded={shown}
            onPointerEnter={preloadGlass}
            onFocus={preloadGlass}
            onClick={() => {
              if (!shown) { setOpen(true); tab({ name: "search" }); requestAnimationFrame(() => input.current?.focus()); }
              else input.current?.focus();
            }}
          >
            <IconSearch size={22} stroke={2} />
          </button>
        </Tip>
        <input
          ref={input}
          type="search"
          aria-label="Search"
          autoComplete="off"
          spellCheck={false}
          placeholder={placeholder}
          tabIndex={shown ? 0 : -1}
          value={text}
          onChange={(e) => {
            setSearchText(e.target.value);
            if (e.target.value.trim() && !onSearch) tab({ name: "search" });
          }}
          onBlur={(e) => {
            if (!text && !pivot && !onSearch && !wrap.current?.contains(e.relatedTarget as Node | null)) setOpen(false);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              const q = text.trim();
              if (q) addRecentSearch(q);
              const firstHit = document.querySelector<HTMLElement>(".dk-search .dk-poster, .dk-search .dk-search-person");
              if (firstHit) {
                e.preventDefault();
                firstHit.focus();
              }
              return;
            }
            if (e.key !== "Escape") return;
            e.preventDefault();
            if (text) setSearchText("");
            else if (pivot) clearSearchPivot();
            else leave();
          }}
        />
        <Tip content="Close search" shortcut="Esc" side="bottom" disabled={!canClear}>
          <button
            type="button"
            className="dk-nav-search-clear"
            aria-label="Close search"
            tabIndex={canClear ? 0 : -1}
            data-visible={canClear ? "" : undefined}
            onPointerDown={(e) => e.preventDefault()}
            onClick={leave}
          >
            <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
              <path d="M2 2l10 10M12 2L2 12" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
            </svg>
          </button>
        </Tip>
      </div>
    </div>
  );
}
