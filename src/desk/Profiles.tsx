import { Popover, PopoverContent, PopoverTitle } from "@ui-sdk/react/popover";
import { memo, Suspense, useEffect, useRef, useSyncExternalStore, type KeyboardEvent, type ReactNode } from "react";
import { Avatar } from "../components/Avatar";
import { Calendar, ChevronLeft, ChevronRight, Lock, OpenFile, Users, WatchParty } from "../components/icons";
import { reportProblem, useAppVersion, usePendingFriendCount } from "../components/shared/settingsProfiles";
import { Spinner } from "../components/Spinner";
import { Tip } from "../components/ui/Tooltip";
import { FitHeight, useViewSlide } from "../components/ViewStack";
import { useAccount } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { friendsAvailable, setFriendsOpen } from "../lib/friends";
import { useT } from "../lib/i18n";
import { canOpenFiles, setOpenFilesOpen } from "../lib/localFiles";
import { useSettings } from "../lib/net";
import { closePartySurface, getParty, leaveParty, partyAvailable, setJoinPartyOpen, usePartySurface } from "../lib/party";
import { useNavigation, useRouter } from "../lib/router";
import { openSettings } from "../lib/settings";
import { lazyNamed } from "../lib/ui";
import { IconAccount, IconHelp, IconPencil, IconPlus, IconSettings, IconSignOut } from "../phone/icons";
import { runAnimatedProfileSwitch } from "./ProfileSwitch";

const FriendsBody = lazyNamed(
  () => Promise.all([import("../components/friends/FriendsPanel"), import("../styles/friends.css"), import("../styles/party.css")]).then(([m]) => m),
  "FriendsBody",
);
const JoinPartyBody = lazyNamed(
  () => Promise.all([import("../components/party/PartyUI"), import("../styles/party.css")]).then(([m]) => m),
  "JoinPartyBody",
);

type ProfileView = "list" | "friends" | "join";

let listed = false;
let closedAt = 0;
const listeners = new Set<() => void>();
const setListed = (next: boolean) => {
  if (listed === next) return;
  listed = next;
  listeners.forEach((l) => l());
};
export const openProfiles = () => setListed(true);
const useListed = () => useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, () => listed);

const leaveView = () => {
  if (getParty()?.knocking) leaveParty();
  closePartySurface("friends");
  closePartySurface("join");
};
const closeProfiles = () => {
  closedAt = performance.now();
  leaveView();
  setListed(false);
};
const backToList = () => {
  setListed(true);
  leaveView();
};
const doneView = () => {
  closedAt = performance.now();
  closePartySurface("friends");
  closePartySurface("join");
  setListed(false);
};

function useDeskProfileState() {
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const isListed = useListed();
  const surface = usePartySurface();
  const view: ProfileView = me && surface === "friends" ? "friends" : me && surface === "join" ? "join" : "list";
  const open = isListed || view !== "list";
  return { account, me, view, open };
}

const visibleOf = (sel: string) =>
  [...document.querySelectorAll<HTMLElement>(sel)].filter((el) => el.getBoundingClientRect().width > 0 && getComputedStyle(el).visibility !== "hidden");
const shownOf = (sel: string) => {
  const hits = visibleOf(sel);
  return hits.find((el) => !el.closest("[inert]")) ?? hits[0];
};
const anchor = { getBoundingClientRect: () => (shownOf(".dk-profile-btn") ?? shownOf(".dk-my-profile") ?? document.body).getBoundingClientRect() };

function arrowKeys(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled)")];
  if (!items.length) return;
  e.preventDefault();
  const at = items.indexOf(document.activeElement as HTMLElement);
  const step = e.key === "ArrowDown" ? 1 : -1;
  items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length].focus();
}

