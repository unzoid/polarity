import "../styles/account.css";
import { motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useAccount, type AvatarId } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { errorMessage } from "../lib/errors";
import { openSettings } from "../lib/settings";
import { prefersReducedMotion } from "../lib/ui";
import { maskStyle, useAppleCorners } from "../lib/ui/cornerSmoothing";
import { IconPicker } from "../screens/account/ProfilesScreen";
import { Avatar } from "./Avatar";
import { Captions, ChevronRight, Lock, Play, Trash } from "./icons";
import { ProfileLockRows } from "./profileLock/ProfileLockRows";
import { FamilyConfirmTray, SmoothStroke } from "./settings/FamilyTray";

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
  const account = useAccount();
  const profile = account.profiles.find((p) => p.id === id);
  const [name, setName] = useState(profile?.name ?? "");
  const [picking, setPicking] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const heroRef = useRef<HTMLDivElement>(null);
  const heroCorners = useAppleCorners(heroRef, 22, 60, !picking);
  const reduced = prefersReducedMotion();

  useEffect(() => {
    onHead?.(picking ? { label: "Choose Icon", back: () => setPicking(false) } : undefined);
    return () => onHead?.(undefined);
  }, [picking, onHead]);
  if (!profile) return null;

  const inUse = account.profile?.id === profile.id;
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
          <button type="button" className="fpe-hero-avatar" aria-label="Change profile icon" onClick={() => setPicking(true)}>
            <motion.span className="fpe-hero-avatar-art" layoutId={`profile-avatar-${profile.id}`} transition={transition}><Avatar id={profile.avatar} /></motion.span>
            {hasPin(profile) && <span className="fmp-card-lock" aria-hidden><Lock size={11} /></span>}
          </button>
          <span className="fpe-hero-pill-meta">{inUse ? "Active Profile" : "Profile"}</span>
        </div>
        <div className="fpe-hero-bottom">
          <div className="fpe-hero-text"><strong className="fpe-hero-name">{name.trim() || profile.name}</strong></div>
          <button type="button" className="fpe-hero-customize" onClick={() => setPicking(true)}>Customize</button>
        </div>
        <SmoothStroke corners={heroCorners} inset={1} stroke={inUse ? "rgb(255 255 255 / 0.22)" : "var(--fmp-card-rim)"} width={1.5} />
      </motion.div>

      <motion.div className="fpe-body" initial={reduced ? { opacity: 0 } : { opacity: 0, filter: "blur(6px)" }} animate={reduced ? { opacity: 1 } : { opacity: 1, filter: "blur(0px)" }} exit={reduced ? { opacity: 0 } : { opacity: 0, filter: "blur(6px)" }} transition={{ duration: reduced ? 0.08 : 0.26, ease: [0.22, 1, 0.36, 1] }}>
        <label className="fpe-name-field">
          <span className="fpe-name-label">Profile Name</span>
          <input value={name} maxLength={40} spellCheck={false} autoComplete="off" enterKeyHint="done" onChange={(e) => setName(e.target.value)} onBlur={saveName} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
        </label>
        {error && <p className="auth-error" role="alert">{error}</p>}
        <div className="fpe-rows">
          <ProfileLockRows profile={profile} variant="netflix" />
          {inUse && (
            <>
              <EditLinkRow icon={<Captions size={22} />} title="Audio & Subtitles" sub="Language, style and default tracks" onClick={() => openSettings("subtitles", { embedded: true })} />
              <EditLinkRow icon={<Play size={22} />} title="Playback & Autoplay" sub="Next episode, skipping and resuming" onClick={() => openSettings("playback", { embedded: true })} />
            </>
          )}
          {account.profiles.length > 1 && (
            <>
              <EditLinkRow icon={<Trash size={21} />} title="Delete Profile" sub="Removes this profile and its watch history" danger disabled={busy} onClick={() => setConfirmDelete(true)} />
              <FamilyConfirmTray open={confirmDelete} onClose={() => setConfirmDelete(false)} title="Delete Profile" description={`Delete "${profile.name}" and its watch history? This can't be undone.`} confirmLabel={busy ? "Deleting…" : "Delete Profile"} pending={busy} onConfirm={() => run(() => account.deleteProfile(profile.id), onDone)} />
            </>
          )}
        </div>
      </motion.div>
    </div>
  );
}
