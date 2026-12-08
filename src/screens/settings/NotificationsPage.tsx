import { useEffect, useState } from "react";
import { Card } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { useT } from "../../lib/i18n";
import { askNotePermission, isDesktop, notePermission, os, type NotePermission } from "../../lib/platform";
import { usePrefs } from "../../lib/settings";
import type { Value } from "../../lib/settings/schema";

export function NotificationsPage() {
  const t = useT();
  const { notifyEpisodes, notifySeasons, notifyDownloads } = usePrefs();
  const [permission, setPermission] = useState<NotePermission>();

  useEffect(() => {
    let live = true;
    void notePermission().then((p) => live && setPermission(p));
    return () => { live = false; };
  }, []);

  const turned = (v: Value) => { if (v === true && permission !== "granted") void askNotePermission().then(setPermission); };
  const when = isDesktop
    ? t("settings.notifications.whenDesktop")
    : os === "ios"
      ? t("settings.notifications.whenIos")
      : t("settings.notifications.whenMobile");

  return (
    <>
      <Card title={t("nav.shows")} footer={when}>
        <SettingRow id="notifyEpisodes" onChanged={turned} />
        <SettingRow id="notifySeasons" onChanged={turned} />
        <SettingRow id="notifyScope" disabled={!notifyEpisodes && !notifySeasons} />
        <SettingRow id="notifyPacing" disabled={!notifyEpisodes && !notifySeasons} />
      </Card>
      <Card title={t("nav.downloads")}><SettingRow id="notifyDownloads" onChanged={turned} /></Card>
      {(notifyEpisodes || notifySeasons || notifyDownloads) && permission === "denied" && (
        <p className="settings-footer" role="status" data-testid="notify-denied">{t("settings.notifications.denied")}</p>
      )}
    </>
  );
}
