import "../styles/screens.css";
import "../styles/settings-overlay.css";
import "../styles/family-settings-phone.css";
import "../styles/marketplace.css";
import "../styles/settings-family.css";
import { Dialog } from "@base-ui/react/dialog";
import { animate, motion } from "motion/react";
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
import { Avatar } from "./Avatar";
import { ChevronLeft, ChevronRight, Close, Reset, SignOut } from "./icons";
import { iconButtonClass } from "./ui/Button";
import { Tip } from "./ui/Tooltip";
import { useNativeBack } from "./NativeBack";
import { dismissDepth, isTextField, onDismissDepth, prefersReducedMotion, project, rubberband, springs, useFormFactor } from "../lib/ui";
import { useAppleCorners, useSmoothCorners } from "../lib/ui/cornerSmoothing";
import { tvModeAvailable } from "../tv/tvMode";
import { SearchField } from "./ui/SearchField";
import { useAccount } from "../lib/account";
import { buildChannel } from "../lib/platform";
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
import { FamilyResetTray } from "./settings/FamilyTray";
import { DropdownLook } from "./Dropdown";
import { PAGES } from "./settings/pages";
import { GlassScene } from "@glass-sdk/liquid-glass/react";
import { SettingsGlassSwitch } from "./settings/GlassSwitch";
import { SettingsGlassSlider } from "./settings/GlassSlider";
import { SliderProvider } from "./SliderField";
import { SwitchProvider } from "./ui/Switch";

/** The app's colour scheme (`data-scheme`, lib/theme/apply.ts), which the glass is drawn for. */
const onScheme = (change: () => void) => {
  const watch = new MutationObserver(change);
  watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-scheme"] });
  return () => watch.disconnect();
};
const scheme = () => (document.documentElement.dataset.scheme === "light" ? "light" : "dark");

/**
 * Liquid Glass draws with WebGL2 (in a worker). Where there's none (an old webview, a test's DOM, where its
 * engine would throw as it hands the worker its canvas), the window keeps its checkbox switches.
 */
const glassAvailable = typeof WebGL2RenderingContext !== "undefined";

