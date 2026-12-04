import "../styles/screens.css";
import "../styles/settings-overlay.css";
import "../styles/family-settings-phone.css";
import "../styles/marketplace.css";
import "../styles/settings-family.css";
import "../styles/settings-t3.css";
import { AlertDialog } from "@base-ui/react/alert-dialog";
import { Dialog } from "@base-ui/react/dialog";
import { animate, motion } from "motion/react";
import {
  Bell,
  Captions,
  Cloud,
  Flame,
  Gamepad2,
  Info,
  Keyboard,
  Layers,
  LayoutGrid,
  Palette,
  Play,
  Puzzle,
  RotateCcw,
  Search as SearchIcon,
  Settings2,
  Store,
  UserRound,
  X,
  type LucideIcon,
} from "lucide-react";
import {
  Fragment,
  memo,
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { Avatar } from "./Avatar";
import { ChevronLeft, ChevronRight, Close, Reset, SignOut } from "./icons";
import { iconButtonClass } from "./ui/Button";
import { Tip } from "./ui/Tooltip";
import { useNativeBack } from "./NativeBack";
import { dismissDepth, glassUsable, isTextField, onDismissDepth, prefersReducedMotion, project, rubberband, springs, useFormFactor } from "../lib/ui";
import { tvModeAvailable } from "../tv/tvMode";
import { useAccount } from "../lib/account";
import { buildChannel } from "../lib/platform";
import { useAppliedScheme } from "../lib/theme";
import {
  closeSettings,
  PAGE_SECTIONS,
  type PageId,
  prefsCustomized,
  resetPrefs,
  sectionOf,
  usePrefs,
  useSettingsOverlay,
} from "../lib/settings";
import { searchSettings, type SettingEntry } from "../lib/settings/catalog";
import { SettingsPageBody } from "../screens/settings/SettingsPageBody";
import { PhoneFamilySettings } from "./settings/PhoneFamilySettings";
import { DropdownLook } from "./Dropdown";
import { PAGES } from "./settings/pages";
import { GlassScene } from "@glass-sdk/liquid-glass/react";
import { SettingsGlassSwitch } from "./settings/GlassSwitch";
import { SettingsGlassSlider } from "./settings/GlassSlider";
import { SliderProvider } from "./SliderField";
import { SwitchProvider } from "./ui/Switch";

const MemoSettingsPageBody = memo(SettingsPageBody);

/** Snappy GPU-only exit duration for desktop Settings, restoring settings-overlay.css's quick close over settings-t3.css's 150-200ms. */
const EXIT_FAST_STYLE: CSSProperties = { transitionDuration: "80ms" };

/** Leaf subscriber for "Restore device defaults" (desktop header) so pref toggles never re-render SettingsOverlay. */
const DesktopRestoreButton = memo(function DesktopRestoreButton({ onOpen }: { onOpen: () => void }) {
  const prefs = usePrefs();
  return (
    <button className="t3s-ghost" disabled={!prefsCustomized(prefs)} onClick={onOpen} aria-haspopup="dialog">
      <RotateCcw size={14} aria-hidden />
      <span className="t3s-ghost-label">Restore device defaults</span>
    </button>
  );
});

/** Leaf subscriber for "Restore device defaults" (phone sidebar). */
const PhoneRestoreButton = memo(function PhoneRestoreButton() {
  const prefs = usePrefs();
  const [resetArmed, setResetArmed] = useState(false);
  useEffect(() => {
    if (!resetArmed) return;
    const t = window.setTimeout(() => setResetArmed(false), 4000);
    return () => window.clearTimeout(t);
  }, [resetArmed]);
  if (!prefsCustomized(prefs)) return null;
  const triggerReset = () => {
    if (!resetArmed) {
      setResetArmed(true);
      return;
    }
    setResetArmed(false);
    resetPrefs();
  };
  return (
    <div className="t3s-group">
      <button
        className={resetArmed ? "t3s-nav-item t3s-nav-danger" : "t3s-nav-item"}
        onClick={triggerReset}
        onBlur={() => setResetArmed(false)}
        title="Resets all preferences saved on this device (playback, layout, downloads, sounds)"
      >
        <Reset size={16} strokeWidth={2} />
        <span>{resetArmed ? "Tap again to reset device defaults" : "Restore device defaults"}</span>
      </button>
    </div>
  );
});

/**
 * The page pane: a Liquid Glass scene, what its switches' and sliders' lenses refract (settings/GlassSwitch.tsx,
 * GlassSlider.tsx), drawn at T3 Code's switch and slider sizes (settings-t3.css `--lg-*`).
 */
function Pane({ appearance, children }: { appearance: "light" | "dark"; children: ReactNode }) {
  // Liquid Glass draws with WebGL2 in a worker. Where there's none, or only a software one (lib/ui/glass.ts), the
  // window keeps its checkbox switches.
  if (!glassUsable()) return <div className="t3s-main">{children}</div>;
  return (
    <GlassScene className="t3s-main" appearance={appearance}>
      <SwitchProvider value={SettingsGlassSwitch}>
        <SliderProvider value={SettingsGlassSlider}>{children}</SliderProvider>
      </SwitchProvider>
    </GlassScene>
  );
}

/**
 * The sidebar's icons, as T3 Code's settings draws its own: Lucide's outline set at 16px (settings-t3.css). The
 * phone's list keeps the app's icons (pages.ts).
 */
const NAV_ICONS: Record<PageId, LucideIcon> = {
  account: UserRound,
  playback: Play,
  sources: Layers,
  subtitles: Captions,
  appearance: Palette,
  browsing: LayoutGrid,
  anime: Flame,
  notifications: Bell,
  controls: Keyboard,
  controller: Gamepad2,
  marketplace: Store,
  addons: Puzzle,
  services: Cloud,
  advanced: Settings2,
  about: Info,
};

/**
 * Sidebar groups, T3 Code style: an unlabelled first group, then headed ones. Account isn't listed: the profile
 * button at the foot of the sidebar opens it (#340), and search still reaches its rows.
 */
const GROUPS: { heading?: string; pages: PageId[] }[] = [
  { pages: ["playback", "subtitles", "appearance", "browsing", "anime", "notifications"] },
  { heading: "Input", pages: ["controls", "controller"] },
  { heading: "Sources", pages: ["sources", "marketplace", "addons", "services"] },
  { heading: "System", pages: ["advanced", "about"] },
];

/** Settings for TV mode, left out of search where there is none (tvMode.ts). */
const TV_ONLY = new Set(["tvMode", "showTvButton"]);
/** Shown on phones and tablets only (ControlsPage). */
const TOUCH_ONLY = new Set(["swipeGestures"]);

/** Where a search result's row can be on its page. */
const ROW_LABELS = ".settings-row-title, .settings-group-title, .sub-setting-label, .shortcut-label";
const ROW_BOXES = ".settings-row, .settings-group-title, .sub-setting, .shortcut-row";

/** Scrolls a page to the setting (by its schema id, else by its label) and briefly highlights it. */
function revealSetting(root: HTMLElement, entry: SettingEntry) {
  const marked = root.querySelector<HTMLElement>(`[data-setting="${CSS.escape(entry.id)}"]`);
  const label = marked ?? [...root.querySelectorAll<HTMLElement>(ROW_LABELS)].find((el) => el.textContent?.trim() === entry.title);
  if (!label) return;
  const box = marked ?? label.closest<HTMLElement>(ROW_BOXES) ?? label;
  const expand = box.classList.contains("settings-expand") ? box : box.closest<HTMLElement>(".settings-expand");
  const toggle = expand?.dataset.open === "false" ? expand.querySelector<HTMLButtonElement>('.settings-row-button[aria-expanded="false"]') : null;
  toggle?.click();
  box.scrollIntoView({ block: "center" });
  clearTimeout(hitTimers.get(box));
  box.removeAttribute("data-search-hit");
  void box.offsetWidth; // restart the highlight if it's already running
  box.setAttribute("data-search-hit", "");
  // The mark goes once the highlight has played, however it ends: an interrupted animation (page left,
  // Settings closed, window hidden) fires animationcancel or nothing, and a mark left behind would
  // play the highlight again each time the row is shown.
  const unmark = () => {
    clearTimeout(hitTimers.get(box));
    box.removeEventListener("animationend", unmark);
    box.removeEventListener("animationcancel", unmark);
    box.removeAttribute("data-search-hit");
  };
  box.addEventListener("animationend", unmark);
  box.addEventListener("animationcancel", unmark);
  hitTimers.set(box, setTimeout(unmark, SEARCH_HIT_MS));
}

/** How long the highlight plays (`t3s-search-hit` in settings-overlay.css). */
const SEARCH_HIT_MS = 1400;
const hitTimers = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

/** What a sheet holding Settings shows in its header (`embedded`): the view's name, and where its Back goes. */
export type SettingsHead = { label: string; back: () => void };

/**
 * Settings as a window over the app (T3 Code, Discord, Obsidian): sidebar of
 * sections on the left, breadcrumb header and one scrolling page on the right.
 *
 * `embedded` (a phone): the next view of the profile sheet (ProfileMenu.tsx) rather than a sheet of its own, so
 * it's the same drawer, in its look. The sheet draws the header: `onHead` says what it shows (Settings, or the
 * section open, with Back to the list), and the list's Back is `onExit` (back to the profiles).
 */
export function SettingsOverlay(props: {
  embedded?: boolean;
  onExit?: () => void;
  onHead?: (head: SettingsHead) => void;
} = {}) {
  const { form } = useFormFactor();
  if (form === "phone") return <PhoneFamilySettings {...props} />;
  return <DesktopSettingsOverlay {...props} />;
}

function DesktopSettingsOverlay({
  embedded = false,
  onExit,
  onHead,
}: {
  embedded?: boolean;
  onExit?: () => void;
  onHead?: (head: SettingsHead) => void;
} = {}) {
  const { open, page: requested } = useSettingsOverlay();
  const { form } = useFormFactor();
  const phone = form === "phone";
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  const lastPageRef = useRef<PageId>("playback");
  const popup = useRef<HTMLDivElement>(null);
  const rootKeyRef = useRef<((e: ReactKeyboardEvent<HTMLElement>) => void) | null>(null);
  const [resetTray, setResetTray] = useState(false);
  const [phoneNav, setPhoneNav] = useState<{ view: "list" | "page"; push: "in" | "out" | null }>({ view: "list", push: null });
  const dragDown = useDragDown(closeSettings);
  const openResetTray = useCallback(() => setResetTray(true), []);
  const handleRootKeyDown = useCallback((e: ReactKeyboardEvent<HTMLElement>) => rootKeyRef.current?.(e), []);

  if (embedded) {
    return (
      <DesktopSettingsContent
        embedded
        open={open}
        requested={requested}
        lastPageRef={lastPageRef}
        onExit={onExit}
        onHead={onHead}
        onOpenReset={openResetTray}
        onPhoneNav={setPhoneNav}
        rootKeyRef={rootKeyRef}
      />
    );
  }

  const exitStyle = !open && !phone ? EXIT_FAST_STYLE : undefined;
  return (
    <Dialog.Root
      // Drawn closed first: a dialog that's open from its first render (the first time Settings is asked for,
      // before App.tsx has it loaded) shows without its opening motion.
      open={open && mounted}
      onOpenChange={(o, details) => {
        if (o) return;
        // A Family tray (a row's) sits outside the window in the page: a press in it isn't a press
        // outside, and Escape with one open closes the tray (useDismiss) and leaves Settings open.
        const target = details?.event?.target;
        const inTray = target instanceof Element && !!target.closest(".ft-backdrop");
        if ((details?.reason === "outside-press" && inTray) || (details?.reason === "escape-key" && document.querySelector(".ft-backdrop"))) {
          details.cancel?.();
          return;
        }
        closeSettings();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="t3s-backdrop" data-t3={phone ? undefined : ""} style={exitStyle} />
        <Dialog.Popup
          ref={popup}
          initialFocus={phone ? undefined : popup}
          tabIndex={phone ? undefined : -1}
          className="t3s"
          data-t3={phone ? undefined : ""}
          data-view={phone ? phoneNav.view : undefined}
          data-push={phone ? (phoneNav.push ?? undefined) : undefined}
          style={exitStyle}
          aria-label="Settings"
          {...(phone ? dragDown : {})}
          onKeyDown={handleRootKeyDown}
        >
          {phone && (
            <div className="t3s-grab" aria-hidden>
              <div className="t3s-grabber" />
            </div>
          )}
          <DropdownLook.Provider value={phone ? "default" : "t3"}>
            <DesktopSettingsContent
              embedded={false}
              open={open}
              requested={requested}
              lastPageRef={lastPageRef}
              onExit={onExit}
              onHead={onHead}
              onOpenReset={openResetTray}
              onPhoneNav={setPhoneNav}
              rootKeyRef={rootKeyRef}
            />
          </DropdownLook.Provider>
          {!phone && <ResetDialog open={resetTray} onOpenChange={setResetTray} />}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function DesktopSettingsContent({
  embedded,
  open,
  requested,
  lastPageRef,
  onExit,
  onHead,
  onOpenReset,
  onPhoneNav,
  rootKeyRef,
}: {
  embedded: boolean;
  open: boolean;
  requested: PageId | null | undefined;
  lastPageRef: RefObject<PageId>;
  onExit?: () => void;
  onHead?: (head: SettingsHead) => void;
  onOpenReset: () => void;
  onPhoneNav: (next: { view: "list" | "page"; push: "in" | "out" | null }) => void;
  rootKeyRef: RefObject<((e: ReactKeyboardEvent<HTMLElement>) => void) | null>;
}) {
  const account = useAccount();
  const pages = useMemo(() => (account.enabled ? PAGES : PAGES.filter((p) => p.id !== "account")), [account.enabled]);
  const fallback = pages.find((p) => p.id === "playback")?.id ?? pages[0].id;
  const initialPage = (() => {
    if (requested && pages.some((p) => p.id === requested)) return requested;
    const prev = lastPageRef.current;
    return prev && prev !== "account" && pages.some((p) => p.id === prev) ? prev : fallback;
  })();
  const [page, setPage] = useState<PageId>(initialPage);
  lastPageRef.current = page;
  // A long page's section open (PAGE_SECTIONS), or null for the page itself: its list of sections.
  const [sectionId, setSection] = useState<string | null>(null);
  // Which way the last move between a page and its sections went, for the page's slide in (settings-overlay.css);
  // null for any other change (another page, a search result), which shows at once.
  const [move, setMove] = useState<"in" | "out" | "next" | "prev" | null>(null);
  const openSection = useCallback((id: string) => {
    setMove("in");
    setSection(id);
  }, []);
  const closeSection = useCallback(() => {
    setMove("out");
    setSection(null);
  }, []);
  const section = PAGE_SECTIONS[page]?.find((s) => s.id === sectionId) ?? null;
  const [query, setQuery] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  // A phone has no room for the sidebar beside a page: it shows one or the other, the list of
  // sections first, as a phone's own Settings app does. Back (or Escape) goes from a page to the list.
  const { form, touch } = useFormFactor();
  const phone = form === "phone";
  // Under the open page in a computer's sidebar, its parts (Discord's settings): a long page's sections
  // (PAGE_SECTIONS), which open as they do from its list; any other page's card headings, which scroll to theirs.
  const outline = usePageOutline(scroller, !phone && !PAGE_SECTIONS[page], page);
  const pageSections = PAGE_SECTIONS[page];
  const subnav: SubNavItem[] = useMemo(
    () =>
      phone
        ? []
        : pageSections
          ? pageSections.map((s) => ({
              key: s.id,
              label: s.label,
              active: s.id === sectionId,
              onClick: () => {
                if (s.id !== sectionId) openSection(s.id);
              },
            }))
          : outline.labels.length > 1
            ? outline.labels.map((label, i) => ({
                key: `${i}:${label}`,
                label,
                active: i === outline.active,
                onClick: () => outline.jump(i),
              }))
            : [],
    [phone, pageSections, sectionId, openSection, outline],
  );
  const [view, setView] = useState<"list" | "page">(() => (requested && pages.some((p) => p.id === requested) ? "page" : "list"));
  // Which way the phone last went between the list and a page, for the one coming in to push in from that side
  // (settings-overlay.css `data-push`); null when Settings opens, which its sheet's own entrance covers.
  const [push, setPush] = useState<"in" | "out" | null>(null);
  const navRef = useRef({ view, push });
  navRef.current = { view, push };
  const showView = useCallback(
    (next: "list" | "page") => {
      const changed = next !== navRef.current.view;
      const nextPush = changed ? (next === "page" ? "in" : "out") : navRef.current.push;
      if (changed) setPush(nextPush);
      setView(next);
      if (phone) onPhoneNav({ view: next, push: nextPush });
    },
    [phone, onPhoneNav],
  );
  const appearance = useAppliedScheme();
  // On iOS the system draws a section's Back, while no menu covers it (lib/platform/nativeBack.ts).
  const backButton = useRef<HTMLButtonElement>(null);
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  // The layers Settings rose over (the profile sheet it opens from stays open below it): only those opened on it cover it.
  const [below, setBelow] = useState(() => dismissDepth());
  useEffect(() => {
    if (open) setBelow(dismissDepth());
  }, [open]);
  // Back from a section goes to its page's list of sections, then (on a phone) to the list of pages.
  const back = () => (section ? closeSection() : showView("list"));
  const nativeBack = useNativeBack(backButton, open && phone && view === "page" && layers <= below, ["Settings"], back);
  // Back on a phone's page goes to the list; on the list it closes Settings (#455).
  useEffect(() => {
    if (!open || !phone) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || dismissDepth() > below) return;
      const at = document.activeElement;
      if (at && at !== document.body && !at.closest(".t3s")) return;
      if (isTextField(at) && "value" in at && at.value) return;
      e.preventDefault();
      e.stopPropagation();
      if (view === "page") back();
      else if (onExit) onExit();
      else closeSettings();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, phone, view, below, onExit, section]); // eslint-disable-line react-hooks/exhaustive-deps

  // Each opening lands on the requested page (or where it was left, unless that was Account), search cleared.
  useEffect(() => {
    if (!open) return;
    const asked = !!requested && pages.some((p) => p.id === requested);
    if (asked) setPage(requested);
    else if (page === "account") setPage(fallback);
    const nextView = asked ? "page" : "list";
    setView(nextView);
    setPush(null);
    if (phone) onPhoneNav({ view: nextView, push: null });
    setSection(null);
    setMove(null);
    setQuery("");
    setTarget(null);
  }, [open, requested]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    scroller.current?.scrollTo({ top: 0 });
  }, [page, sectionId]);

  const current = pages.find((p) => p.id === page) ?? pages[0];
  // The sheet holding it names the view and takes its Back.
  useEffect(() => {
    if (!onHead) return;
    onHead(
      view === "page"
        ? { label: section?.label ?? current.label, back }
        : { label: "Settings", back: () => (onExit ?? closeSettings)() },
    );
  }, [onHead, onExit, view, current.label, section]); // eslint-disable-line react-hooks/exhaustive-deps
  const pageOf = (id: PageId) => pages.find((p) => p.id === id) ?? pages[0];
  const searching = query.trim() !== "";
  const results = useMemo(
    () =>
      searching
        ? searchSettings(query, (id) => pageOf(id).label, new Set(pages.map((p) => p.id))).filter(
            (entry) => (tvModeAvailable || !TV_ONLY.has(entry.id)) && (touch || !TOUCH_ONLY.has(entry.id)),
          )
        : [],
    [searching, query, pages, touch], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const [selected, setSelected] = useState(0);
  const resultsList = useRef<HTMLDivElement>(null);
  // The setting to scroll to once its page has rendered.
  const [target, setTarget] = useState<{ entry: SettingEntry } | null>(null);

  useEffect(() => setSelected(0), [query]);

  useEffect(() => {
    resultsList.current?.querySelector(`[data-index="${selected}"]`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  useEffect(() => {
    if (!target || !scroller.current) return;
    const root = scroller.current;
    // Revealed once: coming back to the page later shows it as it is, without the highlight.
    const frame = requestAnimationFrame(() => {
      revealSetting(root, target.entry);
      setTarget(null);
    });
    return () => cancelAnimationFrame(frame);
  }, [target, page, sectionId]);

  // A page switch shows at once, as T3 Code's settings does; a long page opens on its list of sections.
  const go = useCallback(
    (id: PageId, inSection: string | null = null) => {
      setPage(id);
      setSection(inSection);
      setMove(null);
      showView("page");
      setQuery("");
    },
    [showView],
  );

  const pick = (entry: SettingEntry) => {
    go(entry.page, sectionOf(entry.page, entry.id)?.id ?? null);
    setTarget({ entry }); // a fresh object, so picking the same one again still scrolls
  };

  const focusSearch = () => {
    const input = searchInput.current;
    if (!input) return false;
    if (!phone && getComputedStyle(input.closest(".t3s-search") ?? input).display === "none") return false;
    if (phone && view === "page") {
      showView("list");
      requestAnimationFrame(() => {
        searchInput.current?.focus();
        searchInput.current?.select();
      });
      return true;
    }
    input.focus();
    input.select();
    return true;
  };

  const onRootKeyDown = (e: ReactKeyboardEvent<HTMLElement>) => {
    const mod = (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey;
    const k = e.key.toLowerCase();
    if (mod && (k === "f" || k === "k")) {
      if (focusSearch()) {
        e.preventDefault();
        e.stopPropagation();
      }
      return;
    }
    const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement;
    if (e.key === "/" && !typing && !e.metaKey && !e.ctrlKey && !e.altKey) {
      if (focusSearch()) e.preventDefault();
    }
  };
  rootKeyRef.current = onRootKeyDown;

  // The sections and the page, the same in the window and in the sheet; only the chrome round them differs.
  const body = (
    <>
      <nav className="t3s-sidebar" aria-label="Settings sections">
        {phone && !embedded && (
          <div className="t3s-list-head">
            <h2 className="t3s-list-title">Settings</h2>
            <Dialog.Close className={iconButtonClass("settings")} aria-label="Close settings">
              <Close size={18} strokeWidth={2.2} />
            </Dialog.Close>
          </div>
        )}
        <div className="t3s-nav-scroll">
          {/* T3 Code's settings search: a quiet row with its "/" key, the matches in place of the sections. */}
          <div className="t3s-search">
            <SearchIcon size={16} aria-hidden />
            <input
              ref={searchInput}
              className="t3s-search-input"
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search"
              aria-label="Search settings"
              role="combobox"
              aria-autocomplete="list"
              aria-expanded={searching && results.length > 0}
              aria-controls={searching && results.length ? "t3s-results" : undefined}
              aria-activedescendant={searching && results.length ? `t3s-result-${selected}` : undefined}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing) return;
                if (e.key === "Escape" && query) {
                  e.preventDefault();
                  e.stopPropagation();
                  setQuery("");
                  return;
                }
                if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                  if (!results.length) return;
                  e.preventDefault();
                  const step = e.key === "ArrowDown" ? 1 : -1;
                  setSelected((i) => (i + step + results.length) % results.length);
                }
                if (e.key === "Enter" && results[selected]) pick(results[selected]);
              }}
            />
            {searching ? (
              <button
                type="button"
                className="t3s-search-clear"
                aria-label="Clear settings search"
                onClick={() => {
                  setQuery("");
                  searchInput.current?.focus();
                }}
              >
                <X size={12} aria-hidden />
              </button>
            ) : (
              <kbd className="t3s-kbd">/</kbd>
            )}
          </div>

          <div className="t3s-groups">
            {searching ? (
              results.length ? (
                <div className="t3s-results" id="t3s-results" role="listbox" aria-label="Settings search results" ref={resultsList}>
                  {results.map((entry, i) => {
                    const p = pageOf(entry.page);
                    const s = sectionOf(entry.page, entry.id);
                    const Icon = NAV_ICONS[entry.page];
                    return (
                      <div
                        key={entry.id}
                        id={`t3s-result-${i}`}
                        data-index={i}
                        className="t3s-result"
                        role="option"
                        aria-selected={i === selected}
                        onMouseMove={() => i !== selected && setSelected(i)}
                        onMouseDown={(e) => e.preventDefault()} // keep focus in the search field
                        onClick={() => pick(entry)}
                      >
                        <Icon size={16} aria-hidden />
                        <span className="t3s-result-text">
                          <span className="t3s-result-title">{entry.title}</span>
                          <span className="t3s-result-page">{s ? `${p.label} › ${s.label}` : p.label}</span>
                        </span>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <p className="t3s-empty" role="status">
                  No settings found
                </p>
              )
            ) : (
              GROUPS.map((g, i) => {
                const items = pages.filter((p) => g.pages.includes(p.id));
                if (!items.length) return null;
                return (
                  <div className="t3s-group" key={g.heading ?? i}>
                    {/* The heading stays outside the group it names, so a screen reader doesn't read the name twice. */}
                    {g.heading && (
                      <h3 className="t3s-group-heading" id={`t3s-group-${i}`}>
                        {g.heading}
                      </h3>
                    )}
                    <div className="t3s-group-items" role="group" aria-labelledby={g.heading ? `t3s-group-${i}` : undefined}>
                      {items.map((p) => {
                        const on = !phone && p.id === page;
                        return (
                          <Fragment key={p.id}>
                            <NavItem page={p} active={on} chevron={phone} onSelect={go} />
                            {on && subnav.length > 0 && <SubNav label={p.label} items={subnav} />}
                          </Fragment>
                        );
                      })}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>

        {/* A phone's list of sections: the device's defaults back, once there's something to restore (#455). */}
        {phone && <PhoneRestoreButton />}
        {!account.enabled && buildChannel === "dev" && (
          <div className="t3s-sidebar-foot">
            <button className="t3s-nav-item" aria-label="No database: connect one" title="No database: connect one" onClick={() => go("advanced")}>
              <SignOut size={16} strokeWidth={2} style={{ transform: "scaleX(-1)" }} />
              <span>No database: connect one</span>
            </button>
          </div>
        )}
        {account.enabled && (
          <div className="t3s-sidebar-foot">
            {account.status === "guest" ? (
              <button className="t3s-nav-item" aria-label="Sign in to sync" title="Sign in to sync" onClick={account.showSignIn}>
                <SignOut size={16} strokeWidth={2} style={{ transform: "scaleX(-1)" }} />
                <span>Sign in to sync</span>
              </button>
            ) : account.profile ? (
              // A row like the sections': the profile's avatar and name, opening Account.
              <button
                className="t3s-nav-item t3s-profile-item"
                data-active={!phone && page === "account"}
                aria-current={!phone && page === "account" ? "page" : undefined}
                title={account.profile.name}
                onClick={() => go("account")}
              >
                <Avatar id={account.profile.avatar} />
                <span>{account.profile.name}</span>
              </button>
            ) : null}
          </div>
        )}
      </nav>

      <Pane appearance={appearance}>
        {!embedded && (
          <header className="t3s-header">
            {phone && (
              <button
                ref={backButton}
                className={iconButtonClass("settings", "t3s-back")}
                data-native-back={nativeBack || undefined}
                aria-label={section ? current.label : "All settings"}
                onClick={back}
              >
                <ChevronLeft size={20} strokeWidth={2.2} />
              </button>
            )}
            {/* T3 Code's breadcrumb: Settings / the page, and in one of its sections, the page as a link back. */}
            <Dialog.Title className="t3s-crumbs">
              <span className="t3s-crumb-root">Settings</span>
              <span className="t3s-crumb-sep" aria-hidden>
                /
              </span>
              {section ? (
                <>
                  {/* Back to the page's list of sections. */}
                  <button className="t3s-crumb-link" onClick={closeSection}>
                    {current.label}
                  </button>
                  <span className="t3s-crumb-sep" aria-hidden>
                    /
                  </span>
                  <span className="t3s-crumb-page">{section.label}</span>
                </>
              ) : (
                <span className="t3s-crumb-page" key={page}>
                  {current.label}
                </span>
              )}
            </Dialog.Title>
            <div className="t3s-header-actions">
              {/* On a phone its label doesn't fit here, and its arrow alone read as a Back that did nothing (#455):
                      it's at the foot of the list of sections there. */}
              {!phone && <DesktopRestoreButton onOpen={onOpenReset} />}
              <Tip content="Close" shortcut="Esc" side="bottom">
                <Dialog.Close className={phone ? iconButtonClass("settings") : "t3s-round"} aria-label="Close settings">
                  {phone ? <Close size={16} strokeWidth={2.4} /> : <X size={16} aria-hidden />}
                </Dialog.Close>
              </Tip>
            </div>
          </header>
        )}

        <div className="t3s-scroll" ref={scroller} data-settings-page-scroll>
          {(!phone || view === "page") && (
            <div className="t3s-page" key={`${page}/${sectionId ?? ""}`} data-move={move ?? undefined}>
              <MemoSettingsPageBody page={page} section={section?.id ?? null} openSection={openSection} />
            </div>
          )}
        </div>
      </Pane>
    </>
  );

  if (embedded)
    return (
      // Named as the window is: by the section open, else Settings.
      <div
        className="t3s"
        data-embedded=""
        data-view={view}
        data-push={push ?? undefined}
        role="region"
        aria-label={view === "page" ? (section?.label ?? current.label) : "Settings"}
        onKeyDown={onRootKeyDown}
      >
        {body}
      </div>
    );

  return body;
}

/**
 * "Restore device defaults" on a computer, as T3 Code's AlertDialog draws a confirmation: a title and what it
 * does, then a muted footer with Cancel and the destructive action at its end. Nested in the Settings window's
 * dialog, so Escape or Cancel closes only this. Cancel takes the first focus.
 */
function ResetDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <AlertDialog.Root open={open} onOpenChange={(o) => onOpenChange(o)}>
      <AlertDialog.Portal>
        {/* Nested in Settings' dialog: Base UI draws a nested backdrop only when forced to. */}
        <AlertDialog.Backdrop className="t3s-alert-backdrop" forceRender />
        <AlertDialog.Popup className="t3s-alert" data-t3="">
          <div className="t3s-alert-head">
            <AlertDialog.Title className="t3s-alert-title">Restore device defaults?</AlertDialog.Title>
            <AlertDialog.Description className="t3s-alert-desc">
              Resets playback, layout, downloads and sounds saved on this device. Your library and add-ons stay as
              they are.
            </AlertDialog.Description>
          </div>
          <div className="t3s-alert-foot">
            <AlertDialog.Close className="btn">Cancel</AlertDialog.Close>
            <button
              type="button"
              className="btn btn-destructive"
              onClick={() => {
                resetPrefs();
                onOpenChange(false);
              }}
            >
              Restore defaults
            </button>
          </div>
        </AlertDialog.Popup>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

type SubNavItem = { key: string; label: string; active: boolean; onClick: () => void };

/**
 * The open page's parts, indented under it on a line, the one shown marked on that line. It unfolds by height as
 * its page opens while the last page's folds away (no fade), and one mark slides along the line between parts.
 */
const SubNav = memo(function SubNav({ label, items }: { label: string; items: SubNavItem[] }) {
  const reduced = prefersReducedMotion();
  const at = items.findIndex((item) => item.active);
  return (
    <motion.div
      className="t3s-subnav-clip"
      initial={reduced ? false : { opacity: 0, y: -4 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: reduced ? 0 : 0.14, ease: [0.23, 1, 0.32, 1] }}
    >
      <div className="t3s-subnav" role="group" aria-label={`${label}: sections`}>
        <span className="t3s-subnav-mark" data-on={at >= 0} style={{ "--i": Math.max(at, 0) } as CSSProperties} aria-hidden />
        {items.map((item) => (
          <button
            key={item.key}
            type="button"
            className="t3s-subnav-item"
            data-active={item.active}
            aria-current={item.active ? "true" : undefined}
            onClick={item.onClick}
          >
            <span>{item.label}</span>
          </button>
        ))}
      </div>
    </motion.div>
  );
});

const OUTLINE_HEADINGS = ".t3s-page .settings-group-title";

/**
 * The card headings of the page shown, the one scrolled to (the last whose top has passed the top of the
 * scroller, or the last of all at the bottom), and a way to scroll to one. Read again as the page changes.
 */
function usePageOutline(scroller: RefObject<HTMLDivElement | null>, enabled: boolean, key: string) {
  // Tagged with the page they were read from, so a page just opened never shows the last one's for a frame.
  const [read, setRead] = useState<{ key: string; labels: string[] }>({ key, labels: [] });
  const labels = read.key === key ? read.labels : [];
  const [active, setActive] = useState(0);
  // While a jump scrolls, the one jumped to stays marked rather than each passed on the way.
  const lock = useRef<number | null>(null);
  const release = useRef<number | undefined>(undefined);

  // Cache heading elements and only re-query on structural DOM changes (not every scroll tick or text change).
  const headingsRef = useRef<HTMLElement[]>([]);
  const headings = () => {
    const list = headingsRef.current;
    if (list.length && list[0].isConnected) return list;
    const fresh = Array.from(scroller.current?.querySelectorAll<HTMLElement>(OUTLINE_HEADINGS) ?? []);
    headingsRef.current = fresh;
    return fresh;
  };
  const atBottom = (root: HTMLElement) =>
    root.scrollHeight > root.clientHeight + 2 && root.scrollTop > 0 && root.scrollTop + root.clientHeight >= root.scrollHeight - 2;

  const spy = () => {
    const root = scroller.current;
    if (!root || lock.current !== null) return;
    const list = headings();
    if (!list.length) return;
    const line = root.getBoundingClientRect().top + 72;
    let at = 0;
    for (let i = 0; i < list.length; i++) {
      if (list[i].getBoundingClientRect().top <= line) at = i;
    }
    if (atBottom(root)) at = list.length - 1;
    setActive((prev) => (prev === at ? prev : at));
  };

  const unlockSoon = (ms: number) => {
    window.clearTimeout(release.current);
    release.current = window.setTimeout(() => {
      lock.current = null;
      // A heading near the end can't reach the top: the one jumped to stays marked at the bottom.
      const root = scroller.current;
      if (root && !atBottom(root)) spy();
    }, ms);
  };

  useEffect(() => {
    const root = scroller.current;
    setActive(0);
    lock.current = null;
    headingsRef.current = [];
    if (!enabled || !root) {
      setRead({ key, labels: [] });
      return;
    }
    let frame = 0;
    let scrollRaf = 0;
    const read = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const fresh = Array.from(root.querySelectorAll<HTMLElement>(OUTLINE_HEADINGS));
        headingsRef.current = fresh;
        const next = fresh.map((h) => h.textContent?.trim() ?? "");
        setRead((prev) =>
          prev.key === key && prev.labels.length === next.length && prev.labels.every((l, i) => l === next[i])
            ? prev
            : { key, labels: next },
        );
        spy();
      });
    };
    read();
    const onScroll = () => {
      if (lock.current !== null) {
        unlockSoon(120);
        return;
      }
      if (!scrollRaf) {
        scrollRaf = requestAnimationFrame(() => {
          scrollRaf = 0;
          spy();
        });
      }
    };
    root.addEventListener("scroll", onScroll, { passive: true });
    const mo = new MutationObserver((records) => {
      for (let i = 0; i < records.length; i++) {
        if (records[i].addedNodes.length > 0 || records[i].removedNodes.length > 0) {
          read();
          return;
        }
      }
    });
    mo.observe(root, { childList: true, subtree: true });
    return () => {
      cancelAnimationFrame(frame);
      cancelAnimationFrame(scrollRaf);
      window.clearTimeout(release.current);
      root.removeEventListener("scroll", onScroll);
      mo.disconnect();
    };
  }, [enabled, key]); // eslint-disable-line react-hooks/exhaustive-deps

  const jump = (i: number) => {
    const root = scroller.current;
    const h = headings()[i];
    if (!root || !h) return;
    const top = h.getBoundingClientRect().top - root.getBoundingClientRect().top + root.scrollTop - 16;
    lock.current = i;
    setActive(i);
    root.scrollTo({ top: Math.max(0, top), behavior: prefersReducedMotion() ? "auto" : "smooth" });
    // Released when the scroll settles, or at once if there was nowhere to go.
    unlockSoon(700);
  };

  return { labels, active, jump };
}

const NavItem = memo(function NavItem({
  page,
  active,
  chevron,
  onSelect,
}: {
  page: (typeof PAGES)[number];
  active: boolean;
  /** A phone's list: each section opens a page of its own. */
  chevron?: boolean;
  onSelect: (id: PageId) => void;
}) {
  // A computer's sidebar draws Lucide's outline icons, as T3 Code's does; a phone's list keeps the app's own.
  const Icon = chevron ? page.icon : NAV_ICONS[page.id];
  return (
    <button
      className="t3s-nav-item"
      data-page={page.id}
      data-active={active}
      aria-current={active ? "page" : undefined}
      aria-label={page.label}
      title={page.label}
      onClick={() => onSelect(page.id)}
    >
      <Icon size={16} strokeWidth={2} aria-hidden />
      <span>{page.label}</span>
      {chevron && <ChevronRight size={18} className="t3s-nav-chevron" aria-hidden />}
    </button>
  );
});

/** Past this far down, or projected past 42% of the sheet's height, letting go closes it. */
const CLOSE_AT = 140;
const FLICK = 0.11;

/** Read the element's live on-screen translateY so grabbing mid-flight never jumps. */
function liveTranslateY(el: HTMLElement): number {
  const tf = getComputedStyle(el).transform;
  if (!tf || tf === "none") return 0;
  if (typeof DOMMatrix !== "undefined") return new DOMMatrix(tf).m42;
  const m = tf.match(/matrix\([^,]+,[^,]+,[^,]+,[^,]+,[^,]+,\s*([^)]+)\)/);
  return m ? Number(m[1]) || 0 : 0;
}

/**
 * A phone's Settings sheet follows a finger down from its grabber or a header, with progressive
 * rubber-band resistance above the top, instantaneous velocity tracking, momentum projection,
 * and interruptible velocity-handed-off spring settle.
 */
function useDragDown(close: () => void) {
  const drag = useRef<{ id: number; startY: number; baseY: number; lastY: number; lastT: number; vy: number; dy: number } | null>(null);
  const anim = useRef<ReturnType<typeof animate> | null>(null);

  const springTo = (el: HTMLElement, target: number, velocity: number, onDone?: () => void) => {
    anim.current?.stop();
    if (prefersReducedMotion()) {
      el.style.transform = target === 0 ? "" : `translateY(${target}px)`;
      onDone?.();
      return;
    }
    const ctrl = animate(
      el,
      { y: target },
      {
        ...springs.bottomSheet,
        velocity,
        onComplete: () => {
          if (anim.current === ctrl) anim.current = null;
          if (target === 0) el.style.transform = "";
          onDone?.();
        },
      },
    );
    anim.current = ctrl;
  };

  return {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      const t = e.target as HTMLElement;
      if (drag.current || e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary)) return;
      if (!t.closest(".t3s-grab, .t3s-list-head, .t3s-header") || t.closest("button, input, a")) return;
      const el = e.currentTarget;
      anim.current?.stop();
      anim.current = null;
      const baseY = liveTranslateY(el);
      el.setPointerCapture(e.pointerId);
      el.style.transition = "none";
      el.style.transform = baseY ? `translateY(${baseY}px)` : "";
      const now = performance.now();
      drag.current = { id: e.pointerId, startY: e.clientY, baseY, lastY: e.clientY, lastT: now, vy: 0, dy: baseY };
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      const now = performance.now();
      const dt = now - d.lastT;
      if (dt > 0) {
        const inst = ((e.clientY - d.lastY) / dt) * 1000;
        d.vy = d.vy === 0 ? inst : inst * 0.6 + d.vy * 0.4;
        d.lastY = e.clientY;
        d.lastT = now;
      }
      const raw = d.baseY + (e.clientY - d.startY);
      const h = e.currentTarget.offsetHeight || window.innerHeight || 600;
      d.dy = raw < 0 ? -rubberband(-raw, h, 0.25) : raw;
      e.currentTarget.style.transform = `translateY(${d.dy}px)`;
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      drag.current = null;
      const el = e.currentTarget;
      const h = el.offsetHeight || window.innerHeight || 600;
      const stale = performance.now() - d.lastT > 80;
      const vy = stale ? 0 : d.vy;
      const projected = d.dy + project(vy, 0.994);
      const shouldClose = vy >= -150 && (d.dy > CLOSE_AT || projected > h * 0.42 || (d.dy > 24 && vy > FLICK * 1000));
      el.style.transition = "";
      if (shouldClose) {
        springTo(el, h, Math.max(0, vy));
        close();
      } else {
        springTo(el, 0, vy);
      }
    },
    onPointerCancel: (e: PointerEvent<HTMLElement>) => {
      if (drag.current?.id !== e.pointerId) return;
      drag.current = null;
      e.currentTarget.style.transition = "";
      springTo(e.currentTarget, 0, 0);
    },
  };
}
