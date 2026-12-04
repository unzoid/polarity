import "../styles/account.css";
import { AnimatePresence, LayoutGroup, motion } from "motion/react";
import { Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useAccount } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { api } from "../lib/api";
import { warnFailed } from "../lib/errors";
import { feedbackContext, feedbackUrl } from "../lib/feedback";
import { friendsAvailable, setFriendsOpen } from "../lib/friends";
import { canOpenFiles, setOpenFilesOpen } from "../lib/localFiles";
import { useSettings } from "../lib/net";
import { closePartySurface, getParty, leaveParty, partyAvailable, setJoinPartyOpen, usePartySurface } from "../lib/party";
import { anchorOf, buildChannel, nativeDialogsAvailable, showNativeDialog, type DialogAction } from "../lib/platform";
import { useNavigation, useRouter } from "../lib/router";
import { closeSettings, openSettings, useSettingsOverlay } from "../lib/settings";
import { canPreloadChunks, lazyNamed, prefersReducedMotion, useDismiss, useFormFactor, whenIdle } from "../lib/ui";
import { maskStyle, useAppleCorners } from "../lib/ui/cornerSmoothing";
import { appVersion } from "../lib/updater";
import { Avatar } from "./Avatar";
import { Calendar, ChevronLeft, ChevronRight, Edit, Feedback, Lock, More, OpenFile, Profile, Settings, SignOut, Users, WatchParty } from "./icons";
import { JoinForm, LinkForm } from "./party/PartyUI";
import { useGuard } from "./profileLock/useGuard";
import { FamilyHeaderGlyph, SmoothStroke } from "./settings/FamilyTray";
import type { SettingsHead } from "./SettingsOverlay";
import { useAppVersion, usePendingFriendCount } from "./shared/settingsProfiles";
import { Spinner } from "./Spinner";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "./ui/Popover";
import { Tip } from "./ui/Tooltip";
import { FitHeight, backOnEscape, useViewSlide } from "./ViewStack";

export function reportProblem() {
  void appVersion().catch(() => undefined).then((v) => api.openExternal(feedbackUrl("bug", feedbackContext(v)))).catch(warnFailed("Opening the bug report form"));
}

const SettingsOverlay = lazyNamed(() => import("./SettingsOverlay"), "SettingsOverlay");
const ProfileEditSheet = lazyNamed(() => import("./ProfileEditSheet"), "ProfileEditSheet");
const FriendsBody = lazyNamed(() => import("./friends/FriendsPanel"), "FriendsBody");

type Choice = { id: string; label: string; icon: ReactNode; run: () => void; stay?: boolean; view?: boolean; count?: number; locked?: boolean };
type Me = { id: string; name: string; avatar: string };
type View = "list" | "friends" | "join" | "settings" | "edit";
type MenuProps = { name: string; avatar: string; me: Me | null; meLocked?: boolean; badgeCount?: number; status?: string; profiles: Choice[]; manage?: Choice; groups: Choice[][] };

const VIEW_TITLES = { friends: "Friends", join: "Join a Watch Party", settings: "Settings", edit: "Edit Profile" } as const;
const sheetOpeners = new Set<() => void>();
export function openProfileSheet() { sheetOpeners.forEach((open) => open()); }

const profileAria = (name: string, badgeCount: number) => (badgeCount ? `Profile: ${name} (${badgeCount} pending)` : `Profile: ${name}`);

