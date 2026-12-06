import { memo, Suspense, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useDeskUi } from "../desk/mode";
import { episodeCode } from "../lib/format";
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

/** The download control: idle arrow, progress ring menu, or Show in Folder + two-step Delete when finished. */
export const DownloadButton = memo(function DownloadButton({
  item, video, className = buttonClass("glass", true), size = 20, labelled = false, text,
}: {
  item: MetaPreview; video?: Video; className?: string; size?: number; labelled?: boolean; text?: string;
}) {
  const videoId = video?.id ?? item.id;
  const { download: d, pending } = useDownload(videoId);
  const [choosing, setChoosing] = useState(false);
  const [everChoosing, setEverChoosing] = useState(false);
  const openChooser = useCallback(() => {
    setEverChoosing(true);
    setChoosing(true);
  }, []);
  const closeChooser = useCallback(() => setChoosing(false), []);
  const what = video ? (labelled ? `S${video.season} E${video.episode}` : "Episode") : "Movie";

  // The glyph pops in when the state changes, not on first paint.
  const settled = useRef(false);
  useEffect(() => { settled.current = true; }, []);
  const state = pending?.kind === "finding" ? "starting" : (d?.state ?? (pending?.kind === "error" ? "error" : "none"));
  const glyph = (node: ReactNode) => <span key={state} className={settled.current ? "btn-glyph" : "btn-glyph-static"}>{node}</span>;

  let control: ReactNode;
  if (state === "starting") {
    control = <button className={className} data-download="starting" aria-label="Starting download" title="Starting download…" disabled>{glyph(<Spinner size={size - 2} />)}</button>;
  } else if (!d) {
    const failed = pending?.kind === "error" ? pending.message : undefined;
    const tipText = failed ? `${failed} Click to choose another source.` : labelled && video ? `Download ${what} · ${video.title}` : text ? undefined : `Download ${what}`;
    const iconSize = labelled ? 18 : size;
    control = (
      <Tip content={tipText} multiline={!!failed} side="top">
        <button
          className={labelled ? buttonClass("glass", false, "download-labelled") : className}
          data-download={failed ? "failed" : "none"}
          onClick={openChooser}
          aria-label={failed ? `Download failed: ${failed}. Choose another source` : `Download ${what}`}
        >
          {glyph(failed ? <AlertCircle size={iconSize} /> : <Download size={iconSize} />)}
          {labelled ? `Download ${what}` : text}
        </button>
      </Tip>
    );
  } else if (d.state === "done") {
    // A labelled pill (title pages) holds one slot, so its folder/delete actions go in a menu instead of two more pills.
    control = text != null
      ? <DownloadedMenu d={d} className={className} what={what} glyph={glyph(<DownloadGlyph d={d} size={size} />)} />
      : <DownloadedActions d={d} className={className} size={size} what={what} />;
  } else {
    control = (
      <DownloadMenu
        d={d} className={className} what={labelled ? what : undefined} onRetry={openChooser}
        glyph={glyph(<DownloadGlyph d={d} size={size} />)} text={text != null ? progressText(d) : undefined}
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
        <SourcesOverlay open={open} onClose={onClose} title="Download" subtitle={subtitle} request={{ type: item.type, videoId }} onPick={onPick} />
      </Suspense>
    );
  }
  return createPortal(
    <Sheet open={open} onClose={onClose} title="Download" subtitle={subtitle}>
      <StreamList type={item.type} videoId={videoId} onPick={onPick} />
    </Sheet>,
    document.body,
  );
}

function DownloadedActions({ d, className, size, what }: { d: DownloadRecord; className: string; size: number; what: string }) {
  const { armed, props } = useConfirmDelete(() => void removeDownload(d.id), "Delete Download");
  return (
    <>
      {canRevealDownloads && (
        <Tip content="Show in Folder" side="top">
          <button className={`${className} download-reveal`} data-download="done" onClick={() => void revealDownload(d.id)} aria-label={`Show Downloaded ${what} in Folder`}>
            <Folder size={size} />
          </button>
        </Tip>
      )}
      <Tip content={armed ? "Click again to delete" : `Delete Download${d.quality ? ` (${d.quality})` : ""}`} closeOnPress={false} side="top">
        <button
          className={`${className} confirm-delete`} data-download="done"
          aria-label={armed ? `Click again to delete the downloaded ${/^S\d/.test(what) ? what : what.toLowerCase()}` : `Delete Downloaded ${what}`}
          {...props}
        >
          <TrashLid size={size} />
        </button>
      </Tip>
    </>
  );
}

/** Short pill text for a download in flight; the menu header carries the full sentence. */
function progressText(d: DownloadRecord): string {
  if (d.state === "failed") return "Download Failed";
  const fraction = downloadFraction(d);
  const pct = fraction != null ? ` ${Math.round(fraction * 100)}%` : "";
  return d.state === "paused" ? `Paused${pct}` : `Downloading${pct}`;
}

function DownloadedMenu({ d, className, glyph, what }: { d: DownloadRecord; className: string; glyph: ReactNode; what: string }) {
  const [open, setOpen] = useState(false);
  const [armed, setArmed] = useState(false);
  return (
    <MenuRoot modal={false} open={open} onOpenChange={(next) => { setOpen(next); if (!next) setArmed(false); }}>
      <MenuTrigger className={className} data-download="done" aria-label={`Downloaded ${what}. Download options`}>
        {glyph}
        Downloaded
      </MenuTrigger>
      <MenuPopup side="bottom" align="center" sideOffset={8} collisionPadding={12} aria-label="Download">
        <MenuHeader title={`Downloaded ${what}`} detail={d.quality} />
        {canRevealDownloads && <MenuItem icon={<Folder />} onClick={() => void revealDownload(d.id)}>Show in Folder</MenuItem>}
        {canRevealDownloads && <MenuSeparator />}
        <MenuItem
          icon={<Trash />} danger closeOnClick={armed}
          onClick={() => (armed ? void removeDownload(d.id) : setArmed(true))}
        >
          {armed ? "Click Again to Delete" : "Delete Download"}
        </MenuItem>
      </MenuPopup>
    </MenuRoot>
  );
}

function DownloadMenu({ d, className, glyph, onRetry, what, text }: { d: DownloadRecord; className: string; glyph: ReactNode; onRetry: () => void; what?: string; text?: string }) {
  const [open, setOpen] = useState(false);
  const fraction = downloadFraction(d);
  const of = what ? ` ${what}` : "";
  const pct = fraction != null ? `, ${Math.round(fraction * 100)}%` : "";
  const label = d.state === "failed" ? `Download${of} failed${d.error ? `: ${d.error}` : ""}` : d.state === "paused" ? `Download${of} paused${pct}` : `Downloading${of}${pct}`;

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
      <MenuPopup side="bottom" align="center" sideOffset={8} collisionPadding={12} aria-label="Download">
        <MenuHeader title={label.split(":")[0]} detail={d.state === "failed" && d.error ? <span className="menu-error">{d.error}</span> : d.quality} />
        {d.state === "downloading" && <MenuItem icon={<Pause fill="currentColor" />} onClick={() => void pauseDownload(d.id)}>Pause Download</MenuItem>}
        {d.state === "paused" && <MenuItem icon={<Download />} onClick={() => void resumeDownload(d.id)}>Resume Download</MenuItem>}
        {d.state === "failed" && (
          <>
            <MenuItem icon={<Download />} onClick={() => void resumeDownload(d.id)}>Try Again</MenuItem>
            <MenuItem icon={<Reset />} onClick={onRetry}>Choose Another Source</MenuItem>
          </>
        )}
        {canRevealDownloads && d.received > 0 && <MenuItem icon={<Folder />} onClick={() => void revealDownload(d.id)}>Show in Folder</MenuItem>}
        <MenuSeparator />
        <MenuItem icon={<Trash />} onClick={() => void removeDownload(d.id)}>{d.state === "failed" ? "Remove Failed Download" : "Cancel Download"}</MenuItem>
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
