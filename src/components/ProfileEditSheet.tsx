import "../styles/account.css";
import { QueryClientContext, useMutation, useQuery } from "@tanstack/react-query";
import { motion } from "motion/react";
import { useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useAccount, type AvatarId } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { api } from "../lib/api";
import { errorMessage } from "../lib/errors";
import { getLocaleInfo, resolveLocale, setDisplayLanguage, SUPPORTED_LOCALES, useLocale, useT } from "../lib/i18n";
import { keys, queryClient, settingsMutation } from "../lib/net/queries";
import { openSettings } from "../lib/settings";
import { prefersReducedMotion } from "../lib/ui";
import { maskStyle, useAppleCorners } from "../lib/ui/cornerSmoothing";
import { IconPicker } from "../screens/account/ProfilesScreen";
import { Avatar } from "./Avatar";
import { Captions, ChevronRight, Globe, Lock, Play, Trash } from "./icons";
import { ProfileLockRows } from "./profileLock/ProfileLockRows";
import { FamilyConfirmTray, FamilyPickerTray, SmoothStroke } from "./settings/FamilyTray";

const HERO_SPRING = { type: "spring" as const, stiffness: 460, damping: 38, mass: 0.85 };

function EditLinkRow({ icon, title, sub, danger, disabled, onClick }: { icon: ReactNode; title: string; sub: string; danger?: boolean; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" className={`fpe-row${danger ? " fpe-row-danger" : ""}`} disabled={disabled} onClick={onClick}>
      <span className="fpe-row-ico" aria-hidden>{icon}</span>
      <span className="fpe-row-text"><span className="fpe-row-title">{title}</span><span className="fpe-row-sub">{sub}</span></span>
      <ChevronRight size={18} className="fpe-row-chev" aria-hidden />
    </button>
  );
}

