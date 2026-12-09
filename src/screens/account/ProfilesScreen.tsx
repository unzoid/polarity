import "../../styles/account.css";
import { QueryClientContext, useMutation, useQuery } from "@tanstack/react-query";
import { memo, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { flushSync } from "react-dom";
import { Avatar } from "../../components/Avatar";
import { BusyRing } from "../../components/BusyLabel";
import { Dropdown } from "../../components/Dropdown";
import { ArrowLeft, Check, ChevronDown, Close, Edit, Globe, Lock, Plus, Trash } from "../../components/icons";
import { ProfileLockRows, ProfileRowContent } from "../../components/profileLock/ProfileLockRows";
import { useGuard } from "../../components/profileLock/useGuard";
import { Button } from "../../components/ui/Button";
import { AVATAR_GROUPS, AVATARS, nextAvatar, useAccount, type AvatarGroup, type AvatarId, type Profile } from "../../lib/account";
import { hasPin } from "../../lib/account/profileRules";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { getLocaleInfo, resolveLocale, setDisplayLanguage, SUPPORTED_LOCALES, useLocale, useT, type TranslateFn } from "../../lib/i18n";
import { keys, queryClient, settingsMutation } from "../../lib/net/queries";
import { canPreloadChunks, prefersReducedMotion } from "../../lib/ui";
import { isTvMode, useTvMode } from "../../tv/tvMode";
import { AccountShell } from "./AccountShell";
import { flyToNavbar, waitForNavbarTarget } from "./profileHandoff";

const AVATARS_BY_GROUP = AVATAR_GROUPS.map((g) => ({
  ...g,
  items: AVATARS.filter((a) => a.group === g.id),
}));

function avatarGroupLabel(id: AvatarGroup, t: TranslateFn): string {
  switch (id) {
    case "abstract": return t("profile.avatarGroupAbstract");
    case "people": return t("profile.avatarGroupPeople");
    case "friends": return t("profile.avatarGroupFriends");
  }
}

type View = { name: "pick" | "manage" } | { name: "edit"; profile: Profile | null };

function moveGridFocus(e: KeyboardEvent<HTMLElement>, selector: string, grid = false) {
  if (isTvMode()) return;
  const cols = grid ? getComputedStyle(e.currentTarget).gridTemplateColumns.split(" ").filter(Boolean).length || 1 : 1;
  const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
  if (!step) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>(selector)];
  const i = items.indexOf(document.activeElement as HTMLElement);
  if (grid && i < 0) return;
  const wrap = !grid || e.key === "ArrowRight" || e.key === "ArrowLeft";
  const next = items[i < 0 ? 0 : wrap ? (i + step + items.length) % items.length : i + step];
  if (next) { e.preventDefault(); next.focus(); }
}

