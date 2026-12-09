import { Dialog } from "@base-ui/react/dialog";
import { useCallback, useEffect, useRef, useState } from "react";
import { errorMessage } from "../lib/errors";
import { t, useT } from "../lib/i18n";
import { canOpenFiles, onFileDrag, onFilesDropped, pickFiles, playFiles, setOpenFilesOpen, useOpenFilesOpen, type DragState, type LocalFile } from "../lib/localFiles";
import { useRouter } from "../lib/router";
import { actionFor, isSettingsOpen } from "../lib/settings";
import { Close, OpenFile } from "./icons";

export function OpenFilesHost({ enabled = canOpenFiles }: { enabled?: boolean } = {}) {
  const tr = useT();
  const open = useOpenFilesOpen();
  const [drag, setDrag] = useState<DragState>({ over: false });
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const byDrag = useRef(false);
  const openRef = useRef(open);
  openRef.current = open;
  const { current, navigate, replace } = useRouter();
  const playingRef = useRef(false);
  playingRef.current = current.name === "player";

  const play = useCallback(async (files: LocalFile[], start?: LocalFile) => {
    const route = await playFiles(files, start);
    if (!route) return;
    setOpenFilesOpen(false);
    (playingRef.current ? replace : navigate)(route);
  }, [navigate, replace]);

  useEffect(() => {
    const drags = onFileDrag((state) => {
      setDrag(state);
      if (state.over) {
        setProblem(null);
        if (!openRef.current) { byDrag.current = true; setOpenFilesOpen(true); }
      } else if (!state.dropped && byDrag.current) setOpenFilesOpen(false);
    });
    const drops = onFilesDropped((files) => {
      if (files.length) return void play(files);
      setOpenFilesOpen(true);
      setProblem(t("common.openFiles.videoOnlyError"));
    });
    return () => { void drags.then((f) => f()); void drops.then((f) => f()); };
  }, [play]);

  useEffect(() => { if (!open) { setProblem(null); byDrag.current = false; } }, [open]);

  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || isSettingsOpen()) return;
      const target = e.target as HTMLElement | null;
      const hasMod = e.ctrlKey || e.metaKey || e.altKey;
      if (!hasMod && (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target?.isContentEditable)) return;
      if (actionFor(e, "app") !== "openFile") return;
      e.preventDefault();
      setOpenFilesOpen(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);

  const browse = async () => {
    setBusy(true);
    setProblem(null);
    try {
      const files = await pickFiles();
      if (files.length) await play(files);
    } catch (e) {
      setProblem(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  if (!enabled) return null;
  const line = !drag.over ? null
    : drag.videos ? tr("common.openFiles.releaseFiles", { count: drag.videos })
    : drag.folders ? (drag.folders === 1 ? tr("common.openFiles.releaseOneFolder") : tr("common.openFiles.releaseManyFolders"))
    : tr("common.openFiles.videoOnlyDrag");
  const refused = drag.over && !drag.videos && !drag.folders;
  const [dropBefore, dropAfter = ""] = tr("common.openFiles.dropOrBrowse", { browse: "\u0000" }).split("\u0000");

  return (
    <Dialog.Root open={open} onOpenChange={setOpenFilesOpen}>
      <Dialog.Portal>
        <Dialog.Backdrop className="open-files-scrim" />
        <Dialog.Popup className="open-files" data-dragging={drag.over || undefined}>
          <Dialog.Title className="open-files-label">{tr("common.openFiles.title")}</Dialog.Title>
          <Dialog.Close className="open-files-close pressable" aria-label={tr("common.close")}><Close size={18} /></Dialog.Close>
          <div className="open-files-zone" data-refused={refused || undefined} data-busy={busy || undefined} onClick={() => !busy && !drag.over && void browse()}>
            <div className="open-files-stack" aria-hidden>
              <span className="open-files-card" data-side="left"><span className="open-files-kind">MKV</span></span>
              <span className="open-files-card" data-side="right"><span className="open-files-kind">MP4</span></span>
              <span className="open-files-card" data-side="center"><OpenFile size={20} /></span>
            </div>
            <div className="open-files-lines">
              <p className="open-files-title" data-shown={!line || undefined} aria-hidden={!!line}>
                {dropBefore}<button type="button" className="open-files-browse" onClick={(e) => { e.stopPropagation(); void browse(); }} disabled={busy}>{tr("common.openFiles.browse")}</button>{dropAfter}
              </p>
              <p className="open-files-title" data-shown={!!line || undefined} aria-live="polite">{line}</p>
            </div>
            <p className="open-files-hint" data-problem={!!problem || undefined}>{problem ?? tr("common.openFiles.subtitlesHint")}</p>
          </div>
          <p className="open-files-foot">{tr("common.openFiles.foot")}</p>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
