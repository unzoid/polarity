import { Dropdown } from "../Dropdown";
import { Button } from "../ui/Button";
import { useFolderAction } from "../shared/downloads";
import {
  autoKey,
  folderChoice,
  pickDownloadFolder,
  setDownloadFolder,
  useAutoDownloads,
  useBatch,
  useDownloadVolumes,
  type AutoRun,
  type DownloadsStorage,
} from "../../lib/library";
import { episodeCode } from "../../lib/format";

export function DownloadFolder({ storage }: { storage: DownloadsStorage | undefined }) {
  const choice = folderChoice();
  const { busy, error, run } = useFolderAction();
  const volumes = useDownloadVolumes(choice === "volumes").data ?? [];
  if (!storage || choice === "none") return null;

  if (choice === "volumes") {
    if (!volumes.length) return null;
    return (
      <div className="downloads-folder-row">
        <span className="t-caption faint">Save new downloads to</span>
        <Dropdown
          label="Download location"
          value={storage.custom ? storage.dir : ""}
          options={[{ value: "", label: "Internal storage" }, ...volumes.map((v) => ({ value: v.path, label: v.label }))]}
          onChange={(dir) => run(() => setDownloadFolder(dir || null))}
        />
        {error && <p className="t-caption download-row-error">{error}</p>}
      </div>
    );
  }

  return (
    <div className="downloads-folder-row">
      <p className="t-caption faint downloads-folder" title={storage.dir}>
        Saved in {storage.dir}
      </p>
      <Button size="sm" disabled={busy} onClick={() => run(pickDownloadFolder)}>
        Change…
      </Button>
      {storage.custom && (
        <Button size="sm" disabled={busy} onClick={() => run(() => setDownloadFolder(null))}>
          Use Default
        </Button>
      )}
      {error && <p className="t-caption download-row-error">{error}</p>}
    </div>
  );
}

export function AutoDownloadsNote() {
  const { runs } = useAutoDownloads();
  if (!runs.length) return null;
  return (
    <ul className="downloads-auto" aria-label="Keeping the next episodes downloaded">
      {runs.map((r) => (
        <AutoRunLine key={r.showId} run={r} />
      ))}
    </ul>
  );
}

function AutoRunLine({ run }: { run: AutoRun }) {
  const batch = useBatch(autoKey(run.showId));
  const codes = run.videos.map((v) => episodeCode(v.season, v.episode)).join(", ");
  return (
    <li className="t-caption faint">
      {[`Keeping ${run.name} downloaded: ${codes}`, batch?.held?.reason].filter(Boolean).join(" · ")}
    </li>
  );
}
