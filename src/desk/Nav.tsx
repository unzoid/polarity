import { useEffect, useRef, useState, type CSSProperties } from "react";
import logo from "../assets/polarity-white.png";
import { EdgeBlur } from "../components/EdgeBlur";
import { Tip } from "../components/ui/Tooltip";
import { WindowControls } from "../components/WindowControls";
import { setSearchText, useSearchActivity, useSearchText } from "../lib/catalog";
import { useSettings } from "../lib/net";
import { useRouter, type Entry } from "../lib/router";
import { shortcutText, usePrefs } from "../lib/settings";
import { accentSpectrum, resolveAccent } from "../lib/theme";
import { useFormFactor } from "../lib/ui";
import { IconSearch } from "../phone/icons";
import { DownloadsButton, Notifications, TvModeButton } from "./Bar";
import type { HomeView } from "./DeskHome";
import { ProfileButton } from "./Profiles";

export type Chrome = "nav" | "tabs";
export const useChrome = (): Chrome => (useFormFactor().form === "desktop" ? "nav" : "tabs");
export const focusNavSearch = () => window.dispatchEvent(new Event("dk-search"));

export function NavBar({ root, pages, homeView, onHomeView, z }: { root: Entry; pages: Entry[]; homeView: HomeView; onHomeView: (v: HomeView) => void; z: number }) {
  const { tab, backTo } = useRouter();
  const { animeEnabled } = usePrefs();
  const { data: settings } = useSettings();
  const at = root.route.name;
  const toRoot = () => pages.length > 1 && backTo(root.key);
  const home = (view: HomeView) => {
    onHomeView(view);
    if (at !== "home") tab({ name: "home" });
    else toRoot();
    if (at === "home" && pages.length === 1) document.querySelector<HTMLElement>(".dk-tab-page[data-active='true'] .dk-scroll")?.scrollTo({ top: 0 });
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
    <header className="dk-nav" style={{ zIndex: z } as CSSProperties} data-tauri-drag-region>
      <EdgeBlur className="dk-nav-blur" edge="top" layers={6} step={3} curve={1.25} />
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
        <NavSearch onSearch={at === "search"} />
        <DownloadsButton />
        <Notifications />
        <TvModeButton />
        <ProfileButton />
        <WindowControls />
      </div>
    </header>
  );
}

function NavSearch({ onSearch }: { onSearch: boolean }) {
  const text = useSearchText();
  const activity = useSearchActivity();
  const { data: settings } = useSettings();
  const [sp1, sp2, sp3] = accentSpectrum(settings ? resolveAccent(settings) : "#5E5CE6");
  const { tab } = useRouter();
  const input = useRef<HTMLInputElement>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(onSearch || !!text);
  const shown = open || onSearch || !!text;
  const phase = shown && !!text.trim() ? activity.phase : "idle";
  const canClear = shown && (!!text || onSearch);

  useEffect(() => {
    const focus = () => { setOpen(true); requestAnimationFrame(() => input.current?.focus()); };
    window.addEventListener("dk-search", focus);
    return () => window.removeEventListener("dk-search", focus);
  }, []);
  useEffect(() => {
    if (onSearch) { setOpen(true); input.current?.focus({ preventScroll: true }); }
    else if (!text) setOpen(false);
  }, [onSearch, text]);

  const leave = () => {
    setSearchText("");
    setOpen(false);
    input.current?.blur();
    if (onSearch) tab({ name: "home" });
  };

  return (
    <div ref={wrap} className="dk-nav-search" data-open={shown || undefined} data-phase={phase !== "idle" ? phase : undefined} style={{ "--sp-1": sp1, "--sp-2": sp2, "--sp-3": sp3 } as CSSProperties}>
      <span className="dk-search-beam" aria-hidden />
      {phase === "settled" && activity.doneSeq > 0 && <span key={activity.doneSeq} className="dk-search-done-ring" aria-hidden />}
      <Tip content="Search" shortcut={shortcutText("search")} side="bottom" disabled={shown}>
        <button
          type="button" className="dk-nav-search-btn" aria-label={shown ? "Focus search" : "Search"} aria-expanded={shown}
          onClick={() => {
            if (!shown) { setOpen(true); tab({ name: "search" }); requestAnimationFrame(() => input.current?.focus()); }
            else input.current?.focus();
          }}
        >
          <IconSearch size={22} stroke={2} />
        </button>
      </Tip>
      <input
        ref={input} type="search" aria-label="Search" autoComplete="off" spellCheck={false}
        placeholder="Titles, vibes, or describe a plot…" tabIndex={shown ? 0 : -1} value={text}
        onChange={(e) => { setSearchText(e.target.value); if (e.target.value.trim() && !onSearch) tab({ name: "search" }); }}
        onBlur={(e) => { if (!text && !onSearch && !wrap.current?.contains(e.relatedTarget as Node | null)) setOpen(false); }}
        onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); text ? setSearchText("") : leave(); } }}
      />
      <Tip content="Close search" shortcut="Esc" side="bottom" disabled={!canClear}>
        <button type="button" className="dk-nav-search-clear" aria-label="Close search" tabIndex={canClear ? 0 : -1} data-visible={canClear ? "" : undefined} onPointerDown={(e) => e.preventDefault()} onClick={leave}>
          <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
            <path d="M2 2l10 10M12 2L2 12" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
          </svg>
        </button>
      </Tip>
    </div>
  );
}