export function ProfileEditSheet({ id, onDone, onHead }: { id: string; onDone: () => void; onHead?: (head: { label: string; back: () => void } | undefined) => void }) {
  const t = useT();
  const { setting: localeSetting } = useLocale();
  const account = useAccount();
  const profile = account.profiles.find((p) => p.id === id);
  const inUse = !!profile && account.profile?.id === profile.id;
  const ctxQc = useContext(QueryClientContext);
  const { data: settings } = useQuery(
    { queryKey: keys.settings, queryFn: api.settings, staleTime: Infinity, enabled: !!ctxQc && inUse },
    ctxQc ?? queryClient,
  );
  const saveSettings = useMutation(settingsMutation(ctxQc ?? queryClient), ctxQc ?? queryClient);
  const [name, setName] = useState(profile?.name ?? "");
  const [picking, setPicking] = useState(false);
  const [langTrayOpen, setLangTrayOpen] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const heroRef = useRef<HTMLDivElement>(null);
  const heroCorners = useAppleCorners(heroRef, 22, 60, !picking);
  const reduced = prefersReducedMotion();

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

  useEffect(() => {
    onHead?.(picking ? { label: t("profile.chooseIcon"), back: () => setPicking(false) } : undefined);
    return () => onHead?.(undefined);
  }, [picking, onHead, t]);
  if (!profile) return null;

  const pickDisplayLanguage = (code: string) => {
    void setDisplayLanguage(code);
    if (ctxQc) saveSettings.mutate({ displayLanguage: code });
  };
  const run = (fn: () => Promise<unknown>, after?: () => void) => {
    setBusy(true);
    setError(null);
    fn().then(() => { setBusy(false); after?.(); }, (e) => { setBusy(false); setError(errorMessage(e)); });
  };
  const saveName = () => {
    const trimmed = name.trim();
    if (!trimmed) setName(profile.name);
    else if (trimmed !== profile.name) run(() => account.updateProfile(profile.id, { name: trimmed }));
  };

  if (picking) {
    return (
      <IconPicker
        bare name={profile.name} current={profile.avatar as AvatarId}
        taken={account.profiles.filter((p) => p.id !== profile.id).map((p) => p.avatar)}
        onPick={(avatar) => { setPicking(false); if (avatar !== profile.avatar) run(() => account.updateProfile(profile.id, { avatar })); }}
        onBack={() => setPicking(false)}
      />
    );
  }

  const transition = reduced ? { duration: 0.08 } : HERO_SPRING;
  return (
    <div className="fpe-wrap">
      <motion.div ref={heroRef} layoutId={`profile-card-${profile.id}`} transition={transition} className={`fpe-hero-card${inUse ? " is-active" : ""}`} style={maskStyle(heroCorners.mask)}>
        <div className="fpe-hero-top">
          <button type="button" className="fpe-hero-avatar" aria-label={t("profile.changeIcon")} onClick={() => setPicking(true)}>
            <motion.span className="fpe-hero-avatar-art" layoutId={`profile-avatar-${profile.id}`} transition={transition}><Avatar id={profile.avatar} /></motion.span>
            {hasPin(profile) && <span className="fmp-card-lock" aria-hidden><Lock size={11} /></span>}
          </button>
          <span className="fpe-hero-pill-meta">{inUse ? t("profile.activeProfile") : t("profile.label")}</span>
        </div>
        <div className="fpe-hero-bottom">
          <div className="fpe-hero-text"><strong className="fpe-hero-name">{name.trim() || profile.name}</strong></div>
          <button type="button" className="fpe-hero-customize" onClick={() => setPicking(true)}>{t("profile.customize")}</button>
        </div>
        <SmoothStroke corners={heroCorners} inset={1} stroke={inUse ? "rgb(255 255 255 / 0.22)" : "var(--fmp-card-rim)"} width={1.5} />
      </motion.div>

      <motion.div className="fpe-body" initial={reduced ? { opacity: 0 } : { opacity: 0, filter: "blur(6px)" }} animate={reduced ? { opacity: 1 } : { opacity: 1, filter: "blur(0px)" }} exit={reduced ? { opacity: 0 } : { opacity: 0, filter: "blur(6px)" }} transition={{ duration: reduced ? 0.08 : 0.26, ease: [0.22, 1, 0.36, 1] }}>
        <label className="fpe-name-field">
          <span className="fpe-name-label">{t("profile.nameLabel")}</span>
          <input value={name} maxLength={40} spellCheck={false} autoComplete="off" enterKeyHint="done" onChange={(e) => setName(e.target.value)} onBlur={saveName} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
        </label>
        {error && <p className="auth-error" role="alert">{error}</p>}
        <div className="fpe-rows">
          <ProfileLockRows profile={profile} variant="netflix" />
          {inUse && (
            <>
              <EditLinkRow icon={<Globe size={22} />} title={t("settings.displayLanguage.title")} sub={displayLanguageLabel} onClick={() => setLangTrayOpen(true)} />
              <FamilyPickerTray open={langTrayOpen} onClose={() => setLangTrayOpen(false)} title={t("settings.displayLanguage.title")} value={displayLanguage} options={languageOptions} onPick={pickDisplayLanguage} />
              <EditLinkRow icon={<Captions size={22} />} title={t("profile.audioSubtitlesTitle")} sub={t("profile.audioSubtitlesSub")} onClick={() => openSettings("subtitles", { embedded: true })} />
              <EditLinkRow icon={<Play size={22} />} title={t("profile.playbackAutoplayTitle")} sub={t("profile.playbackAutoplaySub")} onClick={() => openSettings("playback", { embedded: true })} />
            </>
          )}
          {account.profiles.length > 1 && (
            <>
              <EditLinkRow icon={<Trash size={21} />} title={t("profile.deleteProfile")} sub={t("profile.deleteProfileSub")} danger disabled={busy} onClick={() => setConfirmDelete(true)} />
              <FamilyConfirmTray open={confirmDelete} onClose={() => setConfirmDelete(false)} title={t("profile.deleteProfile")} description={t("profile.deleteConfirmQuoted", { name: profile.name })} confirmLabel={busy ? t("profile.deleting") : t("profile.deleteProfile")} cancelLabel={t("common.cancel")} pending={busy} onConfirm={() => run(() => account.deleteProfile(profile.id), onDone)} />
            </>
          )}
        </div>
      </motion.div>
    </div>
  );
}
