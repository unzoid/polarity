import { useEffect, useLayoutEffect, useState, type RefObject } from "react";
import { api } from "../../lib/api";
import { warnFailed } from "../../lib/errors";
import { feedbackContext, feedbackUrl } from "../../lib/feedback";
import { useFriends } from "../../lib/friends";
import { prefersReducedMotion } from "../../lib/ui";
import { appVersion } from "../../lib/updater";
import { flyToNavbar, hasNavbarTarget } from "../../screens/account/profileHandoff";

export function reportProblem() {
  void appVersion().catch(() => undefined).then((v) => api.openExternal(feedbackUrl("bug", feedbackContext(v)))).catch(warnFailed("Opening the bug report form"));
}

export function usePendingFriendCount() {
  const { entries, invites } = useFriends();
  const requests = entries.filter((e) => e.state === "pending" && e.incoming).length;
  return { requests, total: requests + invites.length };
}

export function useAppVersion(enabled = true) {
  const [version, setVersion] = useState<string>();
  useEffect(() => {
    if (enabled) void appVersion().then(setVersion, () => undefined);
  }, [enabled]);
  return version;
}

/** Coordinates flying a chosen profile avatar into the navbar once mounted. */
export function useProfileAvatarFlight(
  active: boolean,
  artRef: RefObject<HTMLElement | null>,
  { minFrames = 1, onReady, onSkip, onAfterFly }: { minFrames?: number; onReady?: () => void; onSkip?: () => void; onAfterFly?: () => void },
) {
  useLayoutEffect(() => {
    if (!active) return;
    const avatar = artRef.current?.querySelector<HTMLElement>(".avatar");
    if (!avatar || prefersReducedMotion()) {
      onSkip?.();
      return;
    }
    document.documentElement.dataset.profileHandoff = "";
    let raf = 0;
    let frames = 0;
    let flew = false;
    const startedAt = performance.now();
    const step = () => {
      frames += 1;
      if (frames >= minFrames && (hasNavbarTarget() || performance.now() - startedAt > 360)) {
        onReady?.();
        if (flyToNavbar(avatar)) flew = true;
        else delete document.documentElement.dataset.profileHandoff;
        onAfterFly?.();
        return;
      }
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(raf);
      if (!flew) delete document.documentElement.dataset.profileHandoff;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);
}
