import { useState } from "react";
import { useT } from "../../lib/i18n";
import { createPlaylist, freshPlaylistName, MAX_PLAYLISTS, usePlaylists, type Playlist } from "../../lib/library";
import { FamilyTray } from "../settings/FamilyTray";

export function PlaylistNameForm({ value, placeholder, error, onChange, onSubmit }: { value: string; placeholder: string; error?: string | null; onChange: (v: string) => void; onSubmit: () => void }) {
  const t = useT();
  return (
    <form className="ft-input-form" onSubmit={(e) => (e.preventDefault(), onSubmit())}>
      <input
        className="text-field"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={t("library.playlist.nameAria")}
        maxLength={60}
        autoComplete="off"
        enterKeyHint="done"
        autoFocus
      />
      {error && <p className="ft-desc-error" role="alert">{error}</p>}
      <div className="ft-actions">
        <button type="submit" className="ft-pill ft-pill-cta">{t("library.playlist.create")}</button>
      </div>
    </form>
  );
}

export function NewPlaylistTray({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: (playlist: Playlist) => void }) {
  const t = useT();
  const playlists = usePlaylists();
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const fallback = freshPlaylistName(playlists.map((p) => p.name));

  const close = () => {
    setName("");
    setError(null);
    onClose();
  };
  const create = () => {
    const made = createPlaylist(name.trim() || fallback);
    if (!made) return setError(t("library.playlist.limitError", { count: MAX_PLAYLISTS }));
    close();
    onCreated(made);
  };

  return (
    <FamilyTray open={open} onClose={close} title={t("library.playlist.newTitle")} stepKey="new-playlist">
      <PlaylistNameForm value={name} placeholder={fallback} error={error} onChange={(v) => (setName(v), setError(null))} onSubmit={create} />
    </FamilyTray>
  );
}
