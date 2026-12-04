import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import logo from "../assets/polarity-white.png";
import { Avatar } from "../components/Avatar";
import { Calendar, Close, Desktop, Power, Profile, Search, Settings, Tv, Users, WatchParty } from "../components/icons";
import { partyAvailable, setJoinPartyOpen, setPartyMenuOpen, useParty } from "../lib/party";
import { friendsAvailable, setFriendsOpen, useFriends } from "../lib/friends";
import { useAccount } from "../lib/account";
import { rootTab, useRouter, type TabRoute, useNavigation } from "../lib/router";
import { shortcutText, usePref } from "../lib/settings";
import { useSettings } from "../lib/net";
import { buttonFor, usePadBindings, type NavAction, type PadButton, type PlayerPadAction } from "./padBindings";
import {
  dismissNotice,
  useControllerNotice,
  useGamepadConnected,
  usePadFamily,
  type Button as PadKey,
  type ControllerNotice,
  type PadFamily,
} from "./gamepad";
import { useBack, useFocusTrap } from "./shell";
import { setTvMode } from "./tvMode";
import { appWindow } from "../lib/platform";
import { Button, IconButton } from "../components/ui/Button";
import { TOAST_OUT_MS, Toast } from "../components/ui/Toast";
import { usePresence } from "../lib/ui";

export const TV_TABS: { route: TabRoute; label: string }[] = [
  { route: { name: "search" }, label: "Search" },
  { route: { name: "home" }, label: "Home" },
  { route: { name: "discover", type: "series" }, label: "Series" },
  { route: { name: "discover", type: "movie" }, label: "Movies" },
  { route: { name: "anime" }, label: "Anime" },
  { route: { name: "library" }, label: "Library" },
];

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

/** The sections as Settings has them: Anime unless it's off, the Calendar when it's on. */
export function useTvTabs() {
  const { data: settings } = useSettings();
  const animeEnabled = usePref("animeEnabled");
  const showCalendar = !!settings?.showCalendar;
  return useMemo(() => {
    const tabs = animeEnabled ? TV_TABS : TV_TABS.filter((t) => t.route.name !== "anime");
    return showCalendar ? [...tabs, { route: { name: "calendar" } as TabRoute, label: "Calendar" }] : tabs;
  }, [animeEnabled, showCalendar]);
}

/**
 * The top bar: you (the menu) on the left, sections in the middle, the time
 * on the right. Coming up from the page always lands on the current section.
 */
export const TvNav = memo(function TvNav({ onMenu }: { onMenu: () => void }) {
  const { stack, tab } = useRouter();
  const active = rootTab(stack);
  const { profile } = useAccount();
  const tabs = useTvTabs();
  // A section switched from elsewhere (the shoulder buttons) while you're on the tabs: the highlight goes with it.
  const tabsRef = useRef<HTMLElement>(null);
  const activeKey = tabKey(active);
  useEffect(() => {
    const nav = tabsRef.current;
    if (!nav?.contains(document.activeElement)) return;
    nav.querySelector<HTMLElement>('[aria-current="page"]')?.focus({ preventScroll: true });
  }, [activeKey]);

  return (
    <header className="tv-nav" data-nav-memory data-nav-prefer-entry data-nav-lock-x>
      <button className="tv-nav-me" onClick={onMenu} aria-label="Menu">
        {profile ? <Avatar id={profile.avatar} /> : <Tv size={28} />}
      </button>
      {/* The app's name beside the profile, as the desktop navbar has it (#476); not a stop for the remote. */}
      <img className="tv-nav-brand wordmark" src={logo} alt="Polarity" draggable={false} />
      {/* Switching sections keeps focus on the tabs; the menu's choices (Settings) land in the page. */}
      <nav ref={tabsRef} className="tv-nav-tabs" aria-label="Sections" data-nav-keep>
        {tabs.map((t) => {
          const current = sameTab(t.route, active);
          return (
            <button
              key={t.label}
              className="tv-nav-tab"
              data-icon={t.route.name === "search" || undefined}
              aria-current={current ? "page" : undefined}
              aria-label={t.label}
              data-nav-entry={current || undefined}
              onClick={() => tab(t.route)}
            >
              {t.route.name === "search" ? <Search size={26} /> : t.label}
            </button>
          );
        })}
      </nav>
      <Clock />
    </header>
  );
});