export function ProfileMenu({ trigger = true }: { trigger?: boolean } = {}) {
  const account = useAccount();
  const phone = useFormFactor().form === "phone";
  const me = account.enabled && account.status !== "guest" && account.profile ? account.profile : null;
  const others = me ? account.profiles.filter((p) => p.id !== me.id) : [];
  const name = me?.name ?? "Guest";
  const avatar = me?.avatar ?? "guest";
  const { tab } = useNavigation();
  const { data: settings } = useSettings();
  const { requests, total: badgeCount } = usePendingFriendCount();

  const profiles: Choice[] = others.map((p) => ({
    id: `profile:${p.id}`, label: p.name, icon: <Avatar id={p.avatar} />, locked: hasPin(p), run: () => void account.chooseProfile(p),
  }));
  const manage: Choice[] = me ? [{ id: "manage", label: "Manage Profiles", icon: <Edit />, run: () => account.switchProfile("manage") }] : [];
  const actions: Choice[] = [
    ...(me && partyAvailable() ? [{ id: "party", label: "Join Watch Party", icon: <WatchParty />, run: () => setJoinPartyOpen(true), stay: true, view: true }] : []),
    ...(me && friendsAvailable() ? [{ id: "friends", label: "Friends", count: requests, icon: <Users />, run: () => setFriendsOpen(true), stay: true, view: true }] : []),
    ...(canOpenFiles ? [{ id: "open-file", label: "Open File…", icon: <OpenFile />, run: () => setOpenFilesOpen(true) }] : []),
    ...(!settings?.showCalendar || phone ? [{ id: "calendar", label: "Calendar", icon: <Calendar />, run: () => tab({ name: "calendar" }) }] : []),
    { id: "settings", label: "Settings", icon: <Settings />, run: () => openSettings(undefined, phone ? { embedded: true } : undefined), stay: true },
    ...(me ? [{ id: "account", label: "Account", icon: <Profile />, run: () => openSettings("account", phone ? { embedded: true } : undefined), stay: true }] : []),
    { id: "report", label: "Report a Problem", icon: <Feedback />, run: reportProblem },
  ];
  const session: Choice[] = me
    ? [{ id: "sign-out", label: "Sign Out", icon: <SignOut />, run: () => void account.signOut() }]
    : account.enabled
      ? [{ id: "sign-in", label: "Sign In", icon: <Profile />, run: account.showSignIn }]
      : buildChannel === "dev"
        ? [{ id: "connect-database", label: "Connect a Database…", icon: <Profile />, run: () => openSettings("advanced"), stay: true }]
        : [];

  if (nativeDialogsAvailable && !phone) {
    const groups = [[...profiles, ...manage], actions, session];
    const choices = groups.flat();
    return (
      <button
        type="button" className="navbar-profile pressable" aria-label={profileAria(name, badgeCount)} aria-haspopup="menu"
        onClick={(e) => {
          const list = groups.flatMap((g, i) => g.map((c): DialogAction => ({ id: c.id, label: c.count ? `${c.label} (${c.count})` : c.label, style: "default", group: i })));
          showNativeDialog({ kind: "menu", title: me ? name : `${name} · Not signed in`, anchor: anchorOf(e.currentTarget), actions: list })
            .then((picked) => choices.find((c) => c.id === picked)?.run())
            .catch(warnFailed("profile menu"));
        }}
      >
        <Avatar id={avatar} />
        {badgeCount > 0 && <span className="navbar-profile-badge" aria-hidden />}
      </button>
    );
  }

  const status = me ? undefined : !account.enabled && buildChannel === "dev" ? "No database connected" : "Not signed in";
  const props: MenuProps = { name, avatar, me, meLocked: me ? hasPin(me) : false, badgeCount, status, profiles, manage: manage[0], groups: [actions, session] };
  return phone ? <ProfileSheet {...props} trigger={trigger} /> : <ProfilePopover {...props} />;
}

function useProfileViews(signedIn: boolean, over?: "settings" | "edit") {
  const [listed, setListed] = useState(false);
  const surface = usePartySurface();
  const view: View = over === "settings" ? "settings" : surface === "friends" ? "friends" : surface === "join" && signedIn ? "join" : (over ?? "list");
  const open = listed || (view !== "list" && view !== "edit");
  const slide = useViewSlide(open, view, "list");
  const { current } = useRouter();
  useEffect(() => { if (current.name === "player") setListed(false); }, [current.name]);
  const leaveView = () => { if (getParty()?.knocking) leaveParty(); closePartySurface("friends"); closePartySurface("join"); };
  return {
    view, open, slide, list: setListed,
    close: () => { leaveView(); setListed(false); },
    back: () => { leaveView(); setListed(true); },
    done: () => { closePartySurface("friends"); closePartySurface("join"); setListed(false); },
  };
}

function JoinView({ me, done }: { me: Me; done: () => void }) {
  return (
    <div className="profile-sheet-join">
      <p className="party-dialog-text">Enter the code a friend shared with you.</p>
      <JoinForm me={me} onJoined={done} />
      <div className="party-or" aria-hidden><span>or watch a link together</span></div>
      <LinkForm me={me} onDone={done} />
    </div>
  );
}

function arrowKeys(e: KeyboardEvent<HTMLElement>) {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled)")];
  if (!items.length) return;
  e.preventDefault();
  const at = items.indexOf(document.activeElement as HTMLElement);
  const step = e.key === "ArrowDown" ? 1 : -1;
  items[at < 0 ? (step > 0 ? 0 : items.length - 1) : (at + step + items.length) % items.length].focus();
}

