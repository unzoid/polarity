import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import { QueryClientContext } from "@tanstack/react-query";
import { memo, useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { NoticeToast } from "../components/shared/notice";
import { useT } from "../lib/i18n";
import {
  clearDismissedContinue,
  touchDismissedContinue,
  undoLastContinueDismiss,
  useDismissedContinue,
} from "../lib/library/continuePrefs";
import { createStore } from "../lib/store";
import "./continueControls.css";

export const CONTINUE_UNDO_TOAST_MS = 6_000;

// Ensure only one toast portal mounts; a shell-level primary host always wins over view-level fallbacks.
type HostEntry = { id: number; primary: boolean };
const hostsStore = createStore<readonly HostEntry[]>([]);
let hostSeq = 0;

function usePrimaryToastHost(primary: boolean): boolean {
  const [id] = useState(() => ++hostSeq);
  useEffect(() => {
    hostsStore.set((prev) => [...prev, { id, primary }]);
    return () => {
      hostsStore.set((prev) => prev.filter((h) => h.id !== id));
    };
  }, [id, primary]);
  const hosts = hostsStore.use();
  const winner = hosts.find((h) => h.primary) ?? hosts[0];
  return winner?.id === id;
}

/** Crisp bottom Undo toast shown when a user removes a title from Continue Watching. */
export const ContinueUndoToast = memo(function ContinueUndoToast({ primary = false }: { primary?: boolean } = {}) {
  const t = useT();
  const isPrimary = usePrimaryToastHost(primary);
  const dismissed = useDismissedContinue();
  const qc = useContext(QueryClientContext) ?? undefined;

  if (!isPrimary || typeof document === "undefined") return null;

  return createPortal(
    <div className="toast-stack dk-cw-toast-stack" onPointerEnter={touchDismissedContinue} onPointerLeave={touchDismissedContinue}>
      <NoticeToast
        value={dismissed}
        onDismiss={clearDismissedContinue}
        timeoutMs={CONTINUE_UNDO_TOAST_MS}
        resetKey={dismissed?.key}
        pauseOnHover
        dataKind="continue-dismissed"
        icon={<ArrowUturnLeftIcon className="toast-icon" width={20} height={20} strokeWidth={1.7} aria-hidden />}
        itemKey={(s) => s.key}
        action={() => ({
          label: t("browse.continue.undo"),
          variant: "glass",
          className: "toast-action",
          onClick: () => {
            void undoLastContinueDismiss(qc);
          },
        })}
      >
        {(shown) => (
          <strong className="dk-cw-toast-msg">
            {t("browse.continue.removedToast", { title: shown.entry.name })}
          </strong>
        )}
      </NoticeToast>
    </div>,
    document.body,
  );
});
