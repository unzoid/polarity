import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { freshPlaylistName, usePlaylists } from "../../lib/library";
import type { MetaPreview } from "../../lib/types";
import { Check, Plus } from "../icons";
import { FamilyTray } from "../settings/FamilyTray";
import { useLibraryToggle } from "../title/LibraryButton";
import { usePlaylistChecklist } from "../title/PlaylistChecklist";
import { PlaylistNameForm } from "./NewPlaylistTray";

export function PlaylistTray({ item, open, onClose }: { item: MetaPreview; open: boolean; onClose: () => void }) {
  const t = useT();
  const list = usePlaylistChecklist(item);
  const library = useLibraryToggle(item);
  const playlists = usePlaylists();
  const [step, setStep] = useState<"list" | "new">("list");
  const [name, setName] = useState("");
  const fallback = freshPlaylistName(playlists.map((p) => p.name));
  const naming = step === "new";

  useEffect(() => {
    if (!open) return;
    setStep("list");
    setName("");
  }, [open]);

  const create = () => {
    list.create(name.trim() || undefined);
    setName("");
    setStep("list");
  };

  return (
    <FamilyTray
      open={open}
      onClose={onClose}
      title={naming ? t("library.playlist.newTitle") : t("library.playlist.addToList")}
      stepKey={naming ? "new" : "list"}
      direction={naming ? "forward" : "back"}
      onBack={naming ? () => setStep("list") : undefined}
    >
      {naming ? (
        <PlaylistNameForm value={name} placeholder={fallback} onChange={setName} onSubmit={create} />
      ) : (
        <>
          <div className="ft-picker-list ft-picker-multi" role="group" aria-label={t("library.playlist.listsAria")}>
            <button
              type="button"
              role="checkbox"
              aria-checked={!!library.inLibrary}
              className={`ft-picker-opt ft-picker-library${library.inLibrary ? " is-selected" : ""}`}
              onClick={library.toggle}
            >
              <span className="ft-picker-label">{t("library.myList")}</span>
              <span className="ft-picker-check" aria-hidden><Check size={13} strokeWidth={3.2} /></span>
            </button>
            {list.rows.map((row) => (
              <button
                key={row.id}
                type="button"
                role="checkbox"
                aria-checked={row.has}
                className={`ft-picker-opt${row.has ? " is-selected" : ""}`}
                onClick={() => list.toggle(row)}
              >
                <span className="ft-picker-label">{row.name}</span>
                <span className="ft-picker-meta tabular">{row.count}</span>
                <span className="ft-picker-check" aria-hidden><Check size={13} strokeWidth={3.2} /></span>
              </button>
            ))}
            {!list.full && (
              <button type="button" className="ft-picker-opt ft-picker-new" onClick={() => setStep("new")}>
                <span className="ft-picker-label">{t("library.playlist.newTitle")}</span>
                <Plus size={18} />
              </button>
            )}
          </div>
          <div className="ft-actions ft-picker-foot">
            <button type="button" className="ft-pill ft-pill-cta" onClick={onClose}>{t("common.done")}</button>
          </div>
        </>
      )}
    </FamilyTray>
  );
}