function ProfilePopover({ name, avatar, me, meLocked, badgeCount = 0, status, profiles, manage, groups }: MenuProps) {
  const { view, open, slide, list, close, back, done } = useProfileViews(!!me);
  const pick = (c: Choice) => { list(false); c.run(); };
  const viewRef = useRef<HTMLDivElement>(null);
  const was = useRef({ open, view });
  useEffect(() => {
    const from = was.current;
    was.current = { open, view };
    if (!open || !from.open || from.view === view) return;
    const el = viewRef.current;
    const target = view === "list" ? el?.querySelector(`[data-choice="${from.view === "join" ? "party" : "friends"}"]`) : (el?.querySelector("input") ?? el?.querySelector(".profile-pop-back"));
    (target as HTMLElement | null)?.focus({ preventScroll: true });
  }, [open, view]);
  return (
    <PopoverRoot open={open} onOpenChange={(o) => (o ? list(true) : close())}>
      <Tip content={badgeCount ? `${name} · ${badgeCount} pending` : name} side="bottom" align="end" disabled={open}>
        <PopoverTrigger className="navbar-profile pressable" aria-label={profileAria(name, badgeCount)}>
          <Avatar id={avatar} />
          {badgeCount > 0 && <span className="navbar-profile-badge" aria-hidden />}
        </PopoverTrigger>
      </Tip>
      <PopoverPopup sideOffset={10} align="end" collisionPadding={12} className="profile-pop" aria-label={view === "list" ? `Profile: ${name}` : VIEW_TITLES[view]}>
        <FitHeight>
          <div key={view} ref={viewRef} className="profile-pop-view" data-view={view} data-slide={slide} onKeyDown={view === "list" ? arrowKeys : backOnEscape(back)}>
            {view === "list" ? (
              <>
                <div className="profile-menu-head">
                  <Avatar id={avatar} />
                  <div><strong>{name}</strong>{status && <span>{status}</span>}</div>
                </div>
                {me && (
                  <div className="profile-pop-profiles" role="group" aria-label="Profiles">
                    <span className="profile-pop-profile" aria-current="true">
                      <span className="profile-pop-face"><Avatar id={avatar} />{meLocked && <span className="profile-pop-lock" aria-hidden><Lock size={10} /></span>}</span>
                      <span>{name}</span>
                    </span>
                    {profiles.map((c) => (
                      <button key={c.id} className="profile-pop-profile pressable" aria-label={`Switch to ${c.label}`} onClick={() => pick(c)}>
                        <span className="profile-pop-face">{c.icon}{c.locked && <span className="profile-pop-lock" aria-hidden><Lock size={10} /></span>}</span>
                        <span>{c.label}</span>
                      </button>
                    ))}
                    {manage && (
                      <button className="profile-pop-profile pressable" onClick={() => pick(manage)} aria-label={manage.label}>
                        <span className="profile-pop-manage" aria-hidden><Edit size={18} /></span><span>Manage</span>
                      </button>
                    )}
                  </div>
                )}
                {groups.filter((g) => g.length).map((g) => (
                  <div key={g[0].id} className="profile-pop-group">
                    {g.map((c) => (
                      <button key={c.id} className="profile-pop-row" data-choice={c.id} onClick={() => pick(c)}>
                        {c.icon}<span>{c.label}</span>
                        {!!c.count && <span className="profile-pop-count" aria-label={`${c.count} waiting`}>{c.count}</span>}
                        {c.view && <ChevronRight size={16} aria-hidden />}
                      </button>
                    ))}
                  </div>
                ))}
              </>
            ) : (
              <>
                <div className="profile-pop-title">
                  <button className="profile-pop-back pressable" aria-label="Back" onClick={back}><ChevronLeft size={20} strokeWidth={2.25} /></button>
                  <strong>{VIEW_TITLES[view]}</strong>
                </div>
                {view === "friends" ? <Suspense fallback={null}><FriendsBody inDialog={false} /></Suspense> : me && <JoinView me={me} done={done} />}
              </>
            )}
          </div>
        </FitHeight>
      </PopoverPopup>
    </PopoverRoot>
  );
}

const PROFILE_ENTER = { duration: 0.26, ease: [0.22, 1, 0.36, 1] as const };
const PROFILE_PUSH = { type: "spring" as const, stiffness: 560, damping: 44, mass: 0.85 };
const PROFILE_CARD_SPRING = { type: "spring" as const, stiffness: 460, damping: 38, mass: 0.85 };

