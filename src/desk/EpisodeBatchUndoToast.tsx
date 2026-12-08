import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import { QueryClientContext } from "@tanstack/react-query";
import { memo, useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { NoticeToast } from "../components/shared/notice";
import {
  clearEpisodeBatchUndo,
  touchEpisodeBatchUndo,
  undoLastEpisodeBatch,
  useEpisodeBatchUndo,
} from "../lib/anime/bingePlan";
import { useT } from "../lib/i18n";
import { createStore } from "../lib/store";

export const EPISODE_BATCH_UNDO_TOAST_MS = 7_000;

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

/** Crisp bottom Undo toast shown when bulk "Mark up to Ep N as Watched" runs. */
export const EpisodeBatchUndoToast = memo(function EpisodeBatchUndoToast({ primary = false }: { primary?: boolean } = {}) {
  const t = useT();
  const isPrimary = usePrimaryToastHost(primary);
  const batch = useEpisodeBatchUndo();
  const qc = useContext(QueryClientContext) ?? undefined;

  if (!isPrimary || typeof document === "undefined") return null;

  return createPortal(
    <div className="toast-stack dk-epg-toast-stack" onPointerEnter={touchEpisodeBatchUndo} onPointerLeave={touchEpisodeBatchUndo}>
      <NoticeToast
        value={batch}
        onDismiss={clearEpisodeBatchUndo}
        timeoutMs={EPISODE_BATCH_UNDO_TOAST_MS}
        resetKey={batch?.key}
        pauseOnHover
        dataKind="episode-batch-watched"
        icon={<ArrowUturnLeftIcon className="toast-icon" width={20} height={20} strokeWidth={1.7} aria-hidden />}
        itemKey={(s) => s.key}
        action={() => ({
          label: t("browse.continue.undo"),
          variant: "glass",
          className: "toast-action",
          onClick: () => {
            void undoLastEpisodeBatch(qc);
          },
        })}
      >
        {(shown) => (
          <strong className="dk-epg-toast-msg tabular">
            {t("detail.episode.markedBatchWatchedToast", { count: shown.count })}
          </strong>
        )}
      </NoticeToast>
    </div>,
    document.body,
  );
});
