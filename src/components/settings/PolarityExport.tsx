import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { describeImport, exportablePlaylists, importPlaylists, importPolarityExport, readPolarityExport, usePlaylists } from "../../lib/library";
import { isDesktop } from "../../lib/platform";
import { HiddenFileInput, invalidateLibrary } from "../shared/settingsImports";
import { ActionRow, Card, RowText } from "./rows";

export function PolarityExport() {
  const t = useT();
  const qc = useQueryClient();
  const playlists = usePlaylists();
  const file = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState<"json" | "csv" | "import" | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const runTask = async (what: "json" | "csv" | "import", fn: () => Promise<void>) => {
    setBusy(what); setDone(null); setError(null);
    try { await fn(); } finally { setBusy(null); }
  };

  const exportAs = (format: "json" | "csv") =>
    runTask(format, async () => {
      try { const name = await api.exportLibrary(format, exportablePlaylists(playlists)); if (name) setDone(t("settings.import.polarity.savedFile", { name })); }
      catch (e) { setError(t("settings.import.exportFailed", { error: errorMessage(e) })); }
    });

  const importFile = (list: FileList | null) => {
    const picked = list?.[0];
    if (!picked) return;
    void runTask("import", async () => {
      try {
        const doc = readPolarityExport(await picked.text());
        const added = await importPolarityExport(doc, { importAnimeLinks: api.importAnimeLinks, importLibrary: api.importLibrary, importPlaylists });
        invalidateLibrary(qc);
        setDone(`${picked.name}: ${describeImport(added, doc.unreadable)}`);
      } catch (e) { setError(`${picked.name}: ${errorMessage(e)}`); }
    });
  };

  return (
    <Card title={t("settings.import.polarity.exportTitle")}>
      {isDesktop && (
        <>
          <ActionRow data-setting="polarityExport" title={t("settings.import.polarity.jsonTitle")} caption="JSON" label={t("settings.import.exportBtn")} disabled={busy != null} pending={busy === "json"} pendingLabel={t("settings.import.exporting")} onClick={() => void exportAs("json")} />
          <ActionRow title={t("settings.import.polarity.csvTitle")} label={t("settings.import.exportBtn")} disabled={busy != null} pending={busy === "csv"} pendingLabel={t("settings.import.exporting")} onClick={() => void exportAs("csv")} />
        </>
      )}
      <ActionRow data-setting="polarityImport" title={t("settings.import.polarity.importTitle")} label={t("settings.import.chooseFile")} disabled={busy != null} pending={busy === "import"} pendingLabel={t("settings.import.importing")} onClick={() => file.current?.click()} />
      <HiddenFileInput inputRef={file} accept=".json,application/json" ariaLabel={t("settings.import.polarity.fileAria")} onFiles={importFile} />
      {error && <p className="settings-error settings-card-pad">{error}</p>}
      {done && <div className="settings-row" role="status"><RowText title={t("common.done")} caption={done} /></div>}
    </Card>
  );
}
