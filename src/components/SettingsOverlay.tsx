import "../styles/screens.css";
import "../styles/family-settings-phone.css";
import "../styles/marketplace.css";
import "../styles/settings-t3.css";
import { AlertDialog } from "@base-ui/react/alert-dialog";
import { Dialog } from "@base-ui/react/dialog";
import { GlassScene } from "@glass-sdk/liquid-glass/react";
import {
  Bell, Captions, Cloud, Flame, Gamepad2, Info, Keyboard, Layers, LayoutGrid, Palette, Play, Puzzle, RotateCcw, Search as SearchIcon, Settings2, Store, UserRound, X, type LucideIcon,
} from "lucide-react";
import { memo, useCallback, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from "react";
import { buildChannel } from "../lib/platform";
import { closeSettings, prefsCustomized, resetPrefs, sectionOf, usePrefs, useSettingsOverlay, type PageId } from "../lib/settings";
import type { SettingEntry } from "../lib/settings/catalog";
import { useAppliedScheme } from "../lib/theme";
import { glassUsable, useFormFactor } from "../lib/ui";
import { preloadSettingsPage, SettingsPageBody } from "../screens/settings/SettingsPageBody";
import { Avatar } from "./Avatar";
import { DropdownLook } from "./Dropdown";
import { SignOut } from "./icons";
import { SettingsGlassSlider } from "./settings/GlassSlider";
import { SettingsGlassSwitch } from "./settings/GlassSwitch";
import { PAGES } from "./settings/pages";
import { PhoneFamilySettings } from "./settings/PhoneFamilySettings";
import { ALL_SECTIONS } from "./settings/rows";
import { revealSetting, useSettingsShell } from "./shared/settingsShared";
import { SliderProvider } from "./SliderField";
import { SwitchProvider } from "./ui/Switch";
import { Tip } from "./ui/Tooltip";

const MemoSettingsPageBody = memo(SettingsPageBody);
const noSection = () => {};

/** Snappy GPU-only exit duration for desktop Settings. */
const EXIT_FAST_STYLE: CSSProperties = { transitionDuration: "80ms" };

/** Leaf subscriber for "Restore device defaults" so pref toggles never re-render SettingsOverlay. */
const DesktopRestoreButton = memo(function DesktopRestoreButton({ onOpen }: { onOpen: () => void }) {
  const prefs = usePrefs();
  return (
    <button className="t3s-ghost" disabled={!prefsCustomized(prefs)} onClick={onOpen} aria-haspopup="dialog" title="Restore device defaults">
      <RotateCcw size={14} aria-hidden />
      <span className="t3s-ghost-label">Restore device defaults</span>
    </button>
  );
});
function Pane({ appearance, children }: { appearance: "light" | "dark"; children: ReactNode }) {
  if (!glassUsable()) return <div className="t3s-main">{children}</div>;
  return (
    <GlassScene className="t3s-main" appearance={appearance}>
      <SwitchProvider value={SettingsGlassSwitch}>
        <SliderProvider value={SettingsGlassSlider}>{children}</SliderProvider>
      </SwitchProvider>
    </GlassScene>
  );
}

const NAV_ICONS: Record<PageId, LucideIcon> = {
  account: UserRound, playback: Play, sources: Layers, subtitles: Captions, appearance: Palette,
  browsing: LayoutGrid, anime: Flame, notifications: Bell, controls: Keyboard, controller: Gamepad2,
  marketplace: Store, addons: Puzzle, services: Cloud, advanced: Settings2, about: Info,
};

const GROUPS: { heading?: string; pages: PageId[] }[] = [
  { pages: ["playback", "subtitles", "appearance", "browsing", "anime", "notifications"] },
  { heading: "Input", pages: ["controls", "controller"] },
  { heading: "Sources", pages: ["sources", "marketplace", "addons", "services"] },
  { heading: "System", pages: ["advanced", "about"] },
];

export type SettingsHead = { label: string; back: () => void };

export function SettingsOverlay(props: { embedded?: boolean; onExit?: () => void; onHead?: (head: SettingsHead) => void } = {}) {
  return useFormFactor().form === "phone" ? <PhoneFamilySettings {...props} /> : <DesktopSettingsOverlay {...props} />;
}

function DesktopSettingsOverlay({ embedded = false, onExit, onHead }: { embedded?: boolean; onExit?: () => void; onHead?: (head: SettingsHead) => void } = {}) {
  const { open, page: requested, settingId } = useSettingsOverlay();
  const [mounted, setMounted] = useState(false);
  useEffect(() => setMounted(true), []);
  const lastPageRef = useRef<PageId>("playback");
  const popup = useRef<HTMLDivElement>(null);
  const rootKeyRef = useRef<((e: ReactKeyboardEvent<HTMLElement>) => void) | null>(null);
  const [resetTray, setResetTray] = useState(false);
  const openResetTray = useCallback(() => setResetTray(true), []);
  const handleRootKeyDown = useCallback((e: ReactKeyboardEvent<HTMLElement>) => rootKeyRef.current?.(e), []);

  if (embedded) {
    return (
      <DesktopSettingsContent
        embedded
        open={open}
        requested={requested}
        requestedSettingId={settingId}
        lastPageRef={lastPageRef}
        onExit={onExit}
        onHead={onHead}
        onOpenReset={openResetTray}
        rootKeyRef={rootKeyRef}
      />
    );
  }

  const exitStyle = !open ? EXIT_FAST_STYLE : undefined;
  return (
    <Dialog.Root
      open={open && mounted}
      onOpenChange={(o, details) => {
        if (o) return;
        const t = details?.event?.target;
        const inTray = t instanceof Element && !!t.closest(".ft-backdrop");
        if ((details?.reason === "outside-press" && inTray) || (details?.reason === "escape-key" && document.querySelector(".ft-backdrop"))) {
          details.cancel?.();
          return;
        }
        closeSettings();
      }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="t3s-backdrop" data-t3="" style={exitStyle} />
        <Dialog.Popup ref={popup} initialFocus={popup} tabIndex={-1} className="t3s" data-t3="" style={exitStyle} aria-label="Settings" onKeyDown={handleRootKeyDown}>
          <DropdownLook.Provider value="t3">
            <DesktopSettingsContent
              embedded={false}
              open={open}
              requested={requested}
              requestedSettingId={settingId}
              lastPageRef={lastPageRef}
              onExit={onExit}
              onHead={onHead}
              onOpenReset={openResetTray}
              rootKeyRef={rootKeyRef}
            />
          </DropdownLook.Provider>
          <AlertDialog.Root open={resetTray} onOpenChange={setResetTray}>
            <AlertDialog.Portal>
              <AlertDialog.Backdrop className="t3s-alert-backdrop" forceRender />
              <AlertDialog.Popup className="t3s-alert" data-t3="">
                <div className="t3s-alert-head">
                  <AlertDialog.Title className="t3s-alert-title">Restore device defaults?</AlertDialog.Title>
                  <AlertDialog.Description className="t3s-alert-desc">Resets playback, layout, downloads and sounds saved on this device. Your library and add-ons stay as they are.</AlertDialog.Description>
                </div>
                <div className="t3s-alert-foot">
                  <AlertDialog.Close className="btn">Cancel</AlertDialog.Close>
                  <button type="button" className="btn btn-destructive" onClick={() => { resetPrefs(); setResetTray(false); }}>Restore defaults</button>
                </div>
              </AlertDialog.Popup>
            </AlertDialog.Portal>
          </AlertDialog.Root>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function DesktopSettingsContent({
  embedded, open, requested, requestedSettingId, lastPageRef, onExit, onHead, onOpenReset, rootKeyRef,
}: {
  embedded: boolean; open: boolean; requested: PageId | null | undefined; requestedSettingId?: string | null; lastPageRef: RefObject<PageId>;
  onExit?: () => void; onHead?: (head: SettingsHead) => void; onOpenReset: () => void;
  rootKeyRef: RefObject<((e: ReactKeyboardEvent<HTMLElement>) => void) | null>;
}) {
  const { touch } = useFormFactor();
  const appearance = useAppliedScheme();
  const [selected, setSelected] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const resultsList = useRef<HTMLDivElement>(null);

  const transform = useCallback((list: SettingEntry[]) => (touch ? list : list.filter((e) => e.id !== "swipeGestures")), [touch]);
  const s = useSettingsShell({ visible: open, requested, requestedSettingId, initialPage: lastPageRef.current, transform });
  lastPageRef.current = s.page;

  useEffect(() => { scroller.current?.scrollTo({ top: 0 }); }, [s.page]);
  useEffect(() => {
    if (onHead) onHead({ label: s.current.label, back: onExit ?? closeSettings });
  }, [onHead, onExit, s.current.label]);
  useEffect(() => setSelected(0), [s.query]);
  useEffect(() => { resultsList.current?.querySelector(`[data-index="${selected}"]`)?.scrollIntoView({ block: "nearest" }); }, [selected]);
  useEffect(() => {
    if (!s.target || !scroller.current) return;
    const root = scroller.current;
    const entry = s.target.entry;
    let watch: MutationObserver | undefined;
    let giveUp: ReturnType<typeof setTimeout> | undefined;
    const settle = () => {
      watch?.disconnect();
      clearTimeout(giveUp);
      s.setTarget(null);
    };
    const frame = requestAnimationFrame(() => {
      if (revealSetting(root, entry)) return settle();
      watch = new MutationObserver(() => { if (revealSetting(root, entry)) settle(); });
      watch.observe(root, { childList: true, subtree: true });
      giveUp = setTimeout(settle, 5000);
    });
    return () => {
      cancelAnimationFrame(frame);
      watch?.disconnect();
      clearTimeout(giveUp);
    };
  }, [s.target, s.page]);

  const go = useCallback((id: PageId) => { s.setPage(id); s.setQuery(""); }, [s.setPage, s.setQuery]);
  const pick = (entry: SettingEntry) => { go(entry.page); s.setTarget({ entry }); };
  const focusSearch = () => {
    const input = searchInput.current;
    if (!input || getComputedStyle(input.closest(".t3s-search") ?? input).display === "none") return false;
    input.focus();
    input.select();
    return true;
  };
  const onRootKeyDown = (e: ReactKeyboardEvent<HTMLElement>) => {
    const mod = (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey;
    const k = e.key.toLowerCase();
    if (mod && (k === "f" || k === "k")) { if (focusSearch()) { e.preventDefault(); e.stopPropagation(); } return; }
    if (e.key === "/" && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) && !e.metaKey && !e.ctrlKey && !e.altKey && focusSearch()) e.preventDefault();
  };
  rootKeyRef.current = onRootKeyDown;
  const body = (
    <>
      <nav className="t3s-sidebar" aria-label="Settings pages">
        <div className="t3s-nav-scroll">
          <div className="t3s-search">
            <SearchIcon size={16} aria-hidden />
            <input
              ref={searchInput} className="t3s-search-input" type="text" value={s.query} onChange={(e) => s.setQuery(e.target.value)}
              placeholder="Search" aria-label="Search settings" role="combobox" aria-autocomplete="list"
              aria-expanded={s.searching && s.results.length > 0} aria-controls={s.searching && s.results.length ? "t3s-results" : undefined}
              aria-activedescendant={s.searching && s.results.length ? `t3s-result-${selected}` : undefined}
              onKeyDown={(e) => {
                if (e.nativeEvent.isComposing) return;
                if (e.key === "Escape" && s.query) { e.preventDefault(); e.stopPropagation(); s.setQuery(""); return; }
                if ((e.key === "ArrowDown" || e.key === "ArrowUp") && s.results.length) { e.preventDefault(); setSelected((i) => (i + (e.key === "ArrowDown" ? 1 : -1) + s.results.length) % s.results.length); }
                if (e.key === "Enter" && s.results[selected]) pick(s.results[selected]);
              }}
            />
            {s.searching ? (
              <button type="button" className="t3s-search-clear" aria-label="Clear settings search" onClick={() => { s.setQuery(""); searchInput.current?.focus(); }}><X size={12} aria-hidden /></button>
            ) : (
              <kbd className="t3s-kbd">/</kbd>
            )}
          </div>

          <div className="t3s-groups">
            {s.searching ? (
              s.results.length ? (
                <div className="t3s-results" id="t3s-results" role="listbox" aria-label="Settings search results" ref={resultsList}>
                  {s.results.map((entry, i) => {
                    const p = s.pageOf(entry.page);
                    const sec = sectionOf(entry.page, entry.id);
                    const Icon = NAV_ICONS[entry.page];
                    return (
                      <div key={entry.id} id={`t3s-result-${i}`} data-index={i} className="t3s-result" role="option" aria-selected={i === selected} onMouseMove={() => i !== selected && setSelected(i)} onMouseDown={(e) => e.preventDefault()} onClick={() => pick(entry)}>
                        <Icon size={16} aria-hidden />
                        <span className="t3s-result-text">
                          <span className="t3s-result-title">{entry.title}</span>
                          <span className="t3s-result-page">{sec ? `${p.label} › ${sec.label}` : p.label}</span>
                        </span>
                      </div>
                    );
                  })}
                </div>
              ) : (
                <p className="t3s-empty" role="status">No settings found</p>
              )
            ) : (
              GROUPS.map((g, i) => {
                const items = s.pages.filter((p) => g.pages.includes(p.id));
                if (!items.length) return null;
                return (
                  <div className="t3s-group" key={g.heading ?? i}>
                    {g.heading && <h3 className="t3s-group-heading" id={`t3s-group-${i}`}>{g.heading}</h3>}
                    <div className="t3s-group-items" role="group" aria-labelledby={g.heading ? `t3s-group-${i}` : undefined}>
                      {items.map((p) => <NavItem key={p.id} page={p} active={p.id === s.page} onSelect={go} />)}
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>

        {!s.account.enabled && buildChannel === "dev" && (
          <div className="t3s-sidebar-foot">
            <button className="t3s-nav-item" aria-label="No database: connect one" title="No database: connect one" onClick={() => go("advanced")}>
              <SignOut size={16} strokeWidth={2} style={{ transform: "scaleX(-1)" }} /><span>No database: connect one</span>
            </button>
          </div>
        )}
        {s.account.enabled && (
          <div className="t3s-sidebar-foot">
            {s.account.status === "guest" ? (
              <button className="t3s-nav-item" aria-label="Sign in to sync" title="Sign in to sync" onClick={s.account.showSignIn}>
                <SignOut size={16} strokeWidth={2} style={{ transform: "scaleX(-1)" }} /><span>Sign in to sync</span>
              </button>
            ) : s.account.profile ? (
              <button className="t3s-nav-item t3s-profile-item" data-active={s.page === "account"} aria-current={s.page === "account" ? "page" : undefined} title={s.account.profile.name} onClick={() => go("account")}>
                <Avatar id={s.account.profile.avatar} /><span>{s.account.profile.name}</span>
              </button>
            ) : null}
          </div>
        )}
      </nav>

      <Pane appearance={appearance}>
        {!embedded && (
          <header className="t3s-header">
            <Dialog.Title className="t3s-crumbs">
              <span className="t3s-crumb-root">Settings</span><span className="t3s-crumb-sep" aria-hidden>/</span>
              <span className="t3s-crumb-page">{s.current.label}</span>
            </Dialog.Title>
            <div className="t3s-header-actions">
              <DesktopRestoreButton onOpen={onOpenReset} />
              <Tip content="Close" shortcut="Esc" side="bottom">
                <Dialog.Close className="t3s-round" aria-label="Close settings"><X size={16} aria-hidden /></Dialog.Close>
              </Tip>
            </div>
          </header>
        )}
        <div className="t3s-scroll" ref={scroller} data-settings-page-scroll>
          <div className="t3s-page" key={s.page} data-page={s.page}>
            <MemoSettingsPageBody page={s.page} section={ALL_SECTIONS} openSection={noSection} />
          </div>
        </div>
      </Pane>
    </>
  );

  if (embedded) return <div className="t3s" data-t3="" data-embedded="" role="region" aria-label={s.current.label} onKeyDown={onRootKeyDown}>{body}</div>;

  return body;
}

const NavItem = memo(function NavItem({
  page,
  active,
  onSelect,
}: {
  page: (typeof PAGES)[number];
  active: boolean;
  onSelect: (id: PageId) => void;
}) {
  const Icon = NAV_ICONS[page.id];
  const warm = () => preloadSettingsPage(page.id);
  return (
    <button
      className="t3s-nav-item"
      data-page={page.id}
      data-active={active}
      aria-current={active ? "page" : undefined}
      aria-label={page.label}
      title={page.label}
      onPointerEnter={warm}
      onFocus={warm}
      onClick={() => onSelect(page.id)}
    >
      <Icon size={16} strokeWidth={2} aria-hidden />
      <span>{page.label}</span>
    </button>
  );
});
