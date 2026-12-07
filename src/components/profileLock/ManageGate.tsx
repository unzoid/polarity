import { useEffect, useState, type ReactNode } from "react";
import { useAccount, type Account } from "../../lib/account";
import { guardManage } from "../../lib/account/profileGuard";
import { unlockToManage } from "../../lib/account/profileRules";
import { MANAGE_UNLOCK_MS, manageGranted } from "../../lib/account/unlock";
import { ActionRow, Card } from "../settings/rows";

/** Re-verifies parent/account authorization before destructive or security-sensitive account actions. */
export function guardAccountManage(account: Pick<Account, "profile" | "profiles" | "guardContext">): Promise<boolean> {
  const ctx =
    typeof account.guardContext === "function"
      ? account.guardContext()
      : { actor: account.profile ?? null, profiles: account.profiles ?? [], reauth: null, setLock: async () => {} };
  return guardManage(ctx);
}

function findManageExpiry(actorId: string | null, now: number): number | null {
  if (!manageGranted(actorId, now)) return null;
  let lo = now;
  let hi = now + MANAGE_UNLOCK_MS + 1;
  if (manageGranted(actorId, hi)) return hi;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (manageGranted(actorId, mid)) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * Settings → Account from a restricted profile (lib/account/profileRules.ts): locked until a PIN of a profile
 * without a limit, or the account itself, is given. Everything on the page (and what's added to it later) is
 * behind it.
 */
export function ManageGate({ children }: { children: ReactNode }) {
  const account = useAccount();
  const [rev, setRev] = useState(0);
  const actor = account.profile ?? null;
  const actorId = actor?.id ?? null;
  const unlock = unlockToManage(actor, account.profiles ?? []);
  const needsGate = unlock.by !== "none";
  const granted = !needsGate || manageGranted(actorId);

  useEffect(() => {
    if (!needsGate || !granted) return;
    const now = Date.now();
    const until = findManageExpiry(actorId, now);
    if (until === null) {
      setRev((n) => n + 1);
      return;
    }
    const delay = Math.max(1, until - now);
    const id = window.setTimeout(() => setRev((n) => n + 1), delay);
    const onWake = () => {
      if (!manageGranted(actorId)) setRev((n) => n + 1);
    };
    document.addEventListener("visibilitychange", onWake);
    window.addEventListener("focus", onWake);
    return () => {
      window.clearTimeout(id);
      document.removeEventListener("visibilitychange", onWake);
      window.removeEventListener("focus", onWake);
    };
  }, [needsGate, granted, actorId, rev]);

  if (granted) return children;
  return (
    <Card footer="Profiles, the email, sign-ins and the account itself are managed from a profile without a viewing limit.">
      <ActionRow
        title="This profile has a viewing limit"
        caption={unlock.by === "pin" ? "Enter a parent's PIN to manage the account." : "Confirm it's your account with a code sent to its email."}
        label="Unlock"
        variant="primary"
        onClick={() => void guardAccountManage(account).then((ok) => ok && setRev((n) => n + 1))}
      />
    </Card>
  );
}
