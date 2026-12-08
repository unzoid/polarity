import ChevronDownIcon from "@heroicons/react/24/outline/ChevronDownIcon";
import ChevronUpIcon from "@heroicons/react/24/outline/ChevronUpIcon";
import QueueListIcon from "@heroicons/react/24/outline/QueueListIcon";
import XMarkIcon from "@heroicons/react/24/outline/XMarkIcon";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@ui-sdk/react/popover";
import { memo, useEffect, useRef, useState, type DragEvent } from "react";
import { createPortal } from "react-dom";
import { NoticeToast } from "../components/shared/notice";
import { Tip } from "../components/ui/Tooltip";
import { useLocale, useT } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { createPlaylistOf } from "../lib/library/playlists";
import {
  clearQueue,
  consumeNextQueuedItem,
  emitPlayQueueToast,
  moveQueueItem,
  onPlayQueueToast,
  queueEpisodeBadge,
  queueItemToPreview,
  removeFromQueue,
  usePlayQueue,
  type PlayQueueToast,
  type QueueItem,
} from "../lib/playback/playQueue";
import { useNavigation } from "../lib/router";
import { createStore } from "../lib/store";
import { sizedArt } from "../lib/ui";
import { IconPlay } from "../phone/icons";
import "./queue.css";

const QUEUE_TOAST_MS = 3_200;

function openQueuedItem(item: QueueItem, navigate: ReturnType<typeof useNavigation>["navigate"]) {
  if (item.videoId || item.type === "movie") {
    navigate({ name: "player", type: item.type, metaId: item.metaId, videoId: item.videoId ?? item.metaId });
  } else {
    navigate({ name: "detail", type: item.type, id: item.metaId, preview: queueItemToPreview(item) });
  }
}

function GripDots() {
  return (
    <svg width="12" height="16" viewBox="0 0 12 16" fill="currentColor" aria-hidden>
      <circle cx="4" cy="4" r="1.15" />
      <circle cx="8" cy="4" r="1.15" />
      <circle cx="4" cy="8" r="1.15" />
      <circle cx="8" cy="8" r="1.15" />
      <circle cx="4" cy="12" r="1.15" />
      <circle cx="8" cy="12" r="1.15" />
    </svg>
  );
}

// Ensure only one toast portal mounts even when QueueButton / QueueDrawer lives in multiple kept tabs.
const queueToastHostsStore = createStore<readonly number[]>([]);
let queueToastHostSeq = 0;

function usePrimaryQueueToastHost(): boolean {
  const [id] = useState(() => ++queueToastHostSeq);
  useEffect(() => {
    queueToastHostsStore.set((prev) => [...prev, id]);
    return () => {
      queueToastHostsStore.set((prev) => prev.filter((h) => h !== id));
    };
  }, [id]);
  const hosts = queueToastHostsStore.use();
  return hosts[0] === id;
}

/** Floating feedback for queue additions and saved playlists: the title's poster, what happened, and Undo. */
export const QueueToast = memo(function QueueToast() {
  const t = useT();
  const isPrimary = usePrimaryQueueToastHost();
  const [toast, setToast] = useState<PlayQueueToast | null>(null);
  // Kept past dismissal so the poster doesn't swap to the glyph while the toast fades out.
  const [poster, setPoster] = useState<string | null>(null);
  useEffect(
    () =>
      onPlayQueueToast((next) => {
        setToast(next);
        setPoster(next.poster ? (sizedArt(next.poster, "w185") ?? null) : null);
      }),
    [],
  );
  if (!isPrimary || typeof document === "undefined") return null;
  return createPortal(
    <div className="toast-stack dk-queue-toast-stack">
      <NoticeToast
        value={toast}
        onDismiss={() => setToast(null)}
        timeoutMs={QUEUE_TOAST_MS}
        resetKey={toast?.id}
        pauseOnHover
        dataKind="play-queue"
        className={poster ? "dk-queue-toast dk-queue-toast-art" : "dk-queue-toast"}
        icon={
          poster ? (
            <img className="dk-queue-toast-poster" src={poster} alt="" decoding="async" />
          ) : (
            <QueueListIcon className="toast-icon" width={20} height={20} strokeWidth={1.7} aria-hidden />
          )
        }
        action={(shown) =>
          shown.undoUid
            ? {
                label: t("library.queue.undo"),
                variant: "glass",
                className: "toast-action",
                onClick: () => {
                  removeFromQueue(shown.undoUid!);
                  setToast(null);
                },
              }
            : null
        }
        itemKey={(t) => t.id}
      >
        {(shown) => (
          <>
            <strong>{shown.message}</strong>
            {shown.detail && <span>{shown.detail}</span>}
          </>
        )}
      </NoticeToast>
    </div>,
    document.body,
  );
});

