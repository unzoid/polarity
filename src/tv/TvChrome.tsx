import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import logo from "../assets/polarity-white.png";
import { Avatar } from "../components/Avatar";
import { Calendar, Close, Desktop, Power, Profile, Search, Settings, Tv, Users, WatchParty } from "../components/icons";
import { Button, IconButton } from "../components/ui/Button";
import { TOAST_OUT_MS, Toast } from "../components/ui/Toast";
import { useAccount } from "../lib/account";
import { friendsAvailable, setFriendsOpen, useFriends } from "../lib/friends";
import { t, useLocale, useT, type PlainKey } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { useSettings } from "../lib/net";
import { partyAvailable, setJoinPartyOpen, setPartyMenuOpen, useParty } from "../lib/party";
import { appWindow } from "../lib/platform";
import { rootTab, useNavigation, useRouter, type TabRoute } from "../lib/router";
import { shortcutText, usePref } from "../lib/settings";
import { usePresence } from "../lib/ui";
import { dismissNotice, useControllerNotice, useGamepadConnected, usePadFamily, type Button as PadKey, type ControllerNotice, type PadFamily } from "./gamepad";
import { buttonFor, usePadBindings, type NavAction, type PadButton, type PlayerPadAction } from "./padBindings";
import { useBack, useFocusTrap } from "./shell";
import { setTvMode } from "./tvMode";

const tvTab = (route: TabRoute, labelKey: PlainKey): { route: TabRoute; readonly label: string } => {
  const entry = { route } as { route: TabRoute; label: string };
  Object.defineProperty(entry, "label", { enumerable: true, get: () => t(labelKey) });
  return entry;
};

export const TV_TABS: { route: TabRoute; readonly label: string }[] = [
  tvTab({ name: "search" }, "nav.search"),
  tvTab({ name: "home" }, "nav.home"),
  tvTab({ name: "discover", type: "series" }, "nav.series"),
  tvTab({ name: "discover", type: "movie" }, "nav.movies"),
  tvTab({ name: "anime" }, "nav.anime"),
  tvTab({ name: "library" }, "nav.library"),
];

const CALENDAR_TAB = tvTab({ name: "calendar" }, "nav.calendar");

export function sameTab(a: TabRoute, b: TabRoute) {
  if (a.name !== b.name) return false;
  if (a.name === "discover" && b.name === "discover") {
    return a.type === b.type && a.catalog === b.catalog && a.genre === b.genre;
  }
  return true;
}

function tabKey(r: TabRoute) {
  return r.name === "discover" ? `${r.name}:${r.type}:${r.catalog ?? ""}:${r.genre ?? ""}` : r.name;
}

export function useTvTabs() {
  const tr = useT();
  const { data: settings } = useSettings();
  const animeEnabled = usePref("animeEnabled");
  const showCalendar = !!settings?.showCalendar;
  return useMemo(() => {
    const tabs = animeEnabled ? TV_TABS : TV_TABS.filter((tab) => tab.route.name !== "anime");
    return showCalendar ? [...tabs, CALENDAR_TAB] : tabs;
  }, [animeEnabled, showCalendar, tr]);
}

export const TvNav = memo(function TvNav({ onMenu }: { onMenu: () => void }) {
  const tr = useT();
  const { stack, tab } = useRouter();
  const active = rootTab(stack);
  const { profile } = useAccount();
  const tabs = useTvTabs();
  const tabsRef = useRef<HTMLElement>(null);
  const activeKey = tabKey(active);
  useEffect(() => {
    const nav = tabsRef.current;
    if (nav?.contains(document.activeElement)) nav.querySelector<HTMLElement>('[aria-current="page"]')?.focus({ preventScroll: true });
  }, [activeKey]);

  return (
    <header className="tv-nav" data-nav-memory data-nav-prefer-entry data-nav-lock-x>
      <button className="tv-nav-me" onClick={onMenu} aria-label={tr("nav.tv.menu")}>{profile ? <Avatar id={profile.avatar} /> : <Tv size={28} />}</button>
      <img className="tv-nav-brand wordmark" src={logo} alt="Polarity" draggable={false} />
      <nav ref={tabsRef} className="tv-nav-tabs" aria-label={tr("nav.sections")} data-nav-keep>
        {tabs.map((item) => {
          const current = sameTab(item.route, active);
          return (
            <button key={tabKey(item.route)} className="tv-nav-tab" data-icon={item.route.name === "search" || undefined} aria-current={current ? "page" : undefined} aria-label={item.label} data-nav-entry={current || undefined} onClick={() => tab(item.route)}>
              {item.route.name === "search" ? <Search size={26} /> : item.label}
            </button>
          );
        })}
      </nav>
      <Clock />
    </header>
  );
});

const CLOCK_OPTIONS: Intl.DateTimeFormatOptions = { hour: "numeric", minute: "2-digit" };

const Clock = memo(function Clock() {
  const { locale } = useLocale();
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    let timer = window.setTimeout(function tick() {
      setNow(new Date());
      timer = window.setTimeout(tick, 60_000 - (Date.now() % 60_000));
    }, 60_000 - (Date.now() % 60_000));
    return () => window.clearTimeout(timer);
  }, []);
  return <time className="tv-clock tabular">{formatDate(now, CLOCK_OPTIONS, locale)}</time>;
});

