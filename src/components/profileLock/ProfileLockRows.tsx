import "../../styles/account.css";
import { useState, type ReactNode } from "react";
import { useAccount, type Profile } from "../../lib/account";
import { guardLockChange, setNewPin } from "../../lib/account/profileGuard";
import { hasPin, isRestricted, locksAvailable, needsGuardianAdvice } from "../../lib/account/profileRules";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { choicesOf, settingDef } from "../../lib/settings/catalog";
import { Dropdown } from "../Dropdown";
import { ChevronDown, ChevronRight, Lock, Star } from "../icons";
import { FamilyPickerTray, FamilyTray } from "../settings/FamilyTray";
import { Switch } from "../ui/Switch";

const RestrictionsIcon = ({ size = 22 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <path d="M12 2.5 20.2 7.25v9.5L12 21.5 3.8 16.75v-9.5L12 2.5Z" />
    <path d="M12 8.2v4.6" />
    <circle cx="12" cy="16.2" r="0.85" fill="currentColor" stroke="none" />
  </svg>
);

export function ProfileLockRows({ profile, variant = "default" }: { profile: Profile; variant?: "default" | "netflix" }) {
  const t = useT();
  const account = useAccount();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [limitTrayOpen, setLimitTrayOpen] = useState(false);
  const [pinTrayOpen, setPinTrayOpen] = useState(false);

  if (!locksAvailable(profile)) return <p className="profile-editor-note">{t("profile.lock.unavailable")}</p>;

  const lock = profile.lock!;
  const limitDef = settingDef("viewingLimit");
  const unratedDef = settingDef("viewingHideUnrated");
  const baseChoices = limitDef.control?.kind === "choice" ? choicesOf(limitDef.control, lock.viewingLimit ?? 0) : [];
  const activeLimit = lock.viewingLimit;
  const choices =
    activeLimit !== null && !baseChoices.some((c) => c.value === activeLimit)
      ? [...baseChoices, { value: activeLimit, label: String(activeLimit) }].sort((a, b) => Number(a.value) - Number(b.value))
      : baseChoices;

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try { await fn(); } catch (e) { setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const change = (fn: () => Promise<unknown>) => run(async () => { if (await guardLockChange(profile, account.guardContext())) await fn(); });

  const me = account.profile;
  const offerPinFor = me && me.id !== profile.id && !isRestricted(me) && !hasPin(me) ? me : null;
  const advise = isRestricted(profile) && needsGuardianAdvice(profile, account.profiles);
  const isKidsPreset = lock.viewingLimit === 10 && lock.hideUnrated;
  const currentLimitLabel =
    lock.viewingLimit === null
      ? t("profile.lock.noRestrictions")
      : (choices.find((c) => c.value === lock.viewingLimit)?.label ?? String(lock.viewingLimit));
  const setLimit = (v: string) => { const limit = Number(v) || null; void change(() => account.setProfileLock(profile.id, { viewingLimit: limit, hideUnrated: limit !== null && lock.hideUnrated })); };
  const setKids = (on: boolean) => void change(() => account.setProfileLock(profile.id, on ? { viewingLimit: 10, hideUnrated: true } : { viewingLimit: null, hideUnrated: false }));
  const setUnrated = (v: boolean) => void change(() => account.setProfileLock(profile.id, { hideUnrated: v }));
  const changePin = () => void change(() => setNewPin(profile, account.guardContext()));
  const removePin = () => void change(() => account.setProfileLock(profile.id, { pin: null }));
  const limitOptions = choices.map((c) => ({ value: String(c.value), label: c.label }));

  if (variant === "netflix") {
    const fpeToggle = (icon: ReactNode, title: string, sub: string | undefined, checked: boolean, onChange: (v: boolean) => void) => (
      <label className="fpe-row fpe-row-toggle">
        <span className="fpe-row-ico" aria-hidden>{icon}</span>
        <span className="fpe-row-text"><span className="fpe-row-title">{title}</span>{sub && <span className="fpe-row-sub">{sub}</span>}</span>
        <Switch checked={checked} disabled={busy} onChange={onChange} />
      </label>
    );
    const fpeButton = (icon: ReactNode, title: string, sub: string, onClick: () => void) => (
      <button type="button" className="fpe-row" disabled={busy} onClick={onClick}>
        <span className="fpe-row-ico" aria-hidden>{icon}</span>
        <span className="fpe-row-text"><span className="fpe-row-title">{title}</span><span className="fpe-row-sub">{sub}</span></span>
        <ChevronRight size={18} className="fpe-row-chev" aria-hidden />
      </button>
    );
    return (
      <>
        {fpeButton(<RestrictionsIcon size={22} />, t("profile.lock.viewingRestrictions"), lock.viewingLimit === null ? t("profile.lock.noRestrictions") : lock.hideUnrated ? t("profile.lock.limitWithUnratedHidden", { limit: currentLimitLabel }) : currentLimitLabel, () => setLimitTrayOpen(true))}
        <FamilyPickerTray open={limitTrayOpen} onClose={() => setLimitTrayOpen(false)} title={t("profile.lock.viewingRestrictions")} value={String(lock.viewingLimit ?? 0)} options={limitOptions} onPick={setLimit} />
        {fpeButton(<Lock size={22} />, t("profile.lock.profileLock"), hasPin(profile) ? t("profile.lock.pinRequiredSub") : t("profile.lock.addPinSub"), () => (hasPin(profile) ? setPinTrayOpen(true) : changePin()))}
        <FamilyTray open={pinTrayOpen} onClose={() => setPinTrayOpen(false)} title={t("profile.lock.profileLock")} stepKey="pin-actions">
          <div className="ft-tray-body">
            <p className="ft-desc">{t("profile.lock.pinAskedDesc", { name: profile.name })}</p>
            <div className="ft-key-warn-actions">
              <button type="button" className="ft-pill ft-pill-cta" disabled={busy} onClick={() => (setPinTrayOpen(false), changePin())}>{t("profile.pin.change")}</button>
              <button type="button" className="ft-pill ft-pill-danger" disabled={busy} onClick={() => (setPinTrayOpen(false), removePin())}>{t("profile.pin.remove")}</button>
            </div>
          </div>
        </FamilyTray>
        {fpeToggle(<Star size={22} />, t("profile.lock.kidsProfile"), t("profile.lock.kidsProfileSub"), isKidsPreset, setKids)}
        {lock.viewingLimit !== null && !isKidsPreset && fpeToggle(<RestrictionsIcon size={22} />, unratedDef.title, unratedDef.caption, lock.hideUnrated, setUnrated)}
        {advise && (
          <div className="fpe-advice" role="note">
            <p>{t("profile.lock.adviceShort")}</p>
            {offerPinFor && <button type="button" className="ft-pill ft-pill-cta" disabled={busy} onClick={() => void run(() => setNewPin(offerPinFor, account.guardContext()))}>{t("profile.lock.setPinFor", { name: offerPinFor.name })}</button>}
          </div>
        )}
        {error && <p className="auth-error" role="alert">{error}</p>}
      </>
    );
  }

  const limitBase = lock.viewingLimit === null ? currentLimitLabel : `${limitDef.title} ${currentLimitLabel}`;
  const limitSub = lock.viewingLimit !== null && lock.hideUnrated ? t("profile.lock.limitWithUnratedHidden", { limit: limitBase }) : limitBase;
  return (
    <section className="profile-editor-rows" aria-label={t("profile.lock.sectionAria")}>
      <Dropdown className="profile-editor-row" label={t("profile.lock.viewingRestrictionsAria", { value: limitSub })} value={String(lock.viewingLimit ?? 0)} onChange={setLimit} options={limitOptions} disabled={busy}>
        <ProfileRowContent icon={<RestrictionsIcon />} title={t("profile.lock.viewingRestrictions")} sub={limitSub} />
        <ChevronDown size={20} className="profile-editor-row-trail" aria-hidden />
      </Dropdown>
      {hasPin(profile) ? (
        <div className="profile-editor-row">
          <ProfileRowContent icon={<Lock size={22} />} title={t("profile.lock.profileLock")} sub={t("profile.lock.pinRequiredSub")} />
          <span className="profile-editor-pills">
            <button type="button" className="profile-editor-pill" disabled={busy} onClick={changePin}>{t("common.change")}</button>
            <button type="button" className="profile-editor-pill" disabled={busy} onClick={removePin}>{t("common.remove")}</button>
          </span>
        </div>
      ) : (
        <button type="button" className="profile-editor-row" disabled={busy} onClick={changePin}>
          <ProfileRowContent icon={<Lock size={22} />} title={t("profile.lock.profileLock")} sub={t("profile.lock.addPinSub")} />
          <ChevronRight size={20} className="profile-editor-row-trail" aria-hidden />
        </button>
      )}
      <label className="profile-editor-row">
        <ProfileRowContent icon={<Star size={22} />} title={t("profile.lock.kidsProfile")} sub={t("profile.lock.kidsProfileSub")} />
        <Switch checked={isKidsPreset} disabled={busy} onChange={setKids} />
      </label>
      {lock.viewingLimit !== null && (
        <label className="profile-editor-row">
          <ProfileRowContent icon={<RestrictionsIcon />} title={unratedDef.title} sub={unratedDef.caption} />
          <Switch checked={lock.hideUnrated} disabled={busy} onChange={setUnrated} />
        </label>
      )}
      {lock.viewingLimit !== null && <p className="profile-editor-note">{advise ? t("profile.lock.restrictedNoteEmail", { name: profile.name }) : t("profile.lock.restrictedNotePin", { name: profile.name })}</p>}
      {advise && (
        <div className="profile-editor-advice" role="note">
          <p>{t("profile.lock.adviceFull")}</p>
          {offerPinFor && <button type="button" className="profile-editor-pill" data-tone="primary" disabled={busy} onClick={() => void run(() => setNewPin(offerPinFor, account.guardContext()))}>{t("profile.lock.setPinFor", { name: offerPinFor.name })}</button>}
        </div>
      )}
      {error && <p className="auth-error" role="alert">{error}</p>}
    </section>
  );
}

/** The icon, title and caption inside a profile editor row; the row element itself owns the interaction. */
export function ProfileRowContent({ icon, title, sub }: { icon: ReactNode; title: ReactNode; sub?: ReactNode }) {
  return (
    <>
      <span className="profile-editor-row-ico" aria-hidden>{icon}</span>
      <span className="profile-editor-row-text">
        <span className="profile-editor-row-title">{title}</span>
        {sub && <span className="profile-editor-row-sub">{sub}</span>}
      </span>
    </>
  );
}
