import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import { QueryClientContext } from "@tanstack/react-query";
import { memo, useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { NoticeToast } from "../components/shared/notice";
import {
  clearDismissedContinue,
  undoLastContinueDismiss,
  useDismissedContinue,
} from "../lib/library/continuePrefs";
import { createStore } from "../lib/store";
import "./continueControls.css";

export const CONTINUE_UNDO_TOAST_MS = 6_000;

// Ensure only one toast portal mounts even when ContinueRow lives in multiple kept tabs (Home + Library).
const hostsStore = createStore<readonly number[]>([]);
let hostSeq = 0;

function usePrimaryToastHost(): boolean {
  const [id] = useState(() => ++hostSeq);
  useEffect(() => {
    hostsStore.set((prev) => [...prev, id]);
    return () => {
      hostsStore.set((prev) => prev.filter((h) => h !== id));
    };
  }, [id]);
  const hosts = hostsStore.use();
  return hosts[0] === id;
}

/** Crisp bottom Undo toast shown when a user removes a title from Continue Watching. */
export const ContinueUndoToast = memo(function ContinueUndoToast() {
  const isPrimary = usePrimaryToastHost();
  const dismissed = useDismissedContinue();
  const qc = useContext(QueryClientContext) ?? undefined;

  if (!isPrimary || typeof document === "undefined") return null;

  return createPortal(
    <div className="toast-stack dk-cw-toast-stack">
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
          label: "Undo",
          variant: "glass",
          className: "toast-action",
          onClick: () => {
            void undoLastContinueDismiss(qc);
          },
        })}
      >
        {(shown) => (
          <strong className="dk-cw-toast-msg">
            Removed &quot;{shown.entry.name}&quot; from Continue Watching
          </strong>
        )}
      </NoticeToast>
    </div>,
    document.body,
  );
});