/** Compact navbar queue trigger (hidden when empty) and reorderable Up Next popover drawer. */
export const QueueDrawer = memo(function QueueDrawer() {
  const t = useT();
  const { locale } = useLocale();
  const items = usePlayQueue();
  const { navigate } = useNavigation();
  const [open, setOpen] = useState(false);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const [overIdx, setOverIdx] = useState<number | null>(null);
  // Keyboard opens land on the forward action (not Clear); pointer opens focus the panel so no ring flashes.
  const playAllRef = useRef<HTMLButtonElement>(null);
  const openedByPointer = useRef(false);

  useEffect(() => {
    if (items.length === 0 && open) setOpen(false);
  }, [items.length, open]);

  if (items.length === 0) return <QueueToast />;

  const handlePlayQueue = () => {
    const first = consumeNextQueuedItem();
    if (!first) return;
    setOpen(false);
    openQueuedItem(first, navigate);
  };

  const handlePlayItem = (item: QueueItem) => {
    removeFromQueue(item.uid);
    setOpen(false);
    openQueuedItem(item, navigate);
  };

  const handleSavePlaylist = () => {
    if (!items.length) return;
    const dateStr = formatDate(new Date(), { month: "short", day: "numeric" }, locale);
    const created = createPlaylistOf(t("library.queue.savedAsPlaylistName", { date: dateStr }), items.map(queueItemToPreview));
    if (created) {
      const countLabel = t("library.itemCount", { count: created.items.length });
      emitPlayQueueToast(t("library.queue.savedAsPlaylistTitle"), `${created.name} · ${countLabel}`);
    } else {
      emitPlayQueueToast(t("library.queue.saveFailedTitle"), t("library.queue.saveFailedDetail"));
    }
  };

  const handleClear = () => {
    clearQueue();
    setOpen(false);
  };

  const handleDragStart = (index: number) => (e: DragEvent<HTMLLIElement>) => {
    setDragIdx(index);
    setOverIdx(index);
    if (e.dataTransfer) {
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("text/plain", items[index]?.uid ?? String(index));
    }
  };

  const handleDragOver = (index: number) => (e: DragEvent<HTMLLIElement>) => {
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    if (overIdx !== index) setOverIdx(index);
  };

  const handleDrop = (index: number) => (e: DragEvent<HTMLLIElement>) => {
    e.preventDefault();
    if (dragIdx !== null && dragIdx !== index) moveQueueItem(dragIdx, index);
    setDragIdx(null);
    setOverIdx(null);
  };

  const handleDragEnd = () => {
    setDragIdx(null);
    setOverIdx(null);
  };

  const countText = t("library.itemCount", { count: items.length });

  return (
    <>
      <QueueToast />
      <Popover open={open} onOpenChange={setOpen}>
        <Tip content={t("library.queue.tip", { count: countText })} side="bottom" disabled={open}>
          <PopoverTrigger
            className="dk-queue-trigger"
            aria-label={t("library.queue.triggerAria", { count: countText })}
            data-open={open || undefined}
            onPointerDown={() => {
              openedByPointer.current = true;
            }}
            onKeyDown={() => {
              openedByPointer.current = false;
            }}
          >
            <QueueListIcon aria-hidden strokeWidth={1.75} />
            <span className="dk-queue-badge tabular" aria-hidden>{items.length}</span>
          </PopoverTrigger>
        </Tip>
        <PopoverContent
          className="dk-queue-panel"
          side="bottom"
          align="end"
          sideOffset={10}
          collisionPadding={12}
          aria-label={t("library.queue.panelAria")}
          initialFocus={() =>
            openedByPointer.current ? playAllRef.current?.closest<HTMLElement>(".dk-queue-panel") : playAllRef.current
          }
        >
          <div className="dk-queue-head">
            <div className="dk-queue-heading">
              <PopoverTitle className="dk-queue-title-main">{t("library.queue.upNext")}</PopoverTitle>
              <span className="dk-queue-count tabular">{countText}</span>
            </div>
            <button type="button" className="dk-queue-clear" onClick={handleClear}>
              {t("common.clear")}
            </button>
          </div>
          <div className="dk-queue-head-actions">
            <button type="button" ref={playAllRef} className="dk-queue-play-all" onClick={handlePlayQueue}>
              <IconPlay size={13} />
              <span>{t("library.queue.playQueue")}</span>
            </button>
            <button type="button" className="dk-queue-save" onClick={handleSavePlaylist}>
              <span>{t("library.queue.saveAsPlaylist")}</span>
            </button>
          </div>
          <ol className="dk-queue-list" aria-label={t("library.queue.listAria")}>
            {items.map((item, index) => {
              const poster = sizedArt(item.poster, "w185");
              const episodeText = queueEpisodeBadge(item);
              const sub = episodeText ?? (item.type === "series" ? t("media.series") : t("media.movie"));
              const dropPos =
                dragIdx !== null && overIdx === index && dragIdx !== index
                  ? dragIdx > index
                    ? "before"
                    : "after"
                  : undefined;
              return (
                <li
                  key={item.uid}
                  className="dk-queue-row"
                  draggable
                  data-dragging={dragIdx === index || undefined}
                  data-drop-position={dropPos}
                  onDragStart={handleDragStart(index)}
                  onDragOver={handleDragOver(index)}
                  onDrop={handleDrop(index)}
                  onDragEnd={handleDragEnd}
                >
                  <span className="dk-queue-drag" title={t("library.queue.dragToReorder")} aria-hidden>
                    <span className="dk-queue-ord tabular">{index + 1}</span>
                    <GripDots />
                  </span>
                  <span className="dk-queue-poster" aria-hidden>
                    {poster ? <img src={poster} alt="" decoding="async" draggable={false} /> : item.name.slice(0, 1).toUpperCase()}
                  </span>
                  <div className="dk-queue-info">
                    <strong className="dk-queue-item-title">{item.name}</strong>
                    <span className="dk-queue-sub">{sub}</span>
                  </div>
                  <div className="dk-queue-controls">
                    <Tip content={t("library.queue.playNow")} side="top">
                      <button
                        type="button"
                        className="dk-queue-act dk-queue-play"
                        aria-label={t("library.queue.playItemAria", { title: item.name })}
                        onClick={() => handlePlayItem(item)}
                      >
                        <IconPlay size={13} />
                      </button>
                    </Tip>
                    <Tip content={t("library.queue.moveUp")} side="top" disabled={index === 0}>
                      <button
                        type="button"
                        className="dk-queue-act"
                        aria-label={t("library.playlist.moveUpAria", { title: item.name })}
                        disabled={index === 0}
                        onClick={() => moveQueueItem(index, index - 1)}
                      >
                        <ChevronUpIcon width={15} height={15} strokeWidth={2} aria-hidden />
                      </button>
                    </Tip>
                    <Tip content={t("library.queue.moveDown")} side="top" disabled={index === items.length - 1}>
                      <button
                        type="button"
                        className="dk-queue-act"
                        aria-label={t("library.playlist.moveDownAria", { title: item.name })}
                        disabled={index === items.length - 1}
                        onClick={() => moveQueueItem(index, index + 1)}
                      >
                        <ChevronDownIcon width={15} height={15} strokeWidth={2} aria-hidden />
                      </button>
                    </Tip>
                    <Tip content={t("common.remove")} side="top">
                      <button
                        type="button"
                        className="dk-queue-act dk-queue-remove"
                        aria-label={t("library.queue.removeItemAria", { title: item.name })}
                        onClick={() => removeFromQueue(item.uid)}
                      >
                        <XMarkIcon width={15} height={15} strokeWidth={2} aria-hidden />
                      </button>
                    </Tip>
                  </div>
                </li>
              );
            })}
          </ol>
        </PopoverContent>
      </Popover>
    </>
  );
});

/** Alias for mounting the Up Next queue button + drawer in compact/tabs bar chrome. */
export const QueueButton = QueueDrawer;
