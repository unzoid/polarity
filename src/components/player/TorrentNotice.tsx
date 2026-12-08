import { useRef } from "react";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";
import { SliderField } from "../SliderField";
import { shownNumber, storedNumber, useSetting } from "../../lib/settings/catalog";
import { useLayer } from "../../lib/ui";

/** Torrent playback notice ("from your add-on", "You're responsible for what you play"). */
export function TorrentNotice({ onPlay, onCancel, onSettings }: { onPlay: () => void; onCancel: () => void; onSettings?: () => void }) {
  const t = useT();
  const root = useRef<HTMLDivElement>(null);
  useLayer(root, true, onCancel);
  const upload = useSetting("torrentUploadMbps");
  const control = upload.def.control;

  return (
    <div className="torrent-notice" role="dialog" aria-modal="true" aria-labelledby="torrent-notice-title" ref={root} tabIndex={-1} data-layer>
      <div className="torrent-notice-card">
        <h2 id="torrent-notice-title" className="t-title2">{t("player.torrent.title")}</h2>
        <p className="t-callout">{t("player.torrent.body")}</p>
        <p className="t-callout">{t("player.torrent.responsibility")}</p>
        {control?.kind === "number" && (
          <div className="torrent-notice-limit">
            <span className="t-callout">{t("player.torrent.uploadLimit")}</span>
            <SliderField label={t("player.torrent.uploadLimit")} value={shownNumber(control, Number(upload.value))} min={control.min} max={control.max} step={control.step} unit={control.unit} zero={control.zero} onChange={(n) => upload.set(storedNumber(control, n))} />
          </div>
        )}
        {onSettings && <button className="settings-link" onClick={onSettings}>{t("player.torrent.settingsPath")}</button>}
        <div className="player-status-actions">
          <Button variant="glass" onClick={onCancel}>{t("common.cancel")}</Button>
          <Button variant="primary" onClick={onPlay} autoFocus>{t("player.play")}</Button>
        </div>
      </div>
    </div>
  );
}
