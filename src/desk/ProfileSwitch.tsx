import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Avatar } from "../components/Avatar";
import { useProfileAvatarFlight } from "../components/shared/settingsProfiles";
import { useAccount, type Profile } from "../lib/account";
import { hasPin } from "../lib/account/profileRules";
import { prefersReducedMotion } from "../lib/ui";

type SwitchState = { profile: Profile; phase: "in" | "out" } | null;

let current: SwitchState = null;
let pendingPinProfile: Profile | null = null;
let pendingPinClearTimer = 0;
const listeners = new Set<() => void>();
const setSwitch = (next: SwitchState) => { current = next; listeners.forEach((l) => l()); };

export async function switchProfileWithAnimation(profile: Profile, choose: (p: Profile) => Promise<void>) {
  if (prefersReducedMotion()) return choose(profile);
  const locked = hasPin(profile);
  const enteredAt = performance.now();
  if (!locked) {
    setSwitch({ profile, phase: "in" });
    await new Promise<void>((r) => requestAnimationFrame(() => r()));
  }
  try { await choose(profile); } catch (e) { setSwitch(null); throw e; }
  if (locked) return;
  const remain = 260 - (performance.now() - enteredAt);
  if (remain > 0) await new Promise<void>((r) => window.setTimeout(r, remain));
  setSwitch({ profile, phase: "out" });
}

export function runAnimatedProfileSwitch(profile: Profile, choose: (p: Profile) => Promise<void>) {
  if (hasPin(profile) && !prefersReducedMotion()) {
    window.clearTimeout(pendingPinClearTimer);
    pendingPinProfile = profile;
    void choose(profile)
      .then(() => {
        pendingPinClearTimer = window.setTimeout(() => {
          if (pendingPinProfile?.id === profile.id) pendingPinProfile = null;
        }, 100);
      })
      .catch(() => {
        if (pendingPinProfile?.id === profile.id) pendingPinProfile = null;
      });
    return;
  }
  void switchProfileWithAnimation(profile, choose);
}

export function ProfileSwitchHost() {
  const state = useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, () => current);
  const account = useAccount();
  const activeId = account.status === "ready" ? account.profile?.id : undefined;
  const artRef = useRef<HTMLDivElement>(null);
  const [fading, setFading] = useState(false);
  const doneTimer = useRef(0);

  useEffect(() => {
    if (!activeId || pendingPinProfile?.id !== activeId) return;
    window.clearTimeout(pendingPinClearTimer);
    const target = pendingPinProfile;
    pendingPinProfile = null;
    setSwitch({ profile: target, phase: "in" });
    const t = window.setTimeout(() => setSwitch({ profile: target, phase: "out" }), 240);
    return () => window.clearTimeout(t);
  }, [activeId]);

  useEffect(() => {
    if (state?.phase !== "out") { setFading(false); window.clearTimeout(doneTimer.current); }
    return () => window.clearTimeout(doneTimer.current);
  }, [state]);

  useProfileAvatarFlight(state?.phase === "out", artRef, {
    onReady: () => setFading(true),
    onSkip: () => setSwitch(null),
    onAfterFly: () => { doneTimer.current = window.setTimeout(() => setSwitch(null), 540); },
  });

  if (!state) return null;
  return (
    <div className="dk-pswitch" data-fading={fading || undefined} aria-hidden>
      <div className="dk-pswitch-card" ref={artRef}>
        <Avatar id={state.profile.avatar} className="dk-pswitch-avatar" />
        <span className="dk-pswitch-name">{state.profile.name}</span>
      </div>
    </div>
  );
}
