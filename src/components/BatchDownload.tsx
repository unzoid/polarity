import { useT } from "../lib/i18n";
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

/** Download a whole season or show as one batch: start button, then progress with Pause / Resume and Cancel. */
export function BatchDownload(props: BatchProps) {
  const d = useBatchDownload(props);
  const phone = useFormFactor().form === "phone";
  if (d.running) return <BatchProgress download={d} />;
  return (
    <Tip content={d.title} multiline side="top" disabled={d.disabled}>
      {phone ? (
        <IconButton variant="glass" className="batch-download-start" disabled={d.disabled} onClick={d.toggle} label={d.label}>
          <DownloadAll size={20} />
        </IconButton>
      ) : (
        <Button variant="glass" size={d.what === "Show" ? undefined : "sm"} className="batch-download-start" disabled={d.disabled} onClick={d.toggle}>
          <Download size={16} />
          {d.label}
        </Button>
      )}
    </Tip>
  );
}

type BatchProps = { item: MetaPreview; videos: Video[]; season?: number; part?: number };
export type BatchDownloadState = ReturnType<typeof useBatchDownload>;

/** A season's (or show's) batch: whether it's under way, and the words and action to start it. */
export function useBatchDownload({ item, videos, season, part }: BatchProps) {
  const t = useT();
  const key = batchKey(item.id, part === undefined ? season : `anilist-${part}`);
  const batch = useBatch(key);
  const { data: downloads } = useDownloads();
  const isShow = season === undefined && part === undefined;
  const what = isShow ? "Show" : "Season";
  const byId = new Map((downloads ?? []).map((d) => [d.id, d]));
  const have = videos.filter((v) => byId.get(v.id)?.state === "done").length;
  const activeIds = videos.filter((v) => ["downloading", "paused"].includes(byId.get(v.id)?.state ?? "")).map((v) => v.id);
  const failedRecords = videos.map((v) => byId.get(v.id)).filter((d) => d?.state === "failed");
  const all = videos.length > 0 && have === videos.length;
  const running = !!batch && (batch.state === "running" || batch.state === "paused");
  const active = running || activeIds.length > 0;
  const failed = batch?.state === "finished" && batch.failed > 0 ? batch.failed : !active ? failedRecords.length : 0;
  const lastError = batch?.lastError ?? failedRecords.find((d) => d?.error)?.error;

  const activeSum = activeIds.reduce((sum, id) => sum + (downloadFraction(byId.get(id)!) ?? 0), 0);
  const fraction = running && batch ? batchFraction(batch) : videos.length > 0 ? Math.min(1, (have + activeSum) / videos.length) : 0;
  const percent = Math.round(fraction * 100);

  const label = active
    ? t("library.dl.batch.stopCount", { have, total: videos.length })
    : all
      ? (isShow ? t("library.dl.batch.showDownloaded") : t("library.dl.batch.seasonDownloaded"))
      : failed
        ? (isShow ? t("library.dl.batch.retryShow", { count: failed }) : t("library.dl.batch.retrySeason", { count: failed }))
        : (isShow ? t("library.dl.batch.downloadShow") : t("library.dl.batch.downloadSeason"));
  const title = active
    ? (isShow ? t("library.dl.batch.stopShowTip") : t("library.dl.batch.stopSeasonTip"))
    : failed
      ? (lastError
        ? t("library.dl.batch.failedReasonTip", { count: failed, error: lastError })
        : t("library.dl.batch.failedTip", { count: failed }))
      : all
        ? (isShow ? t("library.dl.batch.allShowTip") : t("library.dl.batch.allSeasonTip"))
        : have
          ? (isShow ? t("library.dl.batch.startShowHaveTip", { have }) : t("library.dl.batch.startSeasonHaveTip", { have }))
          : (isShow ? t("library.dl.batch.startShowTip") : t("library.dl.batch.startSeasonTip"));

  const stop = () => {
    cancelBatch(key);
    if (activeIds.length > 0) void removeDownloads(activeIds);
  };
  const start = () => void downloadBatch(key, item, videos);

  return { key, batch, what, label, title, running, active, all, have, total: videos.length, failed, lastError, fraction, percent, disabled: !active && (all || !videos.length), start, stop, toggle: () => (active ? stop() : start()) };
}

/** A batch under way: its progress, with Pause / Resume and Cancel. Nothing when none is. */
export function BatchProgress({ download: { batch, key, what, running } }: { download: BatchDownloadState }) {
  const t = useT();
  if (!running || !batch) return null;
  const isShow = what === "Show";
  const percent = Math.round(batchFraction(batch) * 100);
  const paused = batch.state === "paused";
  const status = paused
    ? t("library.dl.batch.pausedStatus", { done: batch.done, total: batch.total })
    : t("library.dl.batch.downloadingStatus", { current: Math.min(batch.done + batch.failed + 1, batch.total), total: batch.total, percent });
  return (
    <div className="batch-download" data-state={batch.state} role="group" aria-label={isShow ? t("library.dl.batch.showAria") : t("library.dl.batch.seasonAria")}>
      <span className="batch-download-status t-caption" aria-live="polite">
        {status}
      </span>
      <span className="batch-download-bar" aria-hidden>
        <span style={{ transform: `scaleX(${percent / 100})` }} />
      </span>
      <Tip content={paused ? t("detail.resume") : t("player.pause")} side="top">
        <IconButton
          variant="glass"
          label={
            paused
              ? (isShow ? t("library.dl.batch.resumeShowAria") : t("library.dl.batch.resumeSeasonAria"))
              : (isShow ? t("library.dl.batch.pauseShowAria") : t("library.dl.batch.pauseSeasonAria"))
          }
          onClick={() => (paused ? resumeBatch(key) : pauseBatch(key))}
        >
          {paused ? <Play size={16} fill="currentColor" /> : <Pause size={16} />}
        </IconButton>
      </Tip>
      <Tip content={t("library.dl.batch.cancelTip")} multiline side="top">
        <IconButton variant="glass" label={isShow ? t("library.dl.batch.cancelShowAria") : t("library.dl.batch.cancelSeasonAria")} onClick={() => cancelBatch(key)}>
          <Close size={16} />
        </IconButton>
      </Tip>
    </div>
  );
}