const MENU_OUT_MS = 160;

/** The side menu: profiles, back to desktop mode, quit. Subscribes to live stores only while open. */
export const TvMenu = memo(function TvMenu({ open = true, onClose }: { open?: boolean; onClose: () => void }) {
  const { shown, leaving } = usePresence(open ? true : null, MENU_OUT_MS);
  if (!shown) return null;
  return <TvMenuContent open={open} leaving={leaving} onClose={onClose} />;
});

function TvMenuContent({ open, leaving, onClose }: { open: boolean; leaving: boolean; onClose: () => void }) {
  const tr = useT();
  const active = open && !leaving;
  const account = useAccount();
  const { tab } = useNavigation();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref, active);
  useBack(active, onClose);
  const party = useParty();
  const { data: settings } = useSettings();
  const friendsState = useFriends();
  const waiting = friendsState.invites.length + friendsState.entries.filter((e) => e.state === "pending" && e.incoming).length;
  const me = account.profile;
  const others = me ? account.profiles.filter((p) => p.id !== me.id) : [];
  const ready = account.enabled && account.status === "ready";
  const hasAccountItems = account.enabled && (others.length > 0 || account.status === "ready" || account.status === "guest");
  const go = (fn: () => void) => () => (onClose(), fn());

  return (
    <div className="tv-menu-layer" data-leaving={leaving || undefined} inert={leaving || undefined} onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div className="tv-menu" ref={ref} data-nav-scope role="dialog" aria-label={tr("nav.tv.menu")}>
        {me && (
          <div className="tv-menu-me">
            <Avatar id={me.avatar} />
            <div>
              <strong>{me.name}</strong>
              {account.user?.email && <span>{account.user.email}</span>}
            </div>
          </div>
        )}
        <div className="tv-menu-list">
          {others.map((p) => <button key={p.id} className="tv-menu-item" onClick={() => void account.chooseProfile(p)}><Avatar id={p.avatar} />{p.name}</button>)}
          {ready && <button className="tv-menu-item" onClick={() => account.switchProfile("pick")}><Profile size={28} /> {tr("nav.tv.switchProfile")}</button>}
          {ready && partyAvailable() && (
            <button className="tv-menu-item" onClick={go(() => (party && !party.knocking ? setPartyMenuOpen(true) : setJoinPartyOpen(true)))}>
              <WatchParty size={28} />
              {party && !party.knocking ? tr("nav.tv.watchPartyCount", { count: party.members.length }) : tr("social.joinWatchParty")}
            </button>
          )}
          {ready && friendsAvailable() && (
            <button className="tv-menu-item" onClick={go(() => setFriendsOpen(true))}>
              <Users size={28} /> {tr("nav.friends")}
              {waiting > 0 && <span className="tv-menu-count">{waiting}</span>}
            </button>
          )}
          {account.enabled && account.status === "guest" && <button className="tv-menu-item" onClick={account.showSignIn}><Profile size={28} /> {tr("nav.tv.signIn")}</button>}
          {hasAccountItems && <div className="tv-menu-sep" />}
          {!settings?.showCalendar && <button className="tv-menu-item" onClick={go(() => tab({ name: "calendar" }))}><Calendar size={28} /> {tr("nav.calendar")}</button>}
          <button className="tv-menu-item" onClick={go(() => tab({ name: "settings" }))}><Settings size={28} /> {tr("nav.settings")}</button>
          <button className="tv-menu-item" onClick={() => setTvMode(false)}>
            <Desktop size={28} /> {tr("nav.tv.desktopMode")}
            {shortcutText("toggleTv") && <kbd className="tv-menu-kbd">{shortcutText("toggleTv")}</kbd>}
          </button>
          <button className="tv-menu-item" onClick={() => void appWindow.close()}><Power size={28} /> {tr("nav.tv.quit")}</button>
        </div>
        <button className="tv-menu-close" onClick={onClose} aria-label={tr("nav.tv.closeMenu")} tabIndex={-1}><Close size={24} /></button>
      </div>
    </div>
  );
}

const HINTS: { actions: NavAction[]; labelKey: PlainKey }[] = [
  { actions: ["select"], labelKey: "nav.tv.hintSelect" },
  { actions: ["back"], labelKey: "nav.back" },
  { actions: ["options"], labelKey: "nav.tv.hintOptions" },
  { actions: ["search"], labelKey: "nav.search" },
  { actions: ["prevTab", "nextTab"], labelKey: "nav.sections" },
  { actions: ["menu"], labelKey: "nav.tv.menu" },
];

export const TvHints = memo(function TvHints() {
  const tr = useT();
  const connected = useGamepadConnected();
  const padHints = usePref("padHints");
  const bindings = usePadBindings();
  if (!connected || !padHints) return null;
  return (
    <div className="tv-hints" aria-hidden>
      {HINTS.map((h) => {
        const glyphs = h.actions.map((a) => buttonFor(bindings, "nav", a)).filter((b): b is PadButton => !!b);
        return glyphs.length === h.actions.length && (
          <span key={h.actions.join("+")} className="tv-hint">
            {glyphs.map((g) => <PadGlyph key={g} button={g} />)}
            {tr(h.labelKey)}
          </span>
        );
      })}
    </div>
  );
});

