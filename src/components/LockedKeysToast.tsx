import { useState } from "react";
import { useAccount, useSecretsLocked } from "../lib/account";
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
          <strong>Your add-ons are locked on this device</strong>
          <span>
            Your account's API keys and add-ons are encrypted with your passphrase, and they can't be used here until you type it
            {tv ? " in Settings → Account" : ""}.
          </span>
        </>
      )}
    </NoticeToast>
  );
}
