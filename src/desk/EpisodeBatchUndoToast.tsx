import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import { QueryClientContext } from "@tanstack/react-query";
import { memo, useContext, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { NoticeToast } from "../components/shared/notice";
import {
  clearEpisodeBatchUndo,
  undoLastEpisodeBatch,
  useEpisodeBatchUndo,
} from "../lib/anime/bingePlan";
import { createStore } from "../lib/store";

export const EPISODE_BATCH_UNDO_TOAST_MS = 7_000;

// Ensure only one toast portal mounts even if multiple EpisodeGrid instances exist simultaneously.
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

/** Crisp bottom Undo toast shown when bulk "Mark up to Ep N as Watched" runs. */
export const EpisodeBatchUndoToast = memo(function EpisodeBatchUndoToast() {
  const isPrimary = usePrimaryToastHost();
  const batch = useEpisodeBatchUndo();
  const qc = useContext(QueryClientContext) ?? undefined;

  if (!isPrimary || typeof document === "undefined") return null;

  return createPortal(
    <div className="toast-stack dk-epg-toast-stack">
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
          label: "Undo",
          variant: "glass",
          className: "toast-action",
          onClick: () => {
            void undoLastEpisodeBatch(qc);
          },
        })}
      >
        {(shown) => (
          <strong className="dk-epg-toast-msg tabular">
            Marked {shown.count.toLocaleString()} {shown.count === 1 ? "episode" : "episodes"} as watched
          </strong>
        )}
      </NoticeToast>
    </div>,
    document.body,
  );
});
