import {
  batchFraction,
  batchKey,
  cancelBatch,
  downloadBatch,
  downloadFraction,
  pauseBatch,
  removeDownloads,
  resumeBatch,
  useBatch,
  useDownloads,
} from "../lib/library";
import type { MetaPreview, Video } from "../lib/types";
import { useFormFactor } from "../lib/ui";
import { Close, Download, DownloadAll, Pause, Play } from "./icons";
import { Button, IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

/**
 * Download a whole season (an anime season tab's episodes, #352), or a whole show, as one batch (#24; lib/library/batchDownloads.ts):
 * one button to start, then the batch's progress with Pause / Resume and Cancel. On a phone the start is a glyph beside
 * the season picker (a stack, set apart from one episode's Download), its words in its label.
 */
export function BatchDownload(props: BatchProps) {
  const d = useBatchDownload(props);
  const phone = useFormFactor().form === "phone";
  if (d.running) return <BatchProgress download={d} />;
  if (phone)
    return (
      <Tip content={d.title} multiline side="top" disabled={d.disabled}>
        <IconButton variant="glass" className="batch-download-start" disabled={d.disabled} onClick={d.start} label={d.label}>
          <DownloadAll size={20} />
        </IconButton>
      </Tip>
    );
  return (
    <Tip content={d.title} multiline side="top" disabled={d.disabled}>
      <Button variant="glass" size={d.what === "Show" ? undefined : "sm"} className="batch-download-start" disabled={d.disabled} onClick={d.start}>
        <Download size={16} />
        {d.label}
      </Button>
    </Tip>
  );
}

type BatchProps = { item: MetaPreview; videos: Video[]; season?: number; part?: number };
export type BatchDownloadState = ReturnType<typeof useBatchDownload>;

/** A season's (or show's) batch: whether it's under way, and the words and action to start it. */
export function useBatchDownload({ item, videos, season, part }: BatchProps) {
  // An anime season tab (#352) is a season of its own, though its episodes may share a season number with another tab's.
  const key = batchKey(item.id, part === undefined ? season : `anilist-${part}`);
  const batch = useBatch(key);
  const { data: downloads } = useDownloads();
  const what = season === undefined && part === undefined ? "Show" : "Season";
  const byId = new Map((downloads ?? []).map((d) => [d.id, d]));
  const have = videos.filter((v) => byId.get(v.id)?.state === "done").length;
  const activeIds = videos
    .filter((v) => {
      const s = byId.get(v.id)?.state;
      return s === "downloading" || s === "paused";
    })
    .map((v) => v.id);
  const failedRecords = videos.map((v) => byId.get(v.id)).filter((d) => d?.state === "failed");
  const all = videos.length > 0 && have === videos.length;
  const running = !!batch && (batch.state === "running" || batch.state === "paused");
  const active = running || activeIds.length > 0;
  const failed = batch?.state === "finished" && batch.failed > 0 ? batch.failed : !active ? failedRecords.length : 0;
  const lastError = batch?.lastError ?? failedRecords.find((d) => d?.error)?.error;

  const fraction = running && batch
    ? batchFraction(batch)
    : videos.length > 0
      ? Math.min(
          1,
          (have +
            activeIds.reduce((sum, id) => {
              const d = byId.get(id);
              return sum + (d ? (downloadFraction(d) ?? 0) : 0);
            }, 0)) /
            videos.length,
        )
      : 0;
  const percent = Math.round(fraction * 100);

  const label = active
    ? `Stop (${have}/${videos.length})`
    : all
      ? `${what} Downloaded`
      : failed
        ? `Retry ${what} (${failed} failed)`
        : `Download ${what}`;
  const title = active
    ? `Stop all active downloads in this ${what.toLowerCase()} (finished episodes stay)`
    : failed
      ? `${failed} ${failed === 1 ? "episode" : "episodes"} failed${lastError ? `: ${lastError}` : ""}. Click to try again.`
      : all
        ? `Every episode of this ${what.toLowerCase()} is downloaded`
        : `Download every episode of this ${what.toLowerCase()}${have ? ` (${have} already here)` : ""}`;

  const stop = () => {
    cancelBatch(key);
    if (activeIds.length > 0) void removeDownloads(activeIds);
  };

  return {
    key,
    batch,
    what,
    label,
    title,
    running,
    active,
    all,
    have,
    total: videos.length,
    failed,
    lastError,
    fraction,
    percent,
    disabled: all || !videos.length,
    start: () => void downloadBatch(key, item, videos),
    stop,
    toggle: () => (active ? stop() : void downloadBatch(key, item, videos)),
  };
}

/** A batch under way: its progress, with Pause / Resume and Cancel. Nothing when none is. */
export function BatchProgress({ download: { batch, key, what, running } }: { download: BatchDownloadState }) {
  if (!running || !batch) return null;
  const percent = Math.round(batchFraction(batch) * 100);
  const status =
    batch.state === "paused"
      ? `Paused · ${batch.done} of ${batch.total}`
      : `Downloading ${Math.min(batch.done + batch.failed + 1, batch.total)} of ${batch.total} · ${percent}%`;
  return (
    <div className="batch-download" data-state={batch.state} role="group" aria-label={`${what} download`}>
      <span className="batch-download-status t-caption" aria-live="polite">
        {status}
      </span>
      <span className="batch-download-bar" aria-hidden>
        <span style={{ transform: `scaleX(${percent / 100})` }} />
      </span>
      {batch.state === "paused" ? (
        <Tip content="Resume" side="top">
          <IconButton variant="glass" label={`Resume ${what} Download`} onClick={() => resumeBatch(key)}>
            <Play size={16} fill="currentColor" />
          </IconButton>
        </Tip>
      ) : (
        <Tip content="Pause" side="top">
          <IconButton variant="glass" label={`Pause ${what} Download`} onClick={() => pauseBatch(key)}>
            <Pause size={16} />
          </IconButton>
        </Tip>
      )}
      <Tip content="Cancel: the episode coming down is removed, finished ones stay" multiline side="top">
        <IconButton variant="glass" label={`Cancel ${what} Download`} onClick={() => cancelBatch(key)}>
          <Close size={16} />
        </IconButton>
      </Tip>
    </div>
  );
}