/** The profile picture in the bar. */
export const ProfileButton = memo(function ProfileButton() {
  const t = useT();
  const { me, open } = useDeskProfileState();
  const { total: waiting } = usePendingFriendCount();
  const label = me?.name ?? t("profile.profiles");
  return (
    <span className="dk-profile">
      <Tip content={waiting ? t("profile.deskTipWaiting", { count: waiting, name: label }) : label} side="bottom" align="end" disabled={open}>
        <button
          type="button"
          className="dk-profile-btn"
          aria-label={waiting ? t("profile.deskAriaWaiting", { count: waiting }) : t("profile.profiles")}
          aria-haspopup="dialog"
          aria-expanded={open}
          // A click that closed it (outside press) mustn't open it again at once.
          onClick={() => performance.now() - closedAt > 250 && (open ? closeProfiles() : setListed(true))}
        >
          <Avatar id={me?.avatar ?? "guest"} />
          {waiting > 0 && <span className="dk-profile-badge" aria-hidden />}
          <svg className="dk-profile-caret" width="10" height="10" viewBox="0 0 10 10" aria-hidden><path d="M1.5 3.2h7L5 7.2z" fill="currentColor" /></svg>
        </button>
      </Tip>
    </span>
  );
});

/**
 * Profiles as a computer's menu: mounted once at DeskApp root, hosting Friends and "Join a Watch Party"
 * as in-place sub-views anchored to the active profile button, and deferring body hooks/rows until opened.
 */
export const Profiles = memo(function Profiles() {
  const t = useT();
  const { me, view, open } = useDeskProfileState();
  const { current } = useRouter();
  useEffect(() => { if (current.name === "player") setListed(false); }, [current.name]);
  useEffect(() => () => setListed(false), []);

  const lastViewRef = useRef<ProfileView>(view);
  if (open) lastViewRef.current = view;
  const shownView: ProfileView = open ? view : (lastViewRef.current !== "list" && !me ? "list" : lastViewRef.current);
  const slide = useViewSlide(open, shownView, "list");

  const viewRef = useRef<HTMLDivElement>(null);
  const was = useRef({ open, view: shownView });
  useEffect(() => {
    const from = was.current;
    was.current = { open, view: shownView };
    if (!open || !from.open || from.view === shownView) return;
    const el = viewRef.current;
    const target = shownView === "list"
      ? el?.querySelector(`[data-choice="${from.view === "join" ? "party" : "friends"}"]`)
      : (el?.querySelector("input") ?? el?.querySelector(".dk-profiles-back"));
    (target as HTMLElement | null)?.focus({ preventScroll: true });
  }, [open, shownView]);

  return (
    <Popover
      open={open}
      onOpenChange={(next, details) => {
        if (next) return setListed(true);
        if ((details.reason === "escape-key" || details.reason === "back") && view !== "list") {
          details.cancel();
          backToList();
          return;
        }
        closeProfiles();
      }}
    >
      <PopoverContent className="dk-profiles" anchor={anchor} side="bottom" align="end" sideOffset={10} collisionPadding={12}>
        <PopoverTitle className="dk-sr">{shownView === "list" ? t("profile.profiles") : shownView === "friends" ? t("social.friends") : t("social.party.joinTitle")}</PopoverTitle>
        <FitHeight>
          <div key={shownView} ref={viewRef} className="dk-profiles-view" data-view={shownView} data-slide={slide} onKeyDown={shownView === "list" ? arrowKeys : undefined}>
            {shownView === "list" ? (
              <ProfilesBody />
            ) : (
              <>
                <div className="dk-profiles-subhead">
                  <button type="button" className="dk-profiles-back" aria-label={t("common.back")} onClick={backToList}>
                    <ChevronLeft size={18} strokeWidth={2.25} />
                  </button>
                  <strong className="dk-profiles-subtitle">{shownView === "friends" ? t("social.friends") : t("social.party.joinTitle")}</strong>
                </div>
                <Suspense fallback={<div className="dk-profiles-loading"><Spinner size={20} /></div>}>
                  {shownView === "friends"
                    ? <FriendsBody inDialog={false} />
                    : me && <JoinPartyBody me={me} done={doneView} className="dk-profiles-join" />}
                </Suspense>
              </>
            )}
          </div>
        </FitHeight>
      </PopoverContent>
    </Popover>
  );
});