function ProfileSheet({ name, avatar, me, meLocked, badgeCount = 0, status, profiles, manage, groups, trigger = true }: MenuProps & { trigger?: boolean }) {
  const settingsState = useSettingsOverlay();
  const settingsOpen = settingsState.open && settingsState.embedded;
  const [managing, setManaging] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [editHead, setEditHead] = useState<{ label: string; back: () => void }>();
  const [settingsHead, setSettingsHead] = useState<SettingsHead>();
  const [bar, setBar] = useState<HTMLElement | null>(null);
  const guard = useGuard();
  const reduced = prefersReducedMotion();
  const { view, open, list, close, back, done } = useProfileViews(!!me, settingsOpen ? "settings" : editing ? "edit" : undefined);

  const shut = useCallback(() => { close(); closeSettings(); setManaging(false); setEditing(null); }, [close]);
  const toList = useCallback(() => { setEditing(null); back(); }, [back]);
  const leaveSettings = useCallback(() => { closeSettings(); list(true); }, [list]);
  const pick = (c: Choice) => { list(!!c.stay); c.run(); };

  useEffect(() => { const fn = () => list(true); sheetOpeners.add(fn); return () => void sheetOpeners.delete(fn); }, [list]);
  useLayoutEffect(() => { if (!open) return; document.documentElement.dataset.profilesOpen = ""; return () => void delete document.documentElement.dataset.profilesOpen; }, [open]);
  useLayoutEffect(() => setBar(document.querySelector<HTMLElement>(".sheet-host") ?? document.body), []);
  useDismiss(open && view !== "settings", useCallback(() => {
    if (view === "edit" && editHead) editHead.back();
    else if (view !== "list") toList();
    else if (managing) setManaging(false);
    else shut();
  }, [view, editHead, managing, toList, shut]));

  useEffect(() => {
    if (!canPreloadChunks()) return;
    let cancelIdle: (() => void) | undefined;
    const t = window.setTimeout(() => { cancelIdle = whenIdle(() => void SettingsOverlay.preload().catch(() => {}), 5000); }, 5000);
    return () => { window.clearTimeout(t); cancelIdle?.(); };
  }, []);

  const isRoot = view === "list", isSettings = view === "settings", isEdit = view === "edit";
  const lastSubViewRef = useRef<View>("friends");
  if (!isRoot) lastSubViewRef.current = view;
  const verticalSettings = isSettings || (isRoot && lastSubViewRef.current === "settings");
  const morphEdit = isEdit || (isRoot && lastSubViewRef.current === "edit");
  const lastEditedRef = useRef<string | null>(null);
  if (editing) lastEditedRef.current = editing;

  const headerTitle = isRoot ? "Profiles" : isSettings ? (settingsHead?.label ?? VIEW_TITLES.settings) : isEdit && editHead ? editHead.label : VIEW_TITLES[view];
  const onHeaderLeft = isRoot ? shut : isSettings ? (settingsHead?.back ?? leaveSettings) : isEdit && editHead ? editHead.back : toList;

  return (
    <>
      {trigger && (
        <button type="button" className="navbar-profile pressable" aria-label={profileAria(name, badgeCount)} aria-haspopup="dialog" onClick={() => list(true)}>
          <Avatar id={avatar} />
          {badgeCount > 0 && <span className="navbar-profile-badge" aria-hidden />}
        </button>
      )}
      {bar && createPortal(
        <AnimatePresence>
          {open && (
            <motion.div className="sheet fms-root fms-profiles-page" role="dialog" aria-modal="true" aria-label={headerTitle} initial={reduced ? { opacity: 0 } : { y: "-100%" }} animate={reduced ? { opacity: 1 } : { y: "0%" }} exit={reduced ? { opacity: 0 } : { y: "-100%" }} transition={reduced ? { duration: 0.1 } : PROFILE_ENTER}>
              <header className="fms-header">
                <button type="button" className="fms-head-btn" aria-label={isRoot ? "Close" : "Back"} onClick={onHeaderLeft}>
                  <FamilyHeaderGlyph kind={isRoot ? "close" : "back"} />
                </button>
                <div className="fms-head-title-wrap">
                  <AnimatePresence mode="popLayout" initial={false}>
                    <motion.h2 key={headerTitle} className="fms-head-title" initial={reduced ? { opacity: 0 } : verticalSettings ? { opacity: 0, y: isSettings ? 10 : -10 } : { opacity: 0, x: isRoot ? -20 : 20 }} animate={{ opacity: 1, x: 0, y: 0 }} exit={reduced ? { opacity: 0 } : verticalSettings ? { opacity: 0, y: isSettings ? -10 : 10 } : { opacity: 0, x: isRoot ? 20 : -20 }} transition={{ duration: reduced ? 0.08 : 0.2, ease: [0.22, 1, 0.36, 1] }}>
                      {headerTitle}
                    </motion.h2>
                  </AnimatePresence>
                </div>
                {isRoot && manage ? (
                  <button type="button" className="fmp-head-action" aria-label={managing ? "Done" : "Manage Profiles"} aria-pressed={managing} onClick={() => (managing ? setManaging(false) : void guard.manage().then((ok) => ok && setManaging(true)))}>
                    {managing ? "Done" : "Edit"}
                  </button>
                ) : (
                  <span className="fms-head-spacer" aria-hidden />
                )}
              </header>

              <LayoutGroup id="family-profiles">
                <div className="fms-stack">
                  <motion.div
                    className="fms-layer fms-layer-list" aria-hidden={!isRoot || undefined} style={{ pointerEvents: isRoot ? "auto" : "none" }}
                    animate={reduced ? { opacity: isRoot ? 1 : 0 } : isRoot || isEdit ? { x: "0%", y: "0%", opacity: 1 } : isSettings ? { x: "0%", y: "-100%", opacity: 1 } : { x: "-35%", y: "0%", opacity: 0 }}
                    transition={reduced ? { duration: 0.08 } : verticalSettings ? PROFILE_ENTER : morphEdit ? { duration: 0 } : PROFILE_PUSH}
                  >
                    <div className="fms-scroll">
                      <FamilyProfilesList name={name} avatar={avatar} meLocked={meLocked} email={status} profiles={profiles} groups={groups} pick={pick} managing={managing} onEdit={setEditing} meId={me?.id} editingId={isEdit ? editing : null} veiled={isEdit && !reduced} morphId={morphEdit ? lastEditedRef.current : null} />
                    </div>
                  </motion.div>

                  <AnimatePresence initial={false}>
                    {!isRoot && (
                      <motion.div
                        key={view} className={`fms-layer fms-layer-pushed${isEdit ? " fmp-edit-layer" : ""}`}
                        initial={reduced ? { opacity: 0 } : isSettings ? { y: "100%", x: "0%", opacity: 1 } : isEdit ? { x: "0%", y: "0%", opacity: 1 } : { x: "100%", y: "0%", opacity: 0.35 }}
                        animate={{ x: "0%", y: "0%", opacity: 1 }}
                        exit={reduced ? { opacity: 0 } : isSettings ? { y: "100%", x: "0%", opacity: 1 } : isEdit ? { x: "0%", y: "0%", opacity: 1 } : { x: "100%", y: "0%", opacity: 0 }}
                        transition={reduced ? { duration: 0.08 } : isSettings ? PROFILE_ENTER : isEdit ? { duration: 0 } : PROFILE_PUSH}
                      >
                        {isSettings ? (
                          <Suspense fallback={<div className="profile-sheet-loading"><Spinner size={22} /></div>}><SettingsOverlay embedded onExit={leaveSettings} onHead={setSettingsHead} /></Suspense>
                        ) : (
                          <div className="fms-scroll fmp-sub-scroll">
                            {view === "friends" && <Suspense fallback={null}><FriendsBody inDialog={false} /></Suspense>}
                            {view === "join" && me && <JoinView me={me} done={done} />}
                            {isEdit && editing && <Suspense fallback={null}><ProfileEditSheet id={editing} onDone={() => setEditing(null)} onHead={setEditHead} /></Suspense>}
                          </div>
                        )}
                      </motion.div>
                    )}
                  </AnimatePresence>
                </div>
              </LayoutGroup>
            </motion.div>
          )}
        </AnimatePresence>,
        bar,
      )}
    </>
  );
}

