import { useEffect, useState } from "react";
import { onAccountFull } from "../lib/account/accountFull";
import type { AccountError } from "../lib/account/backend";
import { useT } from "../lib/i18n";
import { NoticeToast, SAVE_FAILURE_MS } from "./shared/notice";

export function AccountFullToast({ tv }: { tv: boolean }) {
  const t = useT();
  const [full, setFull] = useState<AccountError | null>(null);
  useEffect(() => onAccountFull(setFull), []);
  return (
    <NoticeToast value={full} onDismiss={() => setFull(null)} tv={tv} timeoutMs={SAVE_FAILURE_MS} pauseOnHover lines className="store-toast" dataKind="account-full">
      {(shown) => (
        <>
          <strong>{t("account.fullToastTitle")}</strong>
          <span>{t("account.fullToastBody")}</span>
          <span className="toast-detail">{shown.message}</span>
        </>
      )}
    </NoticeToast>
  );
}
