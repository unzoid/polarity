import { useState } from "react";
import { useAccount, useSecretsLocked } from "../lib/account";
import { useT } from "../lib/i18n";
import { Lock } from "./icons";
import { showWhereStored } from "./settings/secretsNote";
import { NoticeToast, SAVE_FAILURE_MS } from "./shared/notice";

const dismissed = new Set<string>();

export function LockedKeysToast({ tv }: { tv: boolean }) {
  const t = useT();
  const account = useAccount();
  const space = account.status === "ready" ? (account.profile?.id ?? null) : null;
  const locked = useSecretsLocked(space);
  const [, setDismissals] = useState(0);
  const dismiss = () => {
    if (space) dismissed.add(space);
    setDismissals((n) => n + 1);
  };
  const due = locked && !!space && !dismissed.has(space);
  return (
    <NoticeToast
      value={due ? space : null}
      onDismiss={dismiss}
      tv={tv}
      timeoutMs={tv ? SAVE_FAILURE_MS : undefined}
      resetKey={space}
      waitForParty
      lines
      className="store-toast"
      dataKind="secrets-locked"
      icon={<Lock className="toast-icon" />}
      action={() => ({
        label: t("profile.lock.unlock"),
        variant: "primary",
        onClick: () => {
          dismiss();
          showWhereStored();
        },
      })}
    >
      {() => (
        <>
          <strong>{t("account.lockedKeysTitle")}</strong>
          <span>
            {tv ? t("account.lockedKeysBodyTv") : t("account.lockedKeysBody")}
          </span>
        </>
      )}
    </NoticeToast>
  );
}