type SmoothProfileCardProps = { profileId?: string; hiddenForMorph?: boolean; active?: boolean; locked?: boolean; managing?: boolean; name: string; sub?: string; avatarNode: ReactNode; onClick?: () => void };

function SmoothProfileCard({ hiddenForMorph, veil, ...props }: SmoothProfileCardProps & { veil?: boolean }) {
  return <div className={`fmp-card-slot${veil ? " fmp-veil" : ""}`}>{hiddenForMorph ? <div className="fmp-card-placeholder" aria-hidden /> : <SmoothProfileCardBody {...props} />}</div>;
}

function SmoothProfileCardBody({ profileId, active, locked, managing, name, sub, avatarNode, onClick }: Omit<SmoothProfileCardProps, "hiddenForMorph">) {
  const ref = useRef<HTMLDivElement>(null);
  const corners = useAppleCorners(ref, 18, 60);
  const picture = profileId ? <motion.span className="fmp-card-avatar-art" layoutId={`profile-avatar-${profileId}`} transition={PROFILE_CARD_SPRING}>{avatarNode}</motion.span> : avatarNode;
  const content = (
    <>
      <div className="fmp-card-top">
        <span className="fmp-card-avatar">{picture}{locked && <span className="fmp-card-lock" aria-hidden><Lock size={10} /></span>}</span>
        {onClick && (managing ? <span className="fmp-card-badge" aria-hidden><Edit size={13} /></span> : active ? <span className="fmp-card-dots" aria-hidden><More size={15} /></span> : null)}
      </div>
      <div className="fmp-card-foot"><strong className="fmp-card-name">{name}</strong>{sub && <span className="fmp-card-sub">{sub}</span>}</div>
    </>
  );
  return (
    <motion.div ref={ref} layoutId={profileId ? `profile-card-${profileId}` : undefined} transition={PROFILE_CARD_SPRING} className={`fmp-card${active ? " is-active" : ""}${managing ? " is-managing" : ""}`} style={maskStyle(corners.mask)}>
      {onClick ? <button type="button" className="fmp-card-hit" aria-label={managing ? `Edit ${name}` : name} onClick={onClick}>{content}</button> : <div className="fmp-card-inner">{content}</div>}
      <SmoothStroke corners={corners} inset={active ? 1.25 : 0.75} stroke={active ? "var(--fmp-active-ring)" : "var(--fmp-card-rim)"} width={active ? 2.5 : 1} />
    </motion.div>
  );
}

