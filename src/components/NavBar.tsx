import { memo, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { createPortal } from "react-dom";
import logo from "../assets/polarity-white.png";
import { addRecentSearch, clearRecentSearches, FOCUS_SEARCH_EVENT, SEARCH_ANIME, SEARCH_GENRES, setSearchText, useRecentSearches, useSearchText } from "../lib/catalog";
import { backHistory, type NavLink } from "../lib/navTabs";
import { useSettings } from "../lib/net";
import { setPartyMenuOpen, useParty, usePartyMenuOpen } from "../lib/party";
import { MOD_LABEL, nativeBackAvailable, nativeTabsAvailable } from "../lib/platform";
import { rootTab, useRouter, type Route, type TabRoute } from "../lib/router";
import { shortcutText, usePref, useSettingsOverlay } from "../lib/settings";
import { dismissDepth, lazyNamed, onDismissDepth, useFormFactor, useHandFocus, usePresence } from "../lib/ui";
import { preloadRoute } from "../screens/lazyScreens";
import { setTvMode, tvModeAvailable } from "../tv/tvMode";
import { BackButton } from "./BackButton";
import { EdgeBlur } from "./EdgeBlur";
import { Calendar, ChevronDown, Close, Search, Speed, Trailer, Tv } from "./icons";
import { useNativeBack } from "./NativeBack";
import { NativeTabsBridge } from "./NativeTabs";
import { PartyFaces, partyBadgeLabel } from "./party/PartyUI";
import { ProfileMenu } from "./ProfileMenu";
import { isUnderDarkHero, subscribeUnderDarkHero } from "./title/darkHero";
import { Chip } from "./ui/Chip";
import { MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "./ui/Menu";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "./ui/Popover";
import { Tip } from "./ui/Tooltip";
import { UpdatePill } from "./Updates";
import { WindowControls } from "./WindowControls";

const PartyMenu = lazyNamed(() => import("./party/PartyMenu"), "PartyMenu");

function sameTabRoute(a: TabRoute, b: TabRoute): boolean {
  return a.name === b.name && (a.name !== "discover" || (b.name === "discover" && a.type === b.type));
}

const LINKS: NavLink[] = [
  { route: { name: "home" }, label: "Home" },
  { route: { name: "discover", type: "series" }, label: "Series" },
  { route: { name: "discover", type: "movie" }, label: "Movies" },
  { route: { name: "anime" }, label: "Anime" },
  { route: { name: "library" }, label: "Library" },
];
const SEARCH: NavLink = { route: { name: "search" }, label: "Search" };
const CALENDAR: NavLink = { route: { name: "calendar" }, label: "Calendar" };
const SCROLLED_AT = 8;

/** iOS-only native Back button bridge; never mounted on non-iOS so `NavBar` avoids 2 extra store subscriptions. */
function NavNativeBack({
  backButton,
  canGoBack,
  stack,
  currentName,
  back,
}: {
  backButton: RefObject<HTMLButtonElement | null>;
  canGoBack: boolean;
  stack: { key: number; route: Route }[];
  currentName: Route["name"];
  back: () => void;
}) {
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  const settingsOpen = useSettingsOverlay().open;
  const covered = layers > 0 || settingsOpen || currentName === "player";
  const nativeBack = useNativeBack(backButton, canGoBack && !covered, backHistory(stack), (steps) => {
    for (let i = 0; i < Math.min(steps, stack.length - 1); i++) back();
  });
  useLayoutEffect(() => {
    const el = backButton.current;
    if (!el) return;
    if (nativeBack) el.dataset.nativeBack = "true";
    else delete el.dataset.nativeBack;
  }, [backButton, nativeBack]);
  return null;
}
export function NavBar() {
  const { stack, current, tab, back } = useRouter();
  const active = rootTab(stack);
  const phone = useFormFactor().form === "phone";
  // On desktop, don't leave the previous tab (e.g. Series) highlighted while Search results are on screen.
  const highlightedRoute = phone || current.name !== "search" ? active : null;
  const canGoBack = stack.length > 1 && (phone || current.name !== "search");
  const backButton = useRef<HTMLButtonElement>(null);
  useHandFocus(backButton, !canGoBack);
  const headerRef = useRef<HTMLElement>(null);
  useSyncHeaderScrolled(headerRef, stack[stack.length - 1]?.key);
  useSyncHeaderDarkHero(headerRef);
  const showCalendar = !!useSettings().data?.showCalendar;
  const animeEnabled = usePref("animeEnabled");
  const showTvButton = usePref("showTvButton");
  const sections = useMemo(() => (animeEnabled ? LINKS : LINKS.filter((l) => l.route.name !== "anime")), [animeEnabled]);
  const calendarButton = showCalendar && (phone || nativeTabsAvailable);
  const catalogs = useMemo(() => (phone ? sections.filter((l) => l.route.name === "discover") : []), [phone, sections]);
  const tabs = useMemo(() => (phone ? [...sections.filter((l) => l.route.name !== "discover"), SEARCH] : sections), [phone, sections]);
  const links = useMemo(() => (showCalendar && !calendarButton ? [...tabs, CALENDAR] : tabs), [showCalendar, calendarButton, tabs]);
  useSearchTab(phone);

  return (
    <header ref={headerRef} className="navbar" data-tauri-drag-region>
      {nativeTabsAvailable && <NativeTabsBridge links={tabs} />}
      {nativeBackAvailable && <NavNativeBack backButton={backButton} canGoBack={canGoBack} stack={stack} currentName={current.name} back={back} />}
      <EdgeBlur className="navbar-fade" edge="top" />
      <BackButton ref={backButton} className="navbar-back" data-shown={canGoBack} onClick={back} inert={!canGoBack} tabIndex={canGoBack ? 0 : -1} disabled={!canGoBack} />
      {phone && current.name === "search" ? (
        <h1 className="navbar-title">Search</h1>
      ) : (
        <button className="navbar-brand" onClick={() => tab({ name: "home" })} aria-label="Polarity home">
          <img className="brand-logo wordmark" src={logo} alt="Polarity" draggable={false} />
        </button>
      )}
      <NavLinks links={links} active={highlightedRoute} open={tab} />
      <div className="navbar-actions">
        <UpdatePill />
        <NavParty />
        {!phone && <SearchBox />}
        {catalogs.map((l) => (
          <Tip key={l.label} content={l.label} side="bottom">
            <button
              className="navbar-icon navbar-catalog pressable" aria-label={l.label}
              aria-current={active.name === "discover" && l.route.name === "discover" && active.type === l.route.type ? "page" : undefined}
              onClick={() => tab(l.route)}
            >
              {l.route.name === "discover" && l.route.type === "movie" ? <Trailer size={23} /> : <Tv size={23} />}
            </button>
          </Tip>
        ))}
        {calendarButton && (
          <Tip content="Calendar" side="bottom">
            <button className="navbar-icon pressable" aria-label="Calendar" aria-current={active.name === "calendar" ? "page" : undefined} onClick={() => tab(CALENDAR.route)}><Calendar size={23} /></button>
          </Tip>
        )}
        {showTvButton && tvModeAvailable && (
          <Tip content="TV Mode" shortcut={shortcutText("toggleTv")} side="bottom">
            <button className="navbar-icon pressable" aria-label="TV mode" onClick={() => setTvMode(true)}><Tv size={23} /></button>
          </Tip>
        )}
        <ProfileMenu />
      </div>
      <WindowControls />
    </header>
  );
}

const NavParty = memo(function NavParty() {
  const party = useParty();
  const open = usePartyMenuOpen();
  const shown = !!party?.playback && !party.knocking;
  useEffect(() => { if (!shown) setPartyMenuOpen(false); }, [shown]);
  if (!party || !shown) return null;
  return (
    <PopoverRoot open={open} onOpenChange={setPartyMenuOpen}>
      <Tip content="Watch party" side="bottom" disabled={open}>
        <PopoverTrigger className="party-badge pressable" aria-label={partyBadgeLabel(party)} data-status={party.status}><PartyFaces party={party} /></PopoverTrigger>
      </Tip>
      <PopoverPopup sideOffset={8} align="end" collisionPadding={12} className="party-popover" aria-label="Watch party">
        <Suspense fallback={null}><PartyMenu party={party} onClose={() => setPartyMenuOpen(false)} /></Suspense>
      </PopoverPopup>
    </PopoverRoot>
  );
});

const NavLinks = memo(function NavLinks({ links, active, open }: { links: NavLink[]; active: TabRoute | null; open: (r: TabRoute) => void }) {
  const nav = useRef<HTMLElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const pill = useRef<HTMLSpanElement>(null);
  const hadPill = useRef(false);
  const mousePressed = useRef(false);
  const [fit, setFit] = useState(links.length);
  const activeIndex = active ? links.findIndex((l) => sameTabRoute(l.route, active)) : -1;

  const syncPill = (instant: boolean) => {
    const el = nav.current;
    const bar = pill.current;
    if (!el || !bar) return;
    const current = el.querySelector<HTMLElement>(':scope > .navbar-link[aria-current="page"]:not([data-overflow])');
    if (!current || current.offsetWidth <= 0) {
      delete bar.dataset.shown;
      hadPill.current = false;
      return;
    }
    const wasShown = hadPill.current;
    const snap = instant || !wasShown;
    if (snap) bar.dataset.instant = "true";
    else delete bar.dataset.instant;
    bar.style.transform = `translate3d(${current.offsetLeft}px, ${current.offsetTop}px, 0)`;
    bar.style.width = `${current.offsetWidth}px`;
    bar.style.height = `${current.offsetHeight}px`;
    bar.dataset.shown = "true";
    if (!wasShown) void bar.offsetWidth;
    hadPill.current = true;
  };

  useLayoutEffect(() => {
    const el = nav.current;
    if (!el) return;
    let live = true;
    let raf = 0;
    const measure = () => {
      const tabs = [...el.querySelectorAll<HTMLElement>(":scope > .navbar-link:not(.navbar-more)")];
      const gap = parseFloat(getComputedStyle(el).columnGap) || 0;
      const widths = tabs.map((t) => t.offsetWidth + gap);
      const room = el.clientWidth;
      if (widths.reduce((a, b) => a + b, 0) - gap <= room) { setFit(tabs.length); return syncPill(true); }
      let used = (more.current?.offsetWidth ?? 90) + gap;
      let n = 0;
      while (n < widths.length && used + widths[n] <= room) used += widths[n++];
      setFit(n);
      syncPill(true);
    };
    measure();
    const ro = new ResizeObserver(() => {
      if (raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        if (live) measure();
      });
    });
    ro.observe(el);
    void document.fonts?.ready.then(() => {
      if (live) measure();
    });
    return () => {
      live = false;
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, [links]);

  useLayoutEffect(() => syncPill(false), [activeIndex, fit, links]);

  const rest = links.slice(fit);
  const overflowActive = activeIndex >= fit ? links[activeIndex] : undefined;
  return (
    <nav ref={nav} className="navbar-links" aria-label="Primary" data-tauri-drag-region>
      <span ref={pill} className="navbar-active-pill" aria-hidden="true" />
      {links.map((l, i) => (
        <button
          key={l.label} className="navbar-link" data-label={l.label}
          data-overflow={i >= fit || undefined} aria-hidden={i >= fit || undefined} tabIndex={i >= fit ? -1 : undefined}
          aria-current={i === activeIndex ? "page" : undefined}
          onPointerEnter={() => preloadRoute(l.route)} onFocus={() => preloadRoute(l.route)}
          onPointerDown={(e) => { mousePressed.current = e.pointerType === "mouse" && e.button === 0; if (mousePressed.current) open(l.route); }}
          onClick={(e) => { const skip = e.detail > 0 && mousePressed.current; mousePressed.current = false; if (!skip) open(l.route); }}
        >
          {l.label}
        </button>
      ))}
      <MenuRoot modal={false}>
        <MenuTrigger ref={more} className="navbar-link navbar-more" data-overflow={rest.length ? undefined : true} aria-current={overflowActive ? "page" : undefined} onPointerEnter={() => rest.forEach((l) => preloadRoute(l.route))}>
          {overflowActive?.label ?? "More"}
          <ChevronDown size={14} />
        </MenuTrigger>
        <MenuPopup look="roomy" sideOffset={8} align="start">
          {rest.map((l) => <MenuItem key={l.label} onClick={() => open(l.route)}>{l.label}</MenuItem>)}
        </MenuPopup>
      </MenuRoot>
    </nav>
  );
});

function useSearchTab(phone: boolean) {
  const { stack, tab, back } = useRouter();
  const latest = useRef({ stack, tab, back });
  latest.current = { stack, tab, back };
  useEffect(() => {
    if (!phone) return;
    const open = () => {
      const { stack: s, tab: goTab, back: goBack } = latest.current;
      if (s[s.length - 1].route.name === "search") return;
      const at = s.map((e) => e.route.name).lastIndexOf("search");
      if (at < 0) goTab({ name: "search" });
      else for (let i = at; i < s.length - 1; i++) goBack();
    };
    window.addEventListener(FOCUS_SEARCH_EVENT, open);
    return () => window.removeEventListener(FOCUS_SEARCH_EVENT, open);
  }, [phone]);
}

const SearchBox = memo(function SearchBox() {
  const { stack, current, navigate, back, tab } = useRouter();
  const text = useSearchText();
  const animeEnabled = usePref("animeEnabled");
  const searchSuggestions = usePref("searchSuggestions");
  const recent = useRecentSearches().slice(0, RECENT_SHOWN);
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const onResults = current.name === "search";
  const inStack = stack.some((e) => e.route.name === "search");
  const resume = !!text && inStack;
  const [open, setOpen] = useState(resume);
  const [instant, setInstant] = useState(resume);
  const [activeIndex, setActiveIndex] = useState(-1);
  const suggestShown = open && !text && searchSuggestions;
  const suggest = usePresence(suggestShown ? true : null, SUGGEST_OUT_MS);
  const suggestItems = useMemo(() => [...recent, ...SEARCH_GENRES, ...(animeEnabled ? SEARCH_ANIME : [])], [recent, animeEnabled]);

  useEffect(() => setActiveIndex(-1), [suggestShown, recent.length, animeEnabled]);

  const routeKey = `${current.name}:${"type" in current ? current.type : ""}`;
  const prevRouteKey = useRef(routeKey);
  useEffect(() => {
    if (prevRouteKey.current === routeKey) return;
    prevRouteKey.current = routeKey;
    if (!text && open) { input.current?.blur(); setOpen(false); }
  }, [routeKey, text, open]);

  useEffect(() => {
    if (resume) return;
    setSearchText("");
    if (onResults) (stack.length > 1 ? back() : tab({ name: "home" }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const change = (value: string) => {
    setSearchText(value);
    if (value.trim() && !inStack) navigate({ name: "search" });
    if (!value.trim() && onResults) back();
  };

  const wasInStack = useRef(inStack);
  useEffect(() => {
    if (wasInStack.current && !inStack) { setSearchText(""); if (document.activeElement !== input.current) setOpen(false); }
    wasInStack.current = inStack;
  }, [inStack]);

  useEffect(() => {
    if (!open || text) return;
    const onDown = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node) && !(e.target as Element).closest?.(".search-suggest")) { input.current?.blur(); setOpen(false); }
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, [open, text]);

  useEffect(() => {
    const onFocus = () => { setInstant(true); setOpen(true); input.current?.focus(); input.current?.select(); };
    window.addEventListener(FOCUS_SEARCH_EVENT, onFocus);
    return () => window.removeEventListener(FOCUS_SEARCH_EVENT, onFocus);
  }, []);

  return (
    <div ref={box} className="navbar-search" data-open={open} data-instant={instant}>
      <Tip content="Search" shortcut={shortcutText("search") ?? [MOD_LABEL, "K"]} side="bottom" disabled={open}>
        <button className="navbar-search-icon" aria-label="Search" tabIndex={open ? -1 : 0} onClick={() => { setInstant(false); setOpen(true); input.current?.focus(); }}>
          <Search size={23} strokeWidth={2} />
        </button>
      </Tip>
      <input
        ref={input} value={text} onChange={(e) => change(e.target.value)} onBlur={() => !text && setOpen(false)}
        onKeyDown={(e) => {
          if (suggestShown && suggestItems.length > 0) {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              return setActiveIndex((i) => (e.key === "ArrowDown" ? (i + 1) % suggestItems.length : i <= 0 ? suggestItems.length - 1 : i - 1));
            }
            if (e.key === "Enter" && activeIndex >= 0 && activeIndex < suggestItems.length) { e.preventDefault(); return change(suggestItems[activeIndex]); }
          }
          if (e.key === "Enter") return addRecentSearch(text);
          if (e.key !== "Escape") return;
          e.stopPropagation();
          if (text) change("");
          else input.current?.blur();
        }}
        placeholder="Titles, people, genres…" spellCheck={false} aria-label="Search" tabIndex={open ? 0 : -1}
      />
      {suggest.shown && <SearchSuggestions pick={change} under={box.current} leaving={suggest.leaving} activeIndex={activeIndex} recent={recent} animeEnabled={animeEnabled} />}
      {open && text && (
        <button className="navbar-search-clear" aria-label="Clear search" onMouseDown={(e) => e.preventDefault()} onClick={() => change("")}>
          <Close size={16} strokeWidth={2.25} />
        </button>
      )}
    </div>
  );
});

const RECENT_SHOWN = 6;
const SUGGEST_OUT_MS = 150;
const SUGGEST_W = 440;
const SUGGEST_MARGIN = 16;

function suggestPosition(under: HTMLElement) {
  const r = under.getBoundingClientRect();
  const width = Math.min(SUGGEST_W, window.innerWidth - 2 * SUGGEST_MARGIN);
  return { top: r.bottom + 8, right: Math.max(SUGGEST_MARGIN, Math.min(window.innerWidth - r.right, window.innerWidth - SUGGEST_MARGIN - width)), width };
}

function SearchSuggestions({ pick, under, leaving, activeIndex, recent, animeEnabled }: { pick: (text: string) => void; under: HTMLElement | null; leaving: boolean; activeIndex: number; recent: string[]; animeEnabled: boolean }) {
  const [pos, setPos] = useState(() => (under ? suggestPosition(under) : null));
  useLayoutEffect(() => {
    if (!under) return;
    const measure = () => {
      const next = suggestPosition(under);
      setPos((p) => (p && p.top === next.top && p.right === next.right && p.width === next.width ? p : next));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(under);
    if (under.parentElement) ro.observe(under.parentElement);
    window.addEventListener("resize", measure);
    return () => { ro.disconnect(); window.removeEventListener("resize", measure); };
  }, [under]);

  if (!under || !pos) return null;
  const chips = (list: string[], offset: number) =>
    list.map((g, i) => <Chip key={g} tabIndex={-1} data-highlighted={activeIndex === offset + i ? "true" : undefined} onClick={() => pick(g)}>{g}</Chip>);
  return createPortal(
    <div className="search-suggest" data-leaving={leaving || undefined} aria-hidden={leaving || undefined} inert={leaving || undefined} style={{ top: pos.top, right: pos.right, width: pos.width }} onMouseDown={(e) => e.preventDefault()}>
      {recent.length > 0 && (
        <>
          <div className="search-suggest-head">
            <span className="search-suggest-title">Recent</span>
            <button className="search-suggest-clear" tabIndex={-1} onClick={clearRecentSearches}>Clear</button>
          </div>
          <div className="search-recent">
            {recent.map((r, i) => (
              <button key={r} className="search-recent-item" tabIndex={-1} data-highlighted={activeIndex === i ? "true" : undefined} onClick={() => pick(r)}>
                <Speed size={16} aria-hidden /><span>{r}</span>
              </button>
            ))}
          </div>
        </>
      )}
      <span className="search-suggest-title">Genres</span>
      <div className="genre-wrap">{chips(SEARCH_GENRES, recent.length)}</div>
      {animeEnabled && (
        <>
          <span className="search-suggest-title">Anime</span>
          <div className="genre-wrap">{chips(SEARCH_ANIME, recent.length + SEARCH_GENRES.length)}</div>
        </>
      )}
    </div>,
    document.body,
  );
}

/**
 * Keeps `data-scrolled` on `<header>` synced with the active page's `.scroll` container
 * via direct DOM mutation (zero React re-renders of `NavBar` on scroll) and caches the active
 * scroller per `topKey` so scroll events do a single reference check instead of `closest()`.
 */
function useSyncHeaderScrolled(headerRef: RefObject<HTMLElement | null>, topKey: number | undefined) {
  useLayoutEffect(() => {
    const header = headerRef.current;
    if (!header) return;
    let activeScroller: HTMLElement | null = null;
    let lastScrolled: boolean | null = null;

    const apply = (next: boolean) => {
      if (lastScrolled === next) return;
      lastScrolled = next;
      header.dataset.scrolled = String(next);
    };

    const resolve = () => {
      activeScroller = document.querySelector<HTMLElement>('.page[data-active="true"] .scroll');
      apply((activeScroller?.scrollTop ?? 0) > SCROLLED_AT);
    };

    resolve();
    const raf = requestAnimationFrame(resolve);
    const onScroll = (e: Event) => {
      if (!activeScroller || !activeScroller.isConnected) {
        activeScroller = document.querySelector<HTMLElement>('.page[data-active="true"] .scroll');
      }
      if (!activeScroller || e.target !== activeScroller) return;
      apply(activeScroller.scrollTop > SCROLLED_AT);
    };
    document.addEventListener("scroll", onScroll, { capture: true, passive: true });
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("scroll", onScroll, { capture: true });
    };
  }, [headerRef, topKey]);
}

/** Toggles `.scheme-dark` on `<header>` directly via ref so dark-hero scroll crossings never re-render `NavBar`. */
function useSyncHeaderDarkHero(headerRef: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const sync = () => {
      headerRef.current?.classList.toggle("scheme-dark", isUnderDarkHero());
    };
    sync();
    return subscribeUnderDarkHero(sync);
  }, [headerRef]);
}
