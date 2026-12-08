import { Dropdown } from "../Dropdown";
import { Button } from "../ui/Button";
import { useFolderAction } from "../shared/downloads";
import { useT } from "../../lib/i18n";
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
  const t = useT();
  const choice = folderChoice();
  const { busy, error, run } = useFolderAction();
  const volumes = useDownloadVolumes(choice === "volumes").data ?? [];
  if (!storage || choice === "none") return null;

  if (choice === "volumes") {
    if (!volumes.length) return null;
    return (
      <div className="downloads-folder-row">
        <span className="t-caption faint">{t("library.dl.folderSaveTo")}</span>
        <Dropdown
          label={t("library.dl.folderLocationAria")}
          value={storage.custom ? storage.dir : ""}
          options={[{ value: "", label: t("library.dl.folderInternal") }, ...volumes.map((v) => ({ value: v.path, label: v.label }))]}
          onChange={(dir) => run(() => setDownloadFolder(dir || null))}
        />
        {error && <p className="t-caption download-row-error">{error}</p>}
      </div>
    );
  }

  return (
    <div className="downloads-folder-row">
      <p className="t-caption faint downloads-folder" title={storage.dir}>
        {t("library.dl.folderSavedIn", { dir: storage.dir })}
      </p>
      <Button size="sm" disabled={busy} onClick={() => run(pickDownloadFolder)}>
        {t("library.dl.folderChange")}
      </Button>
      {storage.custom && (
        <Button size="sm" disabled={busy} onClick={() => run(() => setDownloadFolder(null))}>
          {t("library.dl.folderUseDefault")}
        </Button>
      )}
      {error && <p className="t-caption download-row-error">{error}</p>}
    </div>
  );
}

export function AutoDownloadsNote() {
  const t = useT();
  const { runs } = useAutoDownloads();
  if (!runs.length) return null;
  return (
    <ul className="downloads-auto" aria-label={t("library.dl.autoAria")}>
      {runs.map((r) => (
        <AutoRunLine key={r.showId} run={r} />
      ))}
    </ul>
  );
}

function AutoRunLine({ run }: { run: AutoRun }) {
  const t = useT();
  const batch = useBatch(autoKey(run.showId));
  const codes = run.videos.map((v) => episodeCode(v.season, v.episode)).join(", ");
  return (
    <li className="t-caption faint">
      {[t("library.dl.autoLine", { name: run.name, codes }), batch?.held?.reason].filter(Boolean).join(" · ")}
    </li>
  );
}
