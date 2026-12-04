import { Popover, PopoverContent, PopoverTitle } from "@ui-sdk/react/popover";
import { memo, useSyncExternalStore, type ReactNode } from "react";
import { Avatar } from "../components/Avatar";
import { Calendar, Lock, OpenFile, Users, WatchParty } from "../components/icons";
import { ProfileMenu, reportProblem } from "../components/ProfileMenu";
import { useAppVersion, usePendingFriendCount } from "../components/shared/settingsProfiles";
import { Tip } from "../components/ui/Tooltip";
import { useAccount } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { friendsAvailable, setFriendsOpen } from "../lib/friends";
import { canOpenFiles, setOpenFilesOpen } from "../lib/localFiles";
import { useSettings } from "../lib/net";
import { partyAvailable, setJoinPartyOpen } from "../lib/party";
import { useNavigation } from "../lib/router";
import { openSettings } from "../lib/settings";
import { IconAccount, IconHelp, IconPencil, IconPlus, IconSettings, IconSignOut } from "../phone/icons";
import { runAnimatedProfileSwitch } from "./ProfileSwitch";

let opened = false;
let closedAt = 0;
const listeners = new Set<() => void>();
const setOpen = (next: boolean) => { if (!next && opened) closedAt = performance.now(); opened = next; listeners.forEach((l) => l()); };
export const openProfiles = () => setOpen(true);
const useOpen = () => useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, () => opened);

const shownOf = (sel: string) => [...document.querySelectorAll<HTMLElement>(sel)].find((el) => el.getBoundingClientRect().width > 0 && getComputedStyle(el).visibility !== "hidden");
const anchor = { getBoundingClientRect: () => (shownOf(".dk-profile-btn") ?? shownOf(".dk-my-profile") ?? document.body).getBoundingClientRect() };

/** The profile picture in the bar. */
export const ProfileButton = memo(function ProfileButton() {
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const open = useOpen();
  const { total: waiting } = usePendingFriendCount();
  return (
    <span className="dk-profile">
      <Tip content={waiting ? `${me?.name ?? "Profiles"} · ${waiting} waiting` : (me?.name ?? "Profiles")} side="bottom" align="end" disabled={open}>
        <button
          type="button"
          className="dk-profile-btn"
          aria-label={waiting ? `Profiles (${waiting} waiting)` : "Profiles"}
          aria-haspopup="dialog"
          aria-expanded={open}
          // A click that closed it (outside press) mustn't open it again at once.
          onClick={() => performance.now() - closedAt > 250 && setOpen(!opened)}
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
 * Profiles as a computer's menu: mounted once at DeskApp root. Also hosts the single hidden classic
 * ProfileMenu (for Friends & Watch Party modals) so bars don't duplicate it, and defers popover body
 * hooks/rows until opened.
 */
export const Profiles = memo(function Profiles() {
  const open = useOpen();
  return (
    <>
      <span className="dk-profile-legacy" aria-hidden inert>
        <ProfileMenu />
      </span>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverContent className="dk-profiles" anchor={anchor} side="bottom" align="end" sideOffset={10} collisionPadding={12}>
          <PopoverTitle className="dk-sr">Profiles</PopoverTitle>
          <ProfilesBody />
        </PopoverContent>
      </Popover>
    </>
  );
});

function ProfilesBody() {
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const others = me ? account.profiles.filter((p) => p.id !== me.id) : [];
  const { tab } = useNavigation();
  const { data: settings } = useSettings();
  const { total: requests } = usePendingFriendCount();
  const version = useAppVersion(true);
  const run = (fn: () => void) => () => { setOpen(false); fn(); };
  return (
    <>
      <div className="dk-profiles-me">
        <Avatar id={me?.avatar ?? "guest"} className="dk-profiles-avatar" />
        <div className="dk-profiles-who"><strong>{me?.name ?? "Guest"}</strong>{!me && <span>Not signed in</span>}</div>
        {me && (
          <Tip content="Edit profile" side="top">
            <button type="button" className="dk-profiles-edit" aria-label="Edit profile" onClick={run(() => account.switchProfile("manage"))}><IconPencil size={18} /></button>
          </Tip>
        )}
      </div>
      {me && (
        <div className="dk-profiles-group" role="group" aria-label="Switch profile">
          {others.map((p) => (
            <button key={p.id} type="button" className="dk-profiles-row" onClick={run(() => runAnimatedProfileSwitch(p, account.chooseProfile))}>
              <Avatar id={p.avatar} className="dk-profiles-pic" /><span>{p.name}</span>
              {hasPin(p) && <Lock className="dk-profiles-lock" size={14} aria-label="Locked" />}
            </button>
          ))}
          <button type="button" className="dk-profiles-row" onClick={run(() => account.switchProfile("manage"))}><span className="dk-profiles-pic dk-profiles-add"><IconPlus size={18} stroke={1.8} /></span><span>Add Profile</span></button>
          <button type="button" className="dk-profiles-row dk-profiles-manage" onClick={run(() => account.switchProfile("manage"))}><span className="dk-profiles-pic" aria-hidden /><span>Manage Profiles</span></button>
        </div>
      )}
      <div className="dk-profiles-group">
        {me && partyAvailable() && <Row icon={<WatchParty size={20} />} label="Join Watch Party" onClick={run(() => setJoinPartyOpen(true))} />}
        {me && friendsAvailable() && <Row icon={<Users size={20} />} label="Friends" count={requests} onClick={run(() => setFriendsOpen(true))} />}
        {canOpenFiles && <Row icon={<OpenFile size={20} />} label="Open File…" onClick={run(() => setOpenFilesOpen(true))} />}
        {!settings?.showCalendar && <Row icon={<Calendar size={20} />} label="Calendar" onClick={run(() => tab({ name: "calendar" }))} />}
      </div>
      <div className="dk-profiles-group">
        <Row icon={<IconSettings size={20} />} label="App Settings" onClick={run(() => openSettings())} />
        {me && <Row icon={<IconAccount size={20} />} label="Account" onClick={run(() => openSettings("account"))} />}
        <Row icon={<IconHelp size={20} />} label="Help" onClick={run(reportProblem)} />
        {me ? <Row icon={<IconSignOut size={20} />} label="Sign Out" onClick={run(() => void account.signOut())} /> : account.enabled && <Row icon={<IconAccount size={20} />} label="Sign In" onClick={run(account.showSignIn)} />}
      </div>
      {version && <p className="dk-profiles-version">Version {version}</p>}
    </>
  );
}

function Row({ icon, label, count, onClick }: { icon: ReactNode; label: string; count?: number; onClick: () => void }) {
  return <button type="button" className="dk-profiles-row" onClick={onClick}><span className="dk-profiles-icon">{icon}</span><span>{label}</span>{!!count && <span className="dk-profiles-count">{count}</span>}</button>;
}