type GlyphButton = Exclude<PadKey, "up" | "down" | "left" | "right">;
const shape = (d: ReactNode) => <svg viewBox="0 0 16 16" width="0.95em" height="0.95em" fill="none" stroke="currentColor" strokeWidth={2.2} strokeLinejoin="round">{d}</svg>;

const LABELS: Record<PadFamily, Record<GlyphButton, ReactNode>> = {
  xbox: { a: "A", b: "B", x: "X", y: "Y", lb: "LB", rb: "RB", view: "View", menu: "☰" },
  playstation: {
    a: shape(<path d="M3.5 3.5l9 9M12.5 3.5l-9 9" strokeLinecap="round" />),
    b: shape(<circle cx="8" cy="8" r="5" />),
    x: shape(<rect x="3.25" y="3.25" width="9.5" height="9.5" rx="0.5" />),
    y: shape(<path d="M8 2.75l5.5 9.5h-11z" />),
    lb: "L1", rb: "R1", view: "Create", menu: "☰",
  },
  nintendo: { a: "B", b: "A", x: "Y", y: "X", lb: "L", rb: "R", view: "−", menu: "+" },
};

export const PadGlyph = memo(function PadGlyph({ button }: { button: GlyphButton }) {
  const label = LABELS[usePadFamily()][button];
  return <span className="pad-glyph" data-wide={(typeof label === "string" && label.length > 1) || undefined} aria-hidden>{label}</span>;
});

export function usePadGlyph(tv: boolean) {
  const connected = useGamepadConnected();
  const bindings = usePadBindings();
  return (...actions: PlayerPadAction[]) => {
    const button = tv && connected ? buttonFor(bindings, "player", ...actions) : undefined;
    return button ? <PadGlyph button={button} /> : null;
  };
}

export const ControllerToast = memo(function ControllerToast({ tv }: { tv: boolean }) {
  const tr = useT();
  const live = useControllerNotice();
  const suggestTvMode = usePref("suggestTvMode");
  const controllerAlerts = usePref("controllerAlerts");
  const liveOfferTv = !tv && live?.kind === "connected" && suggestTvMode;
  const show = !!live && (controllerAlerts || liveOfferTv);
  const { shown: notice, leaving } = usePresence(show ? live : null, TOAST_OUT_MS);
  const offerTv = !tv && notice?.kind === "connected" && suggestTvMode;
  const awaiting = !!notice?.awaitingPress;
  const menuButton = buttonFor(usePadBindings(), "nav", "menu");

  useEffect(() => {
    if (!show || !live) return;
    const t = window.setTimeout(dismissNotice, noticeMs(live, tv, liveOfferTv));
    return () => window.clearTimeout(t);
  }, [show, live, tv, liveOfferTv]);

  if (!notice) return null;
  const connected = notice.kind === "connected";
  return (
    <Toast
      key={notice.key}
      variant={tv ? "tv" : undefined}
      leaving={leaving}
      data-kind={notice.kind}
      icon={
        <svg className="toast-icon" viewBox="0 0 24 24" width={24} height={24} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
          <path d="M7.5 7h9a4.5 4.5 0 0 1 4.4 3.6l.9 4.6a2.6 2.6 0 0 1-4.6 2.1L15.5 15h-7l-1.7 2.3a2.6 2.6 0 0 1-4.6-2.1l.9-4.6A4.5 4.5 0 0 1 7.5 7Z" />
          <path d="M8 9.5v3M6.5 11h3" />
          <circle cx="15.5" cy="10.25" r="0.6" fill="currentColor" />
          <circle cx="17" cy="12" r="0.6" fill="currentColor" />
          {!connected && <path d="M4 4l16 16" />}
        </svg>
      }
      actions={
        <>
          {offerTv && <Button variant="primary" className="toast-action" onClick={() => { dismissNotice(); setTvMode(true); }}>{tr("nav.controller.openTvMode")}</Button>}
          {!tv && <IconButton label={tr("nav.controller.dismiss")} onClick={dismissNotice}><Close size={18} /></IconButton>}
        </>
      }
    >
      <strong>{connected ? tr("nav.controller.connected", { name: notice.name }) : tr("nav.controller.disconnected", { name: notice.name })}</strong>
      {connected && awaiting && <span>{tr("nav.controller.pressAnyButton")}</span>}
      {offerTv && !awaiting && menuButton && (() => {
        const [before, after = ""] = tr("nav.controller.pressForTv", { button: "\0" }).split("\0");
        return <span>{before}<PadGlyph button={menuButton} />{after}</span>;
      })()}
    </Toast>
  );
});

export const noticeMs = (notice: ControllerNotice, tv: boolean, offerTv: boolean) =>
  offerTv || notice.awaitingPress ? 7000 : tv ? 3000 : notice.kind === "connected" ? 4500 : 3500;
