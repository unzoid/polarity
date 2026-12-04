import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { describeImport, exportablePlaylists, importPlaylists, importPolarityExport, readPolarityExport, usePlaylists } from "../../lib/library";
import { isDesktop } from "../../lib/platform";
import { HiddenFileInput, invalidateLibrary } from "../shared/settingsImports";
import { ActionRow, Card, RowText } from "./rows";

export function PolarityExport() {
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
      try { const name = await api.exportLibrary(format, exportablePlaylists(playlists)); if (name) setDone(`Saved ${name}.`); }
      catch (e) { setError(`Export failed: ${errorMessage(e)}`); }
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
    <Card title="Export library and history">
      {isDesktop && (
        <>
          <ActionRow setting="polarityExport" title="Polarity export" caption="JSON" label="Export…" disabled={busy != null} pending={busy === "json"} pendingLabel="Exporting…" onClick={() => void exportAs("json")} />
          <ActionRow title="Watch history as CSV" label="Export…" disabled={busy != null} pending={busy === "csv"} pendingLabel="Exporting…" onClick={() => void exportAs("csv")} />
        </>
      )}
      <ActionRow setting="polarityImport" title="Import a Polarity export" label="Choose File…" disabled={busy != null} pending={busy === "import"} pendingLabel="Importing…" onClick={() => file.current?.click()} />
      <HiddenFileInput inputRef={file} accept=".json,application/json" ariaLabel="Polarity export file" onFiles={importFile} />
      {error && <p className="settings-error settings-card-pad">{error}</p>}
      {done && <div className="settings-row" role="status"><RowText title="Done" caption={done} /></div>}
    </Card>
  );
}