/** The page pane: a Liquid Glass scene, what its switches' and sliders' lenses refract (settings/GlassSwitch.tsx, GlassSlider.tsx). */
function Pane({ appearance, children }: { appearance: "light" | "dark"; children: ReactNode }) {
  if (!glassAvailable) return <div className="t3s-main">{children}</div>;
  return (
    <GlassScene className="t3s-main" appearance={appearance}>
      <SwitchProvider value={SettingsGlassSwitch}>
        <SliderProvider value={SettingsGlassSlider}>{children}</SliderProvider>
      </SwitchProvider>
    </GlassScene>
  );
}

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
  const account = useAccount();
  const prefs = usePrefs();
  const pages = account.enabled ? PAGES : PAGES.filter((p) => p.id !== "account");
  const fallback = pages.find((p) => p.id === "playback")?.id ?? pages[0].id;
  const [page, setPage] = useState<PageId>(fallback);
  // A long page's section open (PAGE_SECTIONS), or null for the page itself: its list of sections.
  const [sectionId, setSection] = useState<string | null>(null);
  // Which way the last move between a page and its sections went, for the page's slide in (settings-overlay.css);
  // null for any other change (another page, a search result), which shows at once.
  // On a computer, moving between pages comes from the side the new one lies on in the sidebar: "next" from below,
  // "prev" from above (Family: views fly in from where they are rather than teleport).
  const [move, setMove] = useState<"in" | "out" | "next" | "prev" | null>(null);
  const openSection = (id: string) => (setMove("in"), setSection(id));
  const closeSection = () => (setMove("out"), setSection(null));
  const section = PAGE_SECTIONS[page]?.find((s) => s.id === sectionId) ?? null;
  const [query, setQuery] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  // A phone has no room for the sidebar beside a page: it shows one or the other, the list of
  // sections first, as a phone's own Settings app does. Back (or Escape) goes from a page to the list.
  const { form, touch } = useFormFactor();
  const phone = form === "phone";
  const [view, setView] = useState<"list" | "page">("list");
  // Which way the phone last went between the list and a page, for the one coming in to push in from that side
  // (settings-overlay.css `data-push`); null when Settings opens, which its sheet's own entrance covers.
  const [push, setPush] = useState<"in" | "out" | null>(null);
  const showView = (next: "list" | "page") => {
    if (next !== view) setPush(next === "page" ? "in" : "out");
    setView(next);
  };
  const [mounted, setMounted] = useState(false);
  // The window, once drawn: its corners, its cards' and its controls' are Apple's continuous ones (useFamilyCorners).
  const [popupEl, setPopupEl] = useState<HTMLDivElement | null>(null);
  useFamilyCorners(popupEl, !phone);
  useEffect(() => setMounted(true), []);
  const appearance = useSyncExternalStore(onScheme, scheme, () => "dark" as const);
  // On iOS the system draws a section's Back, while no menu covers it (lib/platform/nativeBack.ts).
  const backButton = useRef<HTMLButtonElement>(null);
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  // The layers Settings rose over (the profile sheet it opens from stays open below it): only those opened on it cover it.
  const [below, setBelow] = useState(0);
  useEffect(() => {
    if (open) setBelow(dismissDepth());
  }, [open]);
  // Back from a section goes to its page's list of sections, then (on a phone) to the list of pages.
  const back = () => (section ? closeSection() : showView("list"));
  const nativeBack = useNativeBack(backButton, open && phone && view === "page" && layers <= below, ["Settings"], back);
  // Back on a phone's page goes to the list; on the list it closes Settings (#455). The system's Back (iOS's swipe,
  // Android's button and gesture) arrives as Escape (lib/ui/systemBack.ts), so Escape is taken here, before the
  // dialog would close on it (or the sheet below would). A menu open on the page closes first, as it always does.
  useEffect(() => {
    if (!open || !phone) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || dismissDepth() > below) return;
      // A menu's popup (outside the sheet) holding the focus is what Escape closes first.
      const at = document.activeElement;
      if (at && at !== document.body && !at.closest(".t3s")) return;
      // A search with something in it clears itself first.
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
    setView(asked ? "page" : "list");
    setPush(null);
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

  const go = (id: PageId, inSection: string | null = null) => {
    const order = GROUPS.flatMap((g) => g.pages);
    const from = order.indexOf(page);
    const to = order.indexOf(id);
    setPage(id);
    setSection(inSection);
    setMove(phone || id === page || from < 0 || to < 0 ? null : to > from ? "next" : "prev");
    showView("page");
    setQuery("");
  };

  const dragDown = useDragDown(closeSettings);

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

  const [resetArmed, setResetArmed] = useState(false);
  // A computer asks in a Family tray (what's reset, then press and hold), as a phone does.
  const [resetTray, setResetTray] = useState(false);
  useEffect(() => {
    if (!resetArmed) return;
    const t = window.setTimeout(() => setResetArmed(false), 4000);
    return () => window.clearTimeout(t);
  }, [resetArmed]);
  const triggerReset = () => {
    if (!resetArmed) {
      setResetArmed(true);
      return;
    }
    setResetArmed(false);
    resetPrefs();
  };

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
        <SearchField
          ref={searchInput}
          look="plain"
          className="t3s-search"
          value={query}
          onChange={setQuery}
          label="Search settings"
          placeholder="Search"
          kbd="/"
          role="combobox"
          aria-expanded={searching}
          aria-controls="t3s-results"
          aria-activedescendant={searching && results.length ? `t3s-result-${selected}` : undefined}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              if (!results.length) return;
              e.preventDefault();
              const step = e.key === "ArrowDown" ? 1 : -1;
              setSelected((i) => (i + step + results.length) % results.length);
            }
            if (e.key === "Enter" && results[selected]) pick(results[selected]);
          }}
        />

        <div className="t3s-groups">
          {searching ? (
            results.length ? (
              <div className="t3s-results" id="t3s-results" role="listbox" aria-label="Matching settings" ref={resultsList}>
                {results.map((entry, i) => {
                  const p = pageOf(entry.page);
                  const s = sectionOf(entry.page, entry.id);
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
                      <p.icon size={16} strokeWidth={2} />
                      <span className="t3s-result-text">
                        <span className="t3s-result-title">{entry.title}</span>
                        <span className="t3s-result-page">{s ? `${p.label} › ${s.label}` : p.label}</span>
                      </span>
                    </div>
                  );
                })}
              </div>
            ) : (
              <p className="t3s-empty">No settings match “{query.trim()}”.</p>
            )
          ) : (
            GROUPS.map((g, i) => {
              const items = pages.filter((p) => g.pages.includes(p.id));
              if (!items.length) return null;
              return (
                <div className="t3s-group" role="group" aria-label={g.heading} key={g.heading ?? i}>
                  {g.heading && <h3 className="t3s-group-heading">{g.heading}</h3>}
                  {items.map((p) => (
                    <NavItem key={p.id} page={p} active={!phone && p.id === page} chevron={phone} onClick={() => go(p.id)} />
                  ))}
                </div>
              );
            })
          )}
        </div>

        {/* A phone's list of sections: the device's defaults back, once there's something to restore (#455). */}
        {phone && prefsCustomized(prefs) && (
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
        )}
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
              <button
                className="t3s-nav-item"
                data-active={!phone && page === "account"}
                aria-current={!phone && page === "account" ? "page" : undefined}
                aria-label={account.profile.name}
                title={account.profile.name}
                onClick={() => go("account")}
              >
                {!phone && page === "account" && <NavPill />}
                <Avatar id={account.profile.avatar} style={{ width: 18, borderRadius: 5 }} />
                <span>{account.profile.name}</span>
              </button>
            ) : null}
          </div>
        )}
      </nav>

      <Pane appearance={appearance}>
        {!embedded && (
          <header className="t3s-header" data-move={move ?? undefined}>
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
            {/* A computer: the view's name large, where it sits above it small; in a section, a round Back to its page. */}
            {!phone && section && (
              <Tip content={`Back to ${current.label}`} side="bottom">
                <button className="t3s-round t3s-section-back" aria-label={`Back to ${current.label}`} onClick={closeSection}>
                  <ChevronLeft size={17} strokeWidth={2.4} />
                </button>
              </Tip>
            )}
            <Dialog.Title className="t3s-crumbs">
              {/* Always "Settings" first, so the window keeps its name; in a section a computer shows its page instead. */}
              <span className="t3s-crumb-root" data-hidden={section && !phone ? "" : undefined}>
                Settings
              </span>
              {section && !phone && (
                <span className="t3s-crumb-parent" key={current.label}>
                  {current.label}
                </span>
              )}
              <span className="t3s-crumb-sep" aria-hidden>
                /
              </span>
              {section && phone ? (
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
                <span className="t3s-crumb-page" key={`${page}/${sectionId ?? ""}`}>
                  {section?.label ?? current.label}
                </span>
              )}
            </Dialog.Title>
            <div className="t3s-header-actions">
              {/* On a phone its label doesn't fit here, and its arrow alone read as a Back that did nothing (#455):
                      it's at the foot of the list of sections there. */}
              {!phone && (
                <Tip
                  content="Resets all preferences saved on this device (playback, layout, downloads, sounds)"
                  multiline
                  side="bottom"
                  disabled={!prefsCustomized(prefs)}
                >
                  <button
                    className="t3s-ghost"
                    disabled={!prefsCustomized(prefs)}
                    onClick={() => setResetTray(true)}
                    aria-haspopup="dialog"
                  >
                    <Reset size={14} strokeWidth={2.2} />
                    <span className="t3s-ghost-label">Restore device defaults</span>
                  </button>
                </Tip>
              )}
              <Tip content="Close" shortcut="Esc" side="bottom">
                <Dialog.Close className={phone ? iconButtonClass("settings") : "t3s-round"} aria-label="Close settings">
                  <Close size={phone ? 16 : 15} strokeWidth={2.4} />
                </Dialog.Close>
              </Tip>
            </div>
          </header>
        )}

        <div className="t3s-scroll" ref={scroller}>
          {(!phone || view === "page") && (
            <div className="t3s-page" key={`${page}/${sectionId ?? ""}`} data-move={move ?? undefined}>
              <SettingsPageBody page={page} section={section?.id ?? null} openSection={openSection} />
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

  return (
    <Dialog.Root
      // Drawn closed first: a dialog that's open from its first render (the first time Settings is asked for,
      // before App.tsx has it loaded) shows without its opening motion.
      open={open && mounted}
      onOpenChange={(o, details) => {
        if (o) return;
        // A Family tray (the reset's, a row's) sits outside the window in the page: a press in it isn't a press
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
        <Dialog.Backdrop className="t3s-backdrop" />
        {!phone && <WindowShape el={popupEl} />}
        <Dialog.Popup
          ref={setPopupEl}
          className="t3s"
          data-family={phone ? undefined : ""}
          data-view={phone ? view : undefined}
          data-push={phone ? (push ?? undefined) : undefined}
          aria-label="Settings"
          {...(phone ? dragDown : {})}
          onKeyDown={onRootKeyDown}
        >
          {phone && (
            <div className="t3s-grab" aria-hidden>
              <div className="t3s-grabber" />
            </div>
          )}
          <DropdownLook.Provider value={phone ? "default" : "family"}>{body}</DropdownLook.Provider>
          {!phone && <FamilyResetTray open={resetTray} onClose={() => setResetTray(false)} onConfirmReset={resetPrefs} />}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The window's corner radius on a computer, and its pane's (the window's less the pane's 8px inset): concentric. */
const WINDOW_RADIUS = 30;
const PANE_RADIUS = 22;
/** Controls in a card's row: the card's radius less the row's 11px inset, so their corners follow the card's. */
const CONTROLS = ".settings-card :is(.text-field, .btn, .select-trigger, .slider-field-box)";

/**
 * Apple's continuous corners ("squircles", lib/ui/cornerSmoothing.ts) on everything rounded in a computer's Settings:
 * the page pane, the cards, the sidebar's pill and search, and the controls in the cards, each a mask drawn to its
 * size and kept to it. WebKit (the Mac app) has no CSS `corner-shape`, so without these they'd be plain arcs.
 */
function useFamilyCorners(el: HTMLElement | null, on: boolean) {
  const ref = useMemo(() => ({ current: el }), [el]);
  const active = on && !!el;
  useSmoothCorners(ref, ".t3s-main", PANE_RADIUS, 60, active);
  useSmoothCorners(ref, ".settings-card", 20, 60, active);
  useSmoothCorners(ref, ".settings-subcard", 14, 60, active);
  useSmoothCorners(ref, ".t3s-nav-pill, .t3s-result", 12, 60, active);
  useSmoothCorners(ref, ".t3s-search", 18, 60, active);
  useSmoothCorners(ref, CONTROLS, 9, 60, active);
}

/**
 * The window's own squircle: a mask on it, and its shadow and rim drawn in the same outline behind it (settings-
 * family.css `.t3s-shadow`), since a mask would cut a box-shadow away. Same box as the window: fixed, centred.
 */
function WindowShape({ el }: { el: HTMLElement | null }) {
  const ref = useMemo(() => ({ current: el }), [el]);
  const corners = useAppleCorners(ref, WINDOW_RADIUS, 60, !!el);
  useLayoutEffect(() => {
    if (!el || !corners.mask) return;
    for (const prefix of ["", "-webkit-"]) {
      el.style.setProperty(`${prefix}mask-image`, corners.mask);
      el.style.setProperty(`${prefix}mask-size`, "100% 100%");
      el.style.setProperty(`${prefix}mask-repeat`, "no-repeat");
    }
  }, [el, corners.mask]);
  if (!corners.active) return null;
  return (
    <svg className="t3s-shadow" width={corners.width} height={corners.height} viewBox={`0 0 ${corners.width} ${corners.height}`} aria-hidden>
      <path d={corners.strokePath(0)} />
    </svg>
  );
}

function NavItem({
  page,
  active,
  chevron,
  onClick,
}: {
  page: (typeof PAGES)[number];
  active: boolean;
  /** A phone's list: each section opens a page of its own. */
  chevron?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      className="t3s-nav-item"
      data-page={page.id}
      data-active={active}
      aria-current={active ? "page" : undefined}
      aria-label={page.label}
      title={page.label}
      onClick={onClick}
    >
      {active && <NavPill />}
      <page.icon size={16} strokeWidth={2} />
      <span>{page.label}</span>
      {chevron && <ChevronRight size={18} className="t3s-nav-chevron" aria-hidden />}
    </button>
  );
}

/** The page you're on in the sidebar: one pill that glides from the page you left to this one (settings-family.css). */
function NavPill() {
  return (
    <motion.i
      layoutId="t3s-nav-pill"
      className="t3s-nav-pill"
      aria-hidden
      transition={prefersReducedMotion() ? { duration: 0 } : springs.tabs}
    />
  );
}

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
