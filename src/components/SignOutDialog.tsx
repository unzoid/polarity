import { Dialog } from "@base-ui/react/dialog";
import { useState } from "react";
import { useAccount } from "../lib/account";
import { useT } from "../lib/i18n";
import { SignOut } from "./icons";
import { Button } from "./ui/Button";

export function SignOutDialog() {
  const t = useT();
  const account = useAccount();
  const [busy, setBusy] = useState<"retry" | "discard" | null>(null);
  const count = account.signOutBlocked;
  const run = async (kind: "retry" | "discard") => {
    setBusy(kind);
    try {
      await account.signOut(kind === "discard" ? { discard: true } : undefined);
    } finally {
      setBusy(null);
    }
  };
  return (
    <Dialog.Root open={count !== null} onOpenChange={(o) => !o && !busy && account.cancelSignOut()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="party-dialog-scrim" />
        <Dialog.Popup className="party-dialog">
          <div className="party-dialog-icon" aria-hidden><SignOut size={22} /></div>
          <Dialog.Title className="party-dialog-title">{t("account.signOutUnsyncedTitle")}</Dialog.Title>
          <Dialog.Description className="party-dialog-text">{t("account.signOutUnsyncedBody", { count: count ?? 0 })}</Dialog.Description>
          <div className="sign-out-dialog-actions">
            <Button variant="accent" size="block" busy={busy === "retry"} disabled={!!busy} onClick={() => void run("retry")}>{t("common.tryAgain")}</Button>
            <Button variant="danger" size="block" busy={busy === "discard"} disabled={!!busy} onClick={() => void run("discard")}>{t("account.signOutAnyway")}</Button>
            <Dialog.Close render={<Button size="block" disabled={!!busy} />}>{t("common.cancel")}</Dialog.Close>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
