import { useEffect, useState } from "react";
import { onFirstPlainSync } from "../lib/account";
import { showWhereStored } from "./settings/secretsNote";
import { NoticeToast, SAVE_FAILURE_MS } from "./shared/notice";

export function SecretsSyncToast({ tv }: { tv: boolean }) {
  const [space, setSpace] = useState<string | null>(null);
  useEffect(() => onFirstPlainSync(setSpace), []);
  return (
    <NoticeToast
      value={space}
      onDismiss={() => setSpace(null)}
      tv={tv}
      timeoutMs={tv ? SAVE_FAILURE_MS : undefined}
      waitForParty
      lines
      className="store-toast"
      dataKind="secrets-plain"
      action={() => ({
        label: "Set a Passphrase",
        variant: "primary",
        onClick: () => {
          setSpace(null);
          showWhereStored();
        },
      })}
    >
      {() => (
        <>
          <strong>Your API keys now sync unencrypted</strong>
          <span>
            This device's keys and add-on links went to your account as they are: anyone with access to the account server could read them. Set a passphrase
            {tv ? " in Settings → Account on a computer or phone" : ""} to encrypt them.
          </span>
        </>
      )}
    </NoticeToast>
  );
}
