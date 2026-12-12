import { memo, Suspense, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useDeskUi } from "../desk/mode";
import { episodeCode } from "../lib/format";
import { useT, type TranslateFn } from "../lib/i18n";
import {
  canRevealDownloads, downloadFraction, pauseDownload, removeDownload, resumeDownload,
  revealDownload, startDownload, useDownload, type Download as DownloadRecord,
} from "../lib/library";
import type { MetaPreview, RankedStream, Video } from "../lib/types";
import { lazyNamed, useFormFactor } from "../lib/ui";
import { isTvMode } from "../tv/tvMode";
import { TrashLid, useConfirmDelete } from "./ConfirmDeleteButton";
import { AlertCircle, Download, Folder, iconLength, Pause, Reset, Trash } from "./icons";
import { Sheet } from "./Sheet";
import { Spinner } from "./Spinner";
import { StreamList } from "./StreamList";
import { buttonClass } from "./ui/Button";
import { MenuHeader, MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "./ui/Menu";
import { Tip } from "./ui/Tooltip";

const SourcesOverlay = lazyNamed(() => import("../phone/SourcesOverlay"), "SourcesOverlay");

type DownloadTargetKind = "movie" | "episode" | "code";

/** The download control: idle arrow, progress ring menu, or Show in Folder + two-step Delete when finished. */
export const DownloadButton = memo(function DownloadButton({
  item, video, className = buttonClass("glass", true), size = 20, labelled = false, text,
}: {
  item: MetaPreview; video?: Video; className?: string; size?: number; labelled?: boolean; text?: string;
}) {
  const t = useT();
  const videoId = video?.id ?? item.id;
  const { download: d, pending } = useDownload(videoId);
  const [choosing, setChoosing] = useState(false);
  const [everChoosing, setEverChoosing] = useState(false);
  const openChooser = useCallback(() => {
    setEverChoosing(true);
    setChoosing(true);
  }, []);
  const closeChooser = useCallback(() => setChoosing(false), []);
  const targetKind: DownloadTargetKind = video ? (labelled ? "code" : "episode") : "movie";
  const what = video
    ? (labelled ? t("library.calendar.episodeCode", { season: video.season, episode: video.episode }) : t("library.dl.episode"))
    : t("media.movie");

  // The glyph pops in when the state changes, not on first paint.
  const settled = useRef(false);
  useEffect(() => { settled.current = true; }, []);
  const state = pending?.kind === "finding" ? "starting" : (d?.state ?? (pending?.kind === "error" ? "error" : "none"));
  const glyph = (node: ReactNode) => <span key={state} className={settled.current ? "btn-glyph" : "btn-glyph-static"}>{node}</span>;

  let control: ReactNode;
  if (state === "starting") {
    control = <button className={className} data-download="starting" aria-label={t("library.dl.startingAria")} title={t("library.dl.startingTip")} disabled>{glyph(<Spinner size={size - 2} />)}</button>;
  } else if (!d) {
    const failed = pending?.kind === "error" ? pending.message : undefined;
    const tipText = failed
      ? t("library.dl.failedRetryTip", { error: failed })
      : labelled && video
        ? t("library.dl.downloadTargetWithTitle", { target: what, title: video.title })
        : text
          ? undefined
          : t("library.dl.downloadTarget", { target: what });
    const iconSize = labelled ? 18 : size;
    control = (
      <Tip content={tipText} multiline={!!failed} side="top">
        <button
          className={labelled ? buttonClass("glass", false, "download-labelled") : className}
          data-download={failed ? "failed" : "none"}
          onClick={openChooser}
          aria-label={failed ? t("library.dl.failedRetryAria", { error: failed }) : t("library.dl.downloadTarget", { target: what })}
        >
          {glyph(failed ? <AlertCircle size={iconSize} /> : <Download size={iconSize} />)}
          {labelled ? t("library.dl.downloadTarget", { target: what }) : text}
        </button>
      </Tip>
    );
  } else if (d.state === "done") {
    // A labelled pill (title pages) holds one slot, so its folder/delete actions go in a menu instead of two more pills.
    control = text != null
      ? <DownloadedMenu d={d} className={className} what={what} glyph={glyph(<DownloadGlyph d={d} size={size} />)} />
      : <DownloadedActions d={d} className={className} size={size} what={what} targetKind={targetKind} />;
  } else {
    control = (
      <DownloadMenu
        d={d} className={className} what={labelled ? what : undefined} onRetry={openChooser}
        glyph={glyph(<DownloadGlyph d={d} size={size} />)} text={text != null ? progressText(t, d) : undefined}
      />
    );
  }

  return (
    <>
      {control}
      {everChoosing && <DownloadPickerSheet open={choosing} onClose={closeChooser} item={item} video={video} videoId={videoId} />}
    </>
  );
});

/** Mounted only after the user clicks Download so idle buttons hold zero portals, Sheets, or StreamLists. */
function DownloadPickerSheet({
  open,
  onClose,
  item,
  video,
  videoId,
}: {
  open: boolean;
  onClose: () => void;
  item: MetaPreview;
  video?: Video;
  videoId: string;
}) {
  const t = useT();
  const desk = useDeskUi();
  const phone = useFormFactor().form === "phone" || desk;
  const subtitle = video ? `${episodeCode(video.season, video.episode)} · ${video.title}` : item.name;
  const onPick = useCallback(
    (s: RankedStream) => {
      onClose();
      void startDownload(item, video, s);
    },
    [item, onClose, video],
  );

  if (phone) {
    return (
      <Suspense fallback={null}>
        <SourcesOverlay open={open} onClose={onClose} title={t("library.dl.download")} subtitle={subtitle} request={{ type: item.type, metaId: item.id, videoId }} onPick={onPick} />
      </Suspense>
    );
  }
  return createPortal(
    <Sheet open={open} onClose={onClose} title={t("library.dl.download")} subtitle={subtitle}>
      <StreamList type={item.type} metaId={item.id} videoId={videoId} onPick={onPick} />
    </Sheet>,
    document.body,
  );
}

function DownloadedActions({ d, className, size, what, targetKind }: { d: DownloadRecord; className: string; size: number; what: string; targetKind: DownloadTargetKind }) {
  const t = useT();
  const { armed, props } = useConfirmDelete(() => void removeDownload(d.id), t("library.dl.deleteDownload"));
  const armedAria =
    targetKind === "movie"
      ? t("library.dl.clickAgainDeleteMovieAria")
      : targetKind === "episode"
        ? t("library.dl.clickAgainDeleteEpisodeAria")
        : t("library.dl.clickAgainDeleteTargetAria", { target: what });
  return (
    <>
      {canRevealDownloads && (
        <Tip content={t("library.dl.showInFolder")} side="top">
          <button className={`${className} download-reveal`} data-download="done" onClick={() => void revealDownload(d.id)} aria-label={t("library.dl.showDownloadedInFolderAria", { target: what })}>
            <Folder size={size} />
          </button>
        </Tip>
      )}
      <Tip content={armed ? t("library.dl.clickAgainDelete") : d.quality ? t("library.dl.deleteDownloadQuality", { quality: d.quality }) : t("library.dl.deleteDownload")} closeOnPress={false} side="top">
        <button
          className={`${className} confirm-delete`} data-download="done"
          aria-label={armed ? armedAria : t("library.dl.deleteDownloadedAria", { target: what })}
          {...props}
        >
          <TrashLid size={size} />
        </button>
      </Tip>
    </>
  );
}

/** Short pill text for a download in flight; the menu header carries the full sentence. */
function progressText(t: TranslateFn, d: DownloadRecord): string {
  if (d.state === "failed") return t("library.dl.downloadFailed");
  const fraction = downloadFraction(d);
  if (fraction != null) {
    const percent = Math.round(fraction * 100);
    return d.state === "paused" ? t("library.dl.pausedPercent", { percent }) : t("library.dl.downloadingPercent", { percent });
  }
  return d.state === "paused" ? t("library.dl.paused") : t("library.dl.downloading");
}

function DownloadedMenu({ d, className, glyph, what }: { d: DownloadRecord; className: string; glyph: ReactNode; what: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [armed, setArmed] = useState(false);
  return (
    <MenuRoot modal={false} open={open} onOpenChange={(next) => { setOpen(next); if (!next) setArmed(false); }}>
      <MenuTrigger className={className} data-download="done" aria-label={t("library.dl.downloadedTargetOptionsAria", { target: what })}>
        {glyph}
        {t("library.dl.downloaded")}
      </MenuTrigger>
      <MenuPopup side="bottom" align="center" sideOffset={8} collisionPadding={12} aria-label={t("library.dl.download")}>
        <MenuHeader title={t("library.dl.downloadedTarget", { target: what })} detail={d.quality} />
        {canRevealDownloads && <MenuItem icon={<Folder />} onClick={() => void revealDownload(d.id)}>{t("library.dl.showInFolder")}</MenuItem>}
        {canRevealDownloads && <MenuSeparator />}
        <MenuItem
          icon={<Trash />} danger closeOnClick={armed}
          onClick={() => (armed ? void removeDownload(d.id) : setArmed(true))}
        >
          {armed ? t("library.playlist.clickAgainDelete") : t("library.dl.deleteDownload")}
        </MenuItem>
      </MenuPopup>
    </MenuRoot>
  );
}

function DownloadMenu({ d, className, glyph, onRetry, what, text }: { d: DownloadRecord; className: string; glyph: ReactNode; onRetry: () => void; what?: string; text?: string }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const fraction = downloadFraction(d);
  const percent = fraction != null ? Math.round(fraction * 100) : null;
  let headerTitle: string;
  let label: string;
  if (d.state === "failed") {
    headerTitle = what ? t("library.dl.statusFailedTarget", { target: what }) : t("library.dl.statusFailed");
    label = d.error
      ? (what ? t("library.dl.statusFailedTargetReason", { target: what, error: d.error }) : t("library.dl.statusFailedReason", { error: d.error }))
      : headerTitle;
  } else if (d.state === "paused") {
    label = percent != null
      ? (what ? t("library.dl.statusPausedTargetPercent", { target: what, percent }) : t("library.dl.statusPausedPercent", { percent }))
      : (what ? t("library.dl.statusPausedTarget", { target: what }) : t("library.dl.statusPaused"));
    headerTitle = label;
  } else {
    label = percent != null
      ? (what ? t("library.dl.statusDownloadingTargetPercent", { target: what, percent }) : t("library.dl.statusDownloadingPercent", { percent }))
      : (what ? t("library.dl.statusDownloadingTarget", { target: what }) : t("library.dl.statusDownloading"));
    headerTitle = label;
  }

  return (
    <MenuRoot modal={false} open={open} onOpenChange={setOpen}>
      <Tip content={label} multiline={d.state === "failed"} side="top" disabled={open}>
        <MenuTrigger
          className={className} data-download={d.state} aria-label={label}
          onKeyDown={(e) => { if (isTvMode() && (e.key === "ArrowDown" || e.key === "ArrowUp")) e.preventBaseUIHandler(); }}
        >
          {glyph}
          {text}
        </MenuTrigger>
      </Tip>
      <MenuPopup side="bottom" align="center" sideOffset={8} collisionPadding={12} aria-label={t("library.dl.download")}>
        <MenuHeader title={headerTitle} detail={d.state === "failed" && d.error ? <span className="menu-error">{d.error}</span> : d.quality} />
        {d.state === "downloading" && <MenuItem icon={<Pause fill="currentColor" />} onClick={() => void pauseDownload(d.id)}>{t("library.dl.pauseDownload")}</MenuItem>}
        {d.state === "paused" && <MenuItem icon={<Download />} onClick={() => void resumeDownload(d.id)}>{t("library.dl.resumeDownload")}</MenuItem>}
        {d.state === "failed" && (
          <>
            <MenuItem icon={<Download />} onClick={() => void resumeDownload(d.id)}>{t("library.dl.tryAgain")}</MenuItem>
            <MenuItem icon={<Reset />} onClick={onRetry}>{t("library.dl.chooseAnotherSource")}</MenuItem>
          </>
        )}
        {canRevealDownloads && d.received > 0 && <MenuItem icon={<Folder />} onClick={() => void revealDownload(d.id)}>{t("library.dl.showInFolder")}</MenuItem>}
        <MenuSeparator />
        <MenuItem icon={<Trash />} onClick={() => void removeDownload(d.id)}>{d.state === "failed" ? t("library.dl.removeFailed") : t("library.dl.cancelDownload")}</MenuItem>
      </MenuPopup>
    </MenuRoot>
  );
}

/** Ring and centre mark for a download's state; shared with the Library's rows. */
export function DownloadGlyph({ d, size = 20 }: { d: DownloadRecord; size?: number }) {
  const len = iconLength(size);
  if (d.state === "done") {
    return (
      <svg className="download-done" width={len} height={len} viewBox="0 0 24 24" aria-hidden>
        <circle cx="12" cy="12" r="10" fill="currentColor" />
        <path d="m7.75 12.25 2.75 2.75 5.75-6" fill="none" stroke="var(--bg)" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
      </svg>
    );
  }
  if (d.state === "failed") return <AlertCircle size={size} />;
  const fraction = downloadFraction(d) ?? 0;
  const r = 9;
  const c = 2 * Math.PI * r;
  return (
    <svg className="download-ring" data-state={d.state} width={len} height={len} viewBox="0 0 24 24" aria-hidden>
      <circle cx="12" cy="12" r={r} fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
      <circle className="download-ring-fill" cx="12" cy="12" r={r} fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeDasharray={c} strokeDashoffset={c * (1 - fraction)} transform="rotate(-90 12 12)" />
      {d.state === "paused"
        ? <path d="M12 8v7m0 0-2.75-2.75M12 15l2.75-2.75" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" />
        : <rect x="9.25" y="9.25" width="5.5" height="5.5" rx="1" fill="currentColor" />}
    </svg>
  );
}