const timeFmt = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

const Clock = memo(function Clock() {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    // Tick on the minute, not every few seconds.
    let t = window.setTimeout(function tick() {
      setNow(new Date());
      t = window.setTimeout(tick, 60_000 - (Date.now() % 60_000));
    }, 60_000 - (Date.now() % 60_000));
    return () => window.clearTimeout(t);
  }, []);
  return <time className="tv-clock tabular">{timeFmt.format(now)}</time>;
});

const MENU_OUT_MS = 160;

/** The side menu: profiles, back to desktop mode, quit. Subscribes to live stores only while open. */
export const TvMenu = memo(function TvMenu({ open = true, onClose }: { open?: boolean; onClose: () => void }) {
  const { shown, leaving } = usePresence(open ? true : null, MENU_OUT_MS);
  if (!shown) return null;
  return <TvMenuContent open={open} leaving={leaving} onClose={onClose} />;
});

function TvMenuContent({ open, leaving, onClose }: { open: boolean; leaving: boolean; onClose: () => void }) {
  const active = open && !leaving;
  const account = useAccount();
  const { tab } = useNavigation();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref, active);
  useBack(active, onClose);
  const party = useParty();
  const { data: settings } = useSettings();
  // Invites and requests waiting: counted on the Friends item.
  const friendsState = useFriends();
  const waiting = friendsState.invites.length + friendsState.entries.filter((e) => e.state === "pending" && e.incoming).length;
  const me = account.profile;
  const others = me ? account.profiles.filter((p) => p.id !== me.id) : [];
  const hasAccountItems = account.enabled && (others.length > 0 || account.status === "ready" || account.status === "guest");

  return (
    <div
      className="tv-menu-layer"
      data-leaving={leaving || undefined}
      inert={leaving || undefined}
      onClick={(e) => e.target === e.currentTarget && onClose()}
    >
      <div className="tv-menu" ref={ref} data-nav-scope role="dialog" aria-label="Menu">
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
          {others.map((p) => (
            <button key={p.id} className="tv-menu-item" onClick={() => void account.chooseProfile(p)}>
              <Avatar id={p.avatar} />
              {p.name}
            </button>
          ))}
          {account.enabled && account.status === "ready" && (
            <button className="tv-menu-item" onClick={() => account.switchProfile("pick")}>
              <Profile size={28} />
              Switch Profile
            </button>
          )}
          {account.enabled && account.status === "ready" && partyAvailable() && (
            <button
              className="tv-menu-item"
              onClick={() => {
                onClose();
                // In a party: its menu (#156); otherwise joining one.
                if (party && !party.knocking) setPartyMenuOpen(true);
                else setJoinPartyOpen(true);
              }}
            >
              <WatchParty size={28} />
              {party && !party.knocking ? `Watch Party (${party.members.length})` : "Join Watch Party"}
            </button>
          )}
          {account.enabled && account.status === "ready" && friendsAvailable() && (
            <button
              className="tv-menu-item"
              onClick={() => {
                onClose();
                setFriendsOpen(true);
              }}
            >
              <Users size={28} />
              Friends
              {waiting > 0 && <span className="tv-menu-count">{waiting}</span>}
            </button>
          )}
          {account.enabled && account.status === "guest" && (
            <button className="tv-menu-item" onClick={account.showSignIn}>
              <Profile size={28} />
              Sign In
            </button>
          )}
          {hasAccountItems && <div className="tv-menu-sep" />}
          {/* Like the desktop's profile menu: here while the Calendar isn't a tab (#92). */}
          {!settings?.showCalendar && (
            <button
              className="tv-menu-item"
              onClick={() => {
                onClose();
                tab({ name: "calendar" });
              }}
            >
              <Calendar size={28} />
              Calendar
            </button>
          )}
          <button
            className="tv-menu-item"
            onClick={() => {
              onClose();
              tab({ name: "settings" });
            }}
          >
            <Settings size={28} />
            Settings
          </button>
          <button className="tv-menu-item" onClick={() => setTvMode(false)}>
            <Desktop size={28} />
            Desktop Mode
            {shortcutText("toggleTv") && <kbd className="tv-menu-kbd">{shortcutText("toggleTv")}</kbd>}
          </button>
          <button className="tv-menu-item" onClick={() => void appWindow.close()}>
            <Power size={28} />
            Quit Polarity
          </button>
        </div>
        <button className="tv-menu-close" onClick={onClose} aria-label="Close menu" tabIndex={-1}>
          <Close size={24} />
        </button>
      </div>
    </div>
  );
}