export function ProfilesScreen({ initial = "pick", leaving = false }: { initial?: "pick" | "manage"; leaving?: boolean }) {
  const t = useT();
  const account = useAccount();
  const [view, setView] = useState<View>({ name: initial });
  const [entering, setEntering] = useState<string | null>(null);
  const guard = useGuard();
  const chosenArt = useRef<HTMLSpanElement>(null);
  const flown = useRef(false);
  const [handoffGo, setHandoffGo] = useState(false);
  const managing = view.name === "manage";

  // Warm the active Home shell chunk while on "Who's watching?" so first-boot handoff doesn't stall on module loading.
  useEffect(() => {
    if (!canPreloadChunks()) return;
    void import("../../App")
      .then((m) => {
        void m.preloadActiveShell();
      })
      .catch(() => {});
  }, []);

  useLayoutEffect(() => {
    if (!leaving) {
      flown.current = false;
      setHandoffGo(false);
      return;
    }
    const avatar = chosenArt.current?.querySelector<HTMLElement>(".avatar");
    if (!avatar || flown.current || prefersReducedMotion()) {
      setHandoffGo(true);
      return;
    }
    document.documentElement.dataset.profileHandoff = "";
    // Let MainApp + Home finish mounting their navbar avatar (observed via MutationObserver,
    // without rAF getBoundingClientRect polling) before starting the 500ms flight and fade.
    const cancel = waitForNavbarTarget(() => {
      setHandoffGo(true);
      if (flyToNavbar(avatar)) flown.current = true;
      else delete document.documentElement.dataset.profileHandoff;
    });
    return () => {
      cancel();
      if (!flown.current) delete document.documentElement.dataset.profileHandoff;
    };
  }, [leaving]);

  if (view.name === "edit") {
    return <AccountShell><ProfileEditor profile={view.profile} canDelete={!!view.profile && account.profiles.length > 1} done={() => setView({ name: "manage" })} /></AccountShell>;
  }

  const choose = async (p: Profile) => {
    if (managing) return (await guard.manage()) && setView({ name: "edit", profile: p });
    if (!(await guard.enter(p))) return;
    setEntering(p.id);
    try { await account.chooseProfile(p); } catch (e) { setEntering(null); throw e; }
  };

  const highlighted = account.profiles.find((p) => p.id === account.lastProfileId)?.id ?? account.profiles[0]?.id;
  return (
    <AccountShell leaving={leaving} handoffGo={handoffGo} header={<button className="account-bar-link" onClick={() => void account.signOut()}>{t("account.signOut")}</button>}>
      <div className="profiles" data-choosing={!!entering || undefined}>
        <h1 className="profiles-title">{managing ? t("profile.manageProfiles") : t("profile.whoIsWatching")}</h1>
        <ul className="profiles-grid" onKeyDown={(e) => moveGridFocus(e, "[data-tile]:not(:disabled)")}>
          {account.profiles.map((p, i) => (
            <li key={p.id} style={{ "--i": i } as CSSProperties} data-chosen={entering === p.id || undefined}>
              <button data-tile className="profile-tile" data-managing={managing} data-entering={entering === p.id} onClick={() => void choose(p)} disabled={!!entering} autoFocus={p.id === highlighted} data-nav-default={p.id === highlighted || undefined} aria-label={managing ? t("profile.editNamed", { name: p.name }) : p.name}>
                <span className="profile-tile-art" ref={entering === p.id ? chosenArt : undefined}>
                  <Avatar id={p.avatar} />
                  {hasPin(p) && <span className="profile-tile-lock" aria-hidden><Lock size={12} /></span>}
                  <span className="profile-tile-overlay profile-tile-edit" aria-hidden><span className="profile-tile-pencil"><Edit size={22} strokeWidth={2.25} /></span></span>
                  {entering === p.id && !leaving && <span className="profile-tile-overlay profile-tile-busy"><BusyRing size={28} /></span>}
                </span>
                <span className="profile-tile-name">{p.name}</span>
              </button>
            </li>
          ))}
          {account.profiles.length < 5 && (
            <li style={{ "--i": account.profiles.length } as CSSProperties}>
              <button data-tile className="profile-tile profile-add" onClick={() => void guard.manage().then((ok) => ok && setView({ name: "edit", profile: null }))} disabled={!!entering}>
                <span className="profile-tile-art"><Plus size={52} strokeWidth={1.5} /></span>
                <span className="profile-tile-name">{t("profile.addProfile")}</span>
              </button>
            </li>
          )}
        </ul>
        <div className="profiles-actions">
          {managing ? (
            <Button variant="primary" size="sm" onClick={() => setView({ name: "pick" })}>{t("common.done")}</Button>
          ) : (
            <Button variant="outline" size="sm" onClick={() => void guard.manage().then((ok) => ok && setView({ name: "manage" }))}><Edit size={16} strokeWidth={2.25} /> {t("profile.manageProfiles")}</Button>
          )}
        </div>
      </div>
    </AccountShell>
  );
}

