import { useEffect, useState } from "react";
import { onFirstPlainSync } from "../lib/account";
import { useT } from "../lib/i18n";
import { showWhereStored } from "./settings/secretsNote";
import { NoticeToast, SAVE_FAILURE_MS } from "./shared/notice";

export function SecretsSyncToast({ tv }: { tv: boolean }) {
  const t = useT();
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
        label: t("account.setPassphrase"),
        variant: "primary",
        onClick: () => {
          setSpace(null);
          showWhereStored();
        },
      })}
    >
      {() => (
        <>
          <strong>{t("account.unencryptedSyncTitle")}</strong>
          <span>
            {tv ? t("account.unencryptedSyncBodyTv") : t("account.unencryptedSyncBody")}
          </span>
        </>
      )}
    </NoticeToast>
  );
}