const HINTS: { actions: NavAction[]; label: string }[] = [
  { actions: ["select"], label: "Select" },
  { actions: ["back"], label: "Back" },
  { actions: ["options"], label: "Options" },
  { actions: ["search"], label: "Search" },
  { actions: ["prevTab", "nextTab"], label: "Sections" },
  { actions: ["menu"], label: "Menu" },
];

/** What the controller's buttons do here (as Settings has them), while one is connected. */
export const TvHints = memo(function TvHints() {
  const connected = useGamepadConnected();
  const padHints = usePref("padHints");
  const bindings = usePadBindings();
  if (!connected || !padHints) return null;
  return (
    <div className="tv-hints" aria-hidden>
      {HINTS.map((h) => {
        const glyphs = h.actions.map((a) => buttonFor(bindings, "nav", a)).filter((b): b is PadButton => !!b);
        // A job with no button (set to Nothing) has nothing to hint at.
        return glyphs.length === h.actions.length && <Hint key={h.label} glyphs={glyphs} label={h.label} />;
      })}
    </div>
  );
});

function Hint({ glyphs, label }: { glyphs: GlyphButton[]; label: string }) {
  return (
    <span className="tv-hint">
      {glyphs.map((g) => (
        <PadGlyph key={g} button={g} />
      ))}
      {label}
    </span>
  );
}

type GlyphButton = Exclude<PadKey, "up" | "down" | "left" | "right">;

/** PlayStation's face buttons are shapes, drawn rather than typed so they look the same everywhere. */
const shape = (d: ReactNode) => (
  <svg viewBox="0 0 16 16" width="0.95em" height="0.95em" fill="none" stroke="currentColor" strokeWidth={2.2} strokeLinejoin="round">
    {d}
  </svg>
);
const CROSS = shape(<path d="M3.5 3.5l9 9M12.5 3.5l-9 9" strokeLinecap="round" />);
const CIRCLE = shape(<circle cx="8" cy="8" r="5" />);
const SQUARE = shape(<rect x="3.25" y="3.25" width="9.5" height="9.5" rx="0.5" />);
const TRIANGLE = shape(<path d="M8 2.75l5.5 9.5h-11z" />);

/**
 * Each maker's label for the standard mapping's buttons, by position: the
 * bottom face button is A on Xbox, ✕ on PlayStation and B on Nintendo.
 */
const LABELS: Record<PadFamily, Record<GlyphButton, ReactNode>> = {
  xbox: { a: "A", b: "B", x: "X", y: "Y", lb: "LB", rb: "RB", view: "View", menu: "☰" },
  playstation: { a: CROSS, b: CIRCLE, x: SQUARE, y: TRIANGLE, lb: "L1", rb: "R1", view: "Create", menu: "☰" },
  nintendo: { a: "B", b: "A", x: "Y", y: "X", lb: "L", rb: "R", view: "−", menu: "+" },
};