export function ProfileEditor({ profile, canDelete, done }: { profile: Profile | null; canDelete: boolean; done: () => void }) {
  const t = useT();
  const { setting: localeSetting } = useLocale();
  const account = useAccount();
  const showDisplayLanguage = !!profile && (!account.profile || account.profile.id === profile.id);
  const ctxQc = useContext(QueryClientContext);
  const { data: settings } = useQuery(
    { queryKey: keys.settings, queryFn: api.settings, staleTime: Infinity, enabled: !!ctxQc && showDisplayLanguage },
    ctxQc ?? queryClient,
  );
  const saveSettings = useMutation(settingsMutation(ctxQc ?? queryClient), ctxQc ?? queryClient);
  const [name, setName] = useState(profile?.name ?? "");
  const [avatar, setAvatar] = useState<AvatarId>(profile?.avatar ?? nextAvatar(account.profiles.map((p) => p.avatar)));
  const [picking, setPicking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const displayLanguage = settings?.displayLanguage ?? localeSetting;
  const systemLanguageName = getLocaleInfo(resolveLocale("")).nativeName;
  const languageOptions = useMemo(
    () => [
      { value: "", label: t("settings.displayLanguage.systemDefaultWithName", { language: systemLanguageName }) },
      ...SUPPORTED_LOCALES.map((loc) => ({
        value: loc.code,
        label: loc.nativeName === loc.englishName ? loc.nativeName : `${loc.nativeName} (${loc.englishName})`,
      })),
    ],
    [t, systemLanguageName],
  );
  const displayLanguageLabel = displayLanguage
    ? getLocaleInfo(resolveLocale(displayLanguage)).nativeName
    : t("settings.displayLanguage.systemDefaultWithName", { language: systemLanguageName });

  const pickDisplayLanguage = (code: string) => {
    void setDisplayLanguage(code);
    if (ctxQc) saveSettings.mutate({ displayLanguage: code });
  };

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try { await fn(); done(); } catch (e) { setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const save = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return setError(t("profile.nameRequired"));
    void run(() => (profile ? account.updateProfile(profile.id, { name: trimmed, avatar }) : account.createProfile({ name: trimmed, avatar })));
  };

  if (picking) {
    return <IconPicker name={name.trim() || t("profile.newProfile")} current={avatar} taken={account.profiles.filter((p) => p.id !== profile?.id).map((p) => p.avatar)} onPick={(id) => { setAvatar(id); setPicking(false); }} onBack={() => setPicking(false)} />;
  }

  return (
    <form className="profile-editor" onSubmit={save}>
      <header className="profile-editor-head">
        <button type="button" className="profile-editor-round" onClick={done} disabled={busy} aria-label={t("common.cancel")}><Close size={22} /></button>
        <h1 className="profiles-title">{profile ? t("profile.editProfile") : t("profile.addProfile")}</h1>
        <button type="submit" className="profile-editor-round" data-tone="primary" disabled={busy} aria-label={t("common.save")} title={t("common.save")}>
          {busy ? <BusyRing size={20} /> : <Check size={22} strokeWidth={2.5} />}
        </button>
      </header>
      <button type="button" className="profile-editor-avatar" onClick={() => setPicking(true)} aria-label={t("profile.changeIcon")}>
        <Avatar id={avatar} />
        <span className="profile-editor-avatar-badge"><Edit size={16} strokeWidth={2.5} /></span>
      </button>
      <div className="profile-editor-field">
        <label className="profile-editor-name">
          <span>{t("profile.nameLabel")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={40} autoFocus spellCheck={false} autoComplete="off" />
        </label>
        {error && <p className="auth-error" role="alert">{error}</p>}
      </div>
      {showDisplayLanguage && (
        <div className="profile-editor-rows">
          <Dropdown
            className="profile-editor-row"
            label={`${t("settings.displayLanguage.title")}: ${displayLanguageLabel}`}
            value={displayLanguage}
            onChange={pickDisplayLanguage}
            options={languageOptions}
            disabled={busy}
          >
            <ProfileRowContent icon={<Globe size={22} />} title={t("settings.displayLanguage.title")} sub={displayLanguageLabel} />
            <ChevronDown size={20} className="profile-editor-row-trail" aria-hidden />
          </Dropdown>
        </div>
      )}
      {profile && <ProfileLockRows profile={account.profiles.find((p) => p.id === profile.id) ?? profile} />}
      {canDelete && profile && (
        <div className="profile-editor-rows">
          {confirmDelete ? (
            <div className="profile-editor-row" role="group" aria-label={t("profile.deleteProfile")}>
              <p className="profile-editor-row-text">{t("profile.deleteConfirm", { name: profile.name })}</p>
              <span className="profile-editor-pills">
                <button type="button" className="profile-editor-pill" disabled={busy} autoFocus onClick={(e) => {
                  const group = e.currentTarget.closest(".profile-editor-rows");
                  flushSync(() => setConfirmDelete(false));
                  group?.querySelector("button")?.focus();
                }}>{t("common.cancel")}</button>
                <button type="button" className="profile-editor-pill" data-tone="danger" disabled={busy} onClick={() => void run(() => account.deleteProfile(profile.id))}>{t("common.delete")}</button>
              </span>
            </div>
          ) : (
            <button type="button" className="profile-editor-row" data-tone="danger" disabled={busy} onClick={() => setConfirmDelete(true)}>
              <ProfileRowContent icon={<Trash size={22} />} title={t("profile.deleteProfile")} sub={t("profile.deleteProfileSub")} />
            </button>
          )}
        </div>
      )}
    </form>
  );
}

const moveRadioFocus = (e: KeyboardEvent<HTMLElement>) => moveGridFocus(e, "[role=radio]:not(:disabled)", true);

const IconPickerGroup = memo(function IconPickerGroup({
  group,
  current,
  takenSet,
  onPick,
}: {
  group: (typeof AVATARS_BY_GROUP)[number];
  current: AvatarId;
  takenSet: ReadonlySet<string>;
  onPick: (id: AvatarId) => void;
}) {
  const t = useT();
  const tv = useTvMode();
  const [stop, setStop] = useState<AvatarId | undefined>(undefined);
  const activeStop = stop ?? (group.items.some((a) => a.id === current) ? current : group.items[0]?.id);
  const groupTitle = avatarGroupLabel(group.id, t);
  return (
    <section className="icon-picker-group">
      <h2>{groupTitle}</h2>
      <div className="icon-picker-row" role="radiogroup" aria-label={groupTitle} onKeyDown={moveRadioFocus}>
        {group.items.map((a) => (
          <button
            type="button"
            key={a.id}
            data-tile
            role="radio"
            aria-checked={a.id === current}
            aria-label={a.id}
            tabIndex={tv || a.id === activeStop ? 0 : -1}
            className="icon-choice"
            onFocus={() => setStop((prev) => (prev === a.id ? prev : a.id))}
            onClick={() => onPick(a.id)}
            autoFocus={a.id === current}
          >
            <Avatar id={a.id} />
            {a.id === current ? <span className="icon-choice-check"><Check size={14} strokeWidth={3} /></span> : takenSet.has(a.id) && <span className="icon-choice-taken">{t("profile.inUse")}</span>}
          </button>
        ))}
      </div>
    </section>
  );
});

export function IconPicker({ name, current, taken, onPick, onBack, bare = false }: {
  name: string; current: AvatarId; taken: string[]; onPick: (id: AvatarId) => void; onBack: () => void; bare?: boolean;
}) {
  const t = useT();
  const takenSet = useMemo(() => new Set(taken), [taken]);
  const handlePick = useCallback((id: AvatarId) => onPick(id), [onPick]);
  return (
    <div className="icon-picker" data-bare={bare || undefined}>
      {!bare && (
        <header className="icon-picker-head">
          <button type="button" className="auth-back pressable" onClick={onBack}><ArrowLeft size={16} strokeWidth={2.5} /> {t("common.back")}</button>
          <div className="icon-picker-heading">
            <h1 className="profiles-title">{t("profile.chooseAnIcon")}</h1>
            <span className="icon-picker-for">{name}<Avatar id={current} /></span>
          </div>
        </header>
      )}
      {AVATARS_BY_GROUP.map((g) => (
        <IconPickerGroup key={g.id} group={g} current={current} takenSet={takenSet} onPick={handlePick} />
      ))}
    </div>
  );
}