function FamilyProfilesList({ name, avatar, meLocked, email, profiles, groups, pick, managing, onEdit, meId, editingId, veiled, morphId }: {
  name: string; avatar: string; meLocked?: boolean; email?: string; profiles: Choice[]; groups: Choice[][]; pick: (c: Choice) => void;
  managing: boolean; onEdit: (id: string) => void; meId?: string; editingId?: string | null; veiled?: boolean; morphId?: string | null;
}) {
  const version = useAppVersion();
  return (
    <div className="fmp-body" data-managing={managing || undefined} data-veiled={veiled || undefined}>
      <section className="fmp-wallets">
        <div className="fmp-section-head fmp-veil"><h3 className="fmp-section-title">Your Profiles</h3>{email && <span className="fmp-section-sub">{email}</span>}</div>
        <div className="fmp-grid" role="group" aria-label="Profiles">
          <SmoothProfileCard profileId={meId} veil={!meId || morphId !== meId} hiddenForMorph={!!meId && editingId === meId} active locked={meLocked} managing={managing} name={name} sub={meId ? "Active" : (email ?? "Not signed in")} avatarNode={<Avatar id={avatar} />} onClick={meId ? () => onEdit(meId) : undefined} />
          {profiles.map((c) => {
            const pid = c.id.replace(/^profile:/, "");
            return <SmoothProfileCard key={c.id} profileId={pid} veil={morphId !== pid} hiddenForMorph={editingId === pid} locked={c.locked} managing={managing} name={c.label} sub={managing ? "Tap to edit" : "Switch"} avatarNode={c.icon} onClick={() => (managing ? onEdit(pid) : pick(c))} />;
          })}
        </div>
      </section>
      {groups.map((g, gi) => g.length > 0 && (
        <div key={gi} className="fms-group fmp-veil">
          {gi === 0 && <h3 className="fms-eyebrow">Account</h3>}
          <div className="fms-list">
            {g.map((c) => (
              <button key={c.id} type="button" className={`fms-row${c.id === "sign-out" ? " fms-row-danger" : ""}`} data-id={c.id} onClick={() => pick(c)}>
                <span className="fms-row-ico fmp-row-ico">{c.icon}</span>
                <span className="fms-row-label">{gi === 0 && c.id === "settings" ? "App Settings" : c.label}</span>
                {!!c.count && <span className="fmp-count-pill" aria-label={`${c.count} waiting`}>{c.count}</span>}
                {c.id !== "sign-out" && <ChevronRight size={17} className="fms-row-chev" aria-hidden />}
              </button>
            ))}
          </div>
        </div>
      ))}
      {version && <p className="fmp-version fmp-veil">Version {version}</p>}
    </div>
  );
}