/** A controller button's label in the connected controller's own terms (A / ✕, LB / L1…). */
export const PadGlyph = memo(function PadGlyph({ button }: { button: GlyphButton }) {
  const label = LABELS[usePadFamily()][button];
  return (
    <span className="pad-glyph" data-wide={(typeof label === "string" && label.length > 1) || undefined} aria-hidden>
      {label}
    </span>
  );
});

/**
 * The controller button for a player control (whichever is bound to the
 * first of `actions` that has one), while TV mode has a controller connected.
 */
export function usePadGlyph(tv: boolean) {
  const connected = useGamepadConnected();
  const bindings = usePadBindings();
  return (...actions: PlayerPadAction[]) => {
    const button = tv && connected ? buttonFor(bindings, "player", ...actions) : undefined;
    return button ? <PadGlyph button={button} /> : null;
  };
}

/**
 * A controller coming or going gets a notice, in either mode. The OS reports
 * a controller as soon as it's plugged in or switched on, but the app can
 * only use it after a button press, so the notice says so until then. In
 * desktop mode it also offers TV mode (Menu switches straight over). In TV
 * mode it can't be dismissed, so it stays up only briefly (#41).
 */
export const ControllerToast = memo(function ControllerToast({ tv }: { tv: boolean }) {
  const live = useControllerNotice();
  const suggestTvMode = usePref("suggestTvMode");
  const controllerAlerts = usePref("controllerAlerts");
  const liveOfferTv = !tv && live?.kind === "connected" && suggestTvMode;
  const show = !!live && (controllerAlerts || liveOfferTv);
  // Fades out (#41): the notice stays on screen, as it was, while it leaves.
  const { shown: notice, leaving } = usePresence(show ? live : null, TOAST_OUT_MS);
  const offerTv = !tv && notice?.kind === "connected" && suggestTvMode;
  const awaiting = !!notice?.awaitingPress;

  useEffect(() => {
    if (!show || !live) return;
    const ms = noticeMs(live, tv, liveOfferTv);
    const t = window.setTimeout(dismissNotice, ms);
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
      icon={<GamepadIcon off={!connected} />}
      actions={
        <>
          {offerTv && (
            <Button variant="primary" className="toast-action" onClick={() => setTvMode(true)}>
              Open TV Mode
            </Button>
          )}
          {!tv && (
            <IconButton label="Dismiss" onClick={dismissNotice}>
              <Close size={18} />
            </IconButton>
          )}
        </>
      }
    >
      <strong>
        {notice.name} {connected ? "connected" : "disconnected"}
      </strong>
      {connected && awaiting && <span>Press any button to start using it.</span>}
      {offerTv && !awaiting && (
        <span>
          Press <PadGlyph button="menu" /> for TV mode.
        </span>
      )}
    </Toast>
  );
});

/** How long a controller notice stays up. */
export function noticeMs(notice: ControllerNotice, tv: boolean, offerTv: boolean) {
  // Something to read and act on (press a button, press Menu): about 7 seconds. A plain connected/disconnected: shorter.
  if (offerTv || notice.awaitingPress) return 7000;
  if (tv) return 3000;
  return notice.kind === "connected" ? 4500 : 3500;
}

function GamepadIcon({ off }: { off?: boolean }) {
  return (
    <svg className="toast-icon" viewBox="0 0 24 24" width={24} height={24} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d="M7.5 7h9a4.5 4.5 0 0 1 4.4 3.6l.9 4.6a2.6 2.6 0 0 1-4.6 2.1L15.5 15h-7l-1.7 2.3a2.6 2.6 0 0 1-4.6-2.1l.9-4.6A4.5 4.5 0 0 1 7.5 7Z" />
      <path d="M8 9.5v3M6.5 11h3" />
      <circle cx="15.5" cy="10.25" r="0.6" fill="currentColor" />
      <circle cx="17" cy="12" r="0.6" fill="currentColor" />
      {off && <path d="M4 4l16 16" />}
    </svg>
  );
}