function ProfilesBody() {
  const t = useT();
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const others = me ? account.profiles.filter((p) => p.id !== me.id) : [];
  const { tab } = useNavigation();
  const { data: settings } = useSettings();
  const { total: requests } = usePendingFriendCount();
  const version = useAppVersion(true);
  const run = (fn: () => void) => () => { closeProfiles(); fn(); };
  const openView = (fn: () => void) => () => { fn(); setListed(false); };
  return (
    <>
      <div className="dk-profiles-me">
        <Avatar id={me?.avatar ?? "guest"} className="dk-profiles-avatar" />
        <div className="dk-profiles-who"><strong>{me?.name ?? t("account.guestMode")}</strong>{!me && <span>{t("account.notSignedIn")}</span>}</div>
        {me && (
          <Tip content={t("profile.editProfileAction")} side="top">
            <button type="button" className="dk-profiles-edit" aria-label={t("profile.editProfileAction")} onClick={run(() => account.switchProfile("manage"))}><IconPencil size={18} /></button>
          </Tip>
        )}
      </div>
      {me && (
        <div className="dk-profiles-group" role="group" aria-label={t("profile.switchProfile")}>
          {others.map((p) => (
            <button key={p.id} type="button" className="dk-profiles-row" onClick={run(() => runAnimatedProfileSwitch(p, account.chooseProfile))}>
              <Avatar id={p.avatar} className="dk-profiles-pic" /><span>{p.name}</span>
              {hasPin(p) && <Lock className="dk-profiles-lock" size={14} aria-label={t("profile.locked")} />}
            </button>
          ))}
          <button type="button" className="dk-profiles-row" onClick={run(() => account.switchProfile("manage"))}><span className="dk-profiles-pic dk-profiles-add"><IconPlus size={18} stroke={1.8} /></span><span>{t("profile.addProfile")}</span></button>
          <button type="button" className="dk-profiles-row dk-profiles-manage" onClick={run(() => account.switchProfile("manage"))}><span className="dk-profiles-pic" aria-hidden /><span>{t("profile.manageProfiles")}</span></button>
        </div>
      )}
      <div className="dk-profiles-group">
        {me && partyAvailable() && <Row choice="party" icon={<WatchParty size={20} />} label={t("social.joinWatchParty")} view onClick={openView(() => setJoinPartyOpen(true))} />}
        {me && friendsAvailable() && <Row choice="friends" icon={<Users size={20} />} label={t("social.friends")} count={requests} view onClick={openView(() => setFriendsOpen(true))} />}
        {canOpenFiles && <Row icon={<OpenFile size={20} />} label={t("common.openFileEllipsis")} onClick={run(() => setOpenFilesOpen(true))} />}
        {!settings?.showCalendar && <Row icon={<Calendar size={20} />} label={t("nav.calendar")} onClick={run(() => tab({ name: "calendar" }))} />}
      </div>
      <div className="dk-profiles-group">
        <Row icon={<IconSettings size={20} />} label={t("profile.appSettings")} onClick={run(() => openSettings())} />
        {me && <Row icon={<IconAccount size={20} />} label={t("account.title")} onClick={run(() => openSettings("account"))} />}
        <Row icon={<IconHelp size={20} />} label={t("common.help")} onClick={run(reportProblem)} />
        {me ? <Row icon={<IconSignOut size={20} />} label={t("account.signOut")} onClick={run(() => void account.signOut())} /> : account.enabled && <Row icon={<IconAccount size={20} />} label={t("account.signIn")} onClick={run(account.showSignIn)} />}
      </div>
      {version && <p className="dk-profiles-version">{t("common.version", { version })}</p>}
    </>
  );
}

function Row({ icon, label, count, view, choice, onClick }: { icon: ReactNode; label: string; count?: number; view?: boolean; choice?: string; onClick: () => void }) {
  return (
    <button type="button" className="dk-profiles-row" data-choice={choice} onClick={onClick}>
      <span className="dk-profiles-icon">{icon}</span>
      <span>{label}</span>
      {!!count && <span className="dk-profiles-count">{count}</span>}
      {view && <ChevronRight size={16} className="dk-profiles-chev" aria-hidden />}
    </button>
  );
}
