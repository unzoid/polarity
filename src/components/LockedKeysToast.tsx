import { useState } from "react";
import { useAccount, useSecretsLocked } from "../lib/account";
import { Lock } from "./icons";
import { showWhereStored } from "./settings/secretsNote";
import { NoticeToast, SAVE_FAILURE_MS } from "./shared/notice";

const dismissed = new Set<string>();

export function LockedKeysToast({ tv }: { tv: boolean }) {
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
        label: "Unlock",
        variant: "primary",
        onClick: () => {
          dismiss();
          showWhereStored();
        },
      })}
    >
      {() => (
        <>
          <strong>Add-ons are locked on this device</strong>
          <span>
            Your API keys and add-ons are encrypted with your passphrase. Enter it{tv ? " in Settings → Account" : ""} to use them here.
          </span>
        </>
      )}
    </NoticeToast>
  );
}
