import "./abLoop.css";
import { useEffect, useRef, useState } from "react";
import { formatTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import {
  abLoopStatusLabel,
  addBookmark,
  isAbLoopActive,
  removeBookmark,
  updateBookmarkLabel,
  useVideoBookmarks,
  type AbLoopState,
  type VideoBookmark,
} from "../../lib/playback/bookmarks";
import { Check, Close, Edit, Plus, Trash } from "../icons";

export interface BookmarksPopoverProps {
  videoId: string;
  currentTime: number;
  getCurrentTime?: () => number;
  duration?: number;
  abLoop: AbLoopState;
  onCycleLoop?: () => void;
  onSetA: (time?: number) => void;
  onSetB: (time?: number) => void;
  onClearLoop: () => void;
  onSeek: (time: number) => void;
  onClose?: () => void;
  onBookmarkAdded?: (bookmark: VideoBookmark) => void;
  className?: string;
}

export function BookmarksPopover({
  videoId,
  currentTime,
  getCurrentTime,
  abLoop,
  onSetA,
  onSetB,
  onClearLoop,
  onSeek,
  onClose,
  onBookmarkAdded,
  className,
}: BookmarksPopoverProps) {
  const t = useT();
  const bookmarks = useVideoBookmarks(videoId);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);
  const cancelNextBlurRef = useRef(false);

  const readNow = () => (getCurrentTime ? getCurrentTime() : currentTime);
  const loopActive = isAbLoopActive(abLoop);
  const hasLoopPoint = abLoop.a != null || abLoop.b != null;
  const loopSummary = abLoopStatusLabel(abLoop) || t("common.off");

  useEffect(() => {
    if (editingId && inputRef.current) {
      inputRef.current.focus();
      inputRef.current.select();
    }
  }, [editingId]);

  // Clear edit state if the edited bookmark is deleted or video changes.
  useEffect(() => {
    if (editingId && !bookmarks.some((b) => b.id === editingId)) {
      setEditingId(null);
      setDraft("");
    }
  }, [bookmarks, editingId]);

  const startRename = (bm: VideoBookmark) => {
    cancelNextBlurRef.current = false;
    setEditingId(bm.id);
    setDraft(bm.label);
  };

  const commitRename = (id: string) => {
    updateBookmarkLabel(videoId, id, draft);
    setEditingId(null);
    setDraft("");
  };

  const cancelRename = () => {
    cancelNextBlurRef.current = true;
    setEditingId(null);
    setDraft("");
  };

  const handleAddBookmark = () => {
    const created = addBookmark(videoId, readNow());
    if (created) onBookmarkAdded?.(created);
  };

  return (
    <div
      className={className ? `bm-popover ${className}` : "bm-popover"}
      role={onClose ? "dialog" : "region"}
      aria-label={t("player.bookmarks.aria")}
      onKeyDown={(e) => {
        if (e.key === "Escape" && !editingId && onClose) {
          e.stopPropagation();
          onClose();
        }
      }}
    >
      <div className="bm-head">
        <div className="bm-head-title-wrap">
          <h3 className="bm-title">{t("player.bookmarks.title")}</h3>
          {bookmarks.length > 0 && <span className="bm-count tabular">{bookmarks.length}</span>}
        </div>
        {onClose && (
          <button type="button" className="bm-close" onClick={onClose} aria-label={t("player.bookmarks.closeAria")}>
            <Close size={15} />
          </button>
        )}
      </div>

      <section className="bm-section" aria-label={t("player.bookmarks.abLoop")}>
        <div className="bm-section-head">
          <span className="bm-section-label">{t("player.bookmarks.abLoop")}</span>
          <span className="bm-loop-status tabular" data-active={loopActive || undefined}>
            {loopSummary}
          </span>
        </div>
        <div className="bm-loop-controls">
          <button
            type="button"
            className="bm-loop-btn tabular"
            aria-pressed={abLoop.a != null}
            onClick={() => onSetA(readNow())}
          >
            {abLoop.a != null ? t("player.bookmarks.pointAValue", { time: formatTime(abLoop.a) }) : t("player.bookmarks.setA")}
          </button>
          <button
            type="button"
            className="bm-loop-btn tabular"
            aria-pressed={abLoop.b != null}
            onClick={() => onSetB(readNow())}
          >
            {abLoop.b != null ? t("player.bookmarks.pointBValue", { time: formatTime(abLoop.b) }) : t("player.bookmarks.setB")}
          </button>
          <button
            type="button"
            className="bm-loop-btn bm-loop-btn-clear"
            disabled={!hasLoopPoint}
            onClick={onClearLoop}
          >
            {t("common.clear")}
          </button>
        </div>
      </section>

      <div className="bm-divider" role="separator" />

      <section className="bm-section" aria-label={t("player.bookmarks.sceneBookmarksAria")}>
        <button type="button" className="bm-add-btn" onClick={handleAddBookmark}>
          <span className="bm-add-btn-lead">
            <Plus size={15} />
            <span>{t("player.bookmarks.addCurrentMoment")}</span>
          </span>
          <span className="bm-add-btn-time tabular">{formatTime(currentTime)}</span>
        </button>

        {bookmarks.length === 0 ? (
          <p className="bm-empty">{t("player.bookmarks.empty")}</p>
        ) : (
          <ul className="bm-list" aria-label={t("player.bookmarks.savedListAria")}>
            {bookmarks.map((bm) => {
              const isEditing = editingId === bm.id;
              const ts = formatTime(bm.time);
              const fallbackLabel = t("player.bookmarks.defaultLabel");
              return (
                <li key={bm.id} className="bm-row" data-editing={isEditing || undefined}>
                  {isEditing ? (
                    <form
                      className="bm-rename-form"
                      onSubmit={(e) => {
                        e.preventDefault();
                        commitRename(bm.id);
                      }}
                      onBlur={(e) => {
                        if (cancelNextBlurRef.current) {
                          cancelNextBlurRef.current = false;
                          return;
                        }
                        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                          commitRename(bm.id);
                        }
                      }}
                    >
                      <span className="bm-row-time tabular">{ts}</span>
                      <input
                        ref={inputRef}
                        className="bm-rename-input"
                        type="text"
                        value={draft}
                        maxLength={120}
                        placeholder={t("player.bookmarks.labelPlaceholder")}
                        aria-label={t("player.bookmarks.labelInputAria", { time: ts })}
                        onChange={(e) => setDraft(e.target.value)}
                        onKeyDown={(e) => {
                          e.stopPropagation();
                          if (e.key === "Escape") {
                            e.preventDefault();
                            cancelRename();
                          }
                        }}
                      />
                      <button
                        type="submit"
                        className="bm-icon-btn"
                        aria-label={t("player.bookmarks.saveLabelAria", { time: ts })}
                        onMouseDown={(e) => e.preventDefault()}
                      >
                        <Check size={14} />
                      </button>
                      <button
                        type="button"
                        className="bm-icon-btn"
                        aria-label={t("player.bookmarks.cancelRenameAria")}
                        onMouseDown={(e) => {
                          e.preventDefault();
                          cancelNextBlurRef.current = true;
                        }}
                        onClick={cancelRename}
                      >
                        <Close size={14} />
                      </button>
                    </form>
                  ) : (
                    <>
                      <button
                        type="button"
                        className="bm-row-jump"
                        onClick={() => onSeek(bm.time)}
                        onDoubleClick={() => startRename(bm)}
                        aria-label={t("player.bookmarks.jumpToAria", { label: bm.label || fallbackLabel, time: ts })}
                      >
                        <span className="bm-row-pin" aria-hidden="true" />
                        <span className="bm-row-time tabular">{ts}</span>
                        <span className="bm-row-label" data-placeholder={!bm.label || undefined}>
                          {bm.label || fallbackLabel}
                        </span>
                      </button>
                      <div className="bm-row-actions">
                        <button
                          type="button"
                          className="bm-icon-btn"
                          onClick={() => startRename(bm)}
                          aria-label={t("player.bookmarks.renameAria", { time: ts })}
                        >
                          <Edit size={14} />
                        </button>
                        <button
                          type="button"
                          className="bm-icon-btn"
                          data-danger="true"
                          onClick={() => removeBookmark(videoId, bm.id)}
                          aria-label={t("player.bookmarks.deleteAria", { time: ts })}
                        >
                          <Trash size={14} />
                        </button>
                      </div>
                    </>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </div>
  );
}
