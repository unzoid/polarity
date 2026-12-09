import { useQueryClient } from "@tanstack/react-query";
import { Card, FormRow } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { useSyncedField } from "../../components/shared/settingsShared";
import { ToggleChip } from "../../components/ui/Chip";
import { useT } from "../../lib/i18n";
import { keys, useSettings, useUpdateSettings } from "../../lib/net";
import { os, torrentsPlayHere } from "../../lib/platform";
import { AUTO_TAG_CHOICES, screenResolution, TAG_LABELS } from "../../lib/playback";
import type { Settings as SettingsT } from "../../lib/types";

export function SourcesPage() {
  const t = useT();
  const qc = useQueryClient();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const [words, setWords] = useSyncedField(data?.excludeKeywords);
  if (!data) return null;
  const set = (patch: Partial<SettingsT>) => update.mutate(patch, { onSuccess: () => qc.invalidateQueries({ queryKey: keys.streamsAll }) });
  const autoTags = data.sourceAutoTags ?? [];
  const screen = screenResolution();
  const resolution = screen >= 2160 ? "4K" : `${screen}p`;

  return (
    <>
      <Card title={t("settings.sources.filtersHeading")}><SettingRow id="maxResolution" /><SettingRow id="maxMovieSizeGb" /><SettingRow id="maxEpisodeSizeGb" /><SettingRow id="hideCam" /></Card>
      <Card data-setting="excludeKeywords" title={t("settings.sources.excludeKeywords.title")} footer={t("settings.sources.excludeKeywords.footer")}>
        <FormRow placeholder="HC, 3D, KORSUB" aria-label={t("settings.sources.excludeKeywords.aria")} value={words} onChange={setWords} saved={(data.excludeKeywords ?? "").trim()} pending={update.isPending} onSubmit={(w) => set({ excludeKeywords: w })} />
      </Card>
      <Card title={t("settings.sources.listHeading")}>
        <SettingRow id="sourceSort" />
        <SettingRow id="preferScreenResolution" caption={t("settings.sources.preferScreenCaption", { resolution })} />
        <SettingRow id="sourceFiltersHide" />
      </Card>
      <Card data-setting="sourceAutoTags" title={t("settings.sources.autoTags.title")}>
        <div className="settings-row settings-chip-row">
          <div className="srcf-tags" role="group" aria-label={t("settings.sources.autoTags.aria")}>
            {AUTO_TAG_CHOICES.map((tag) => { const on = autoTags.includes(tag); return <ToggleChip key={tag} on={on} label={TAG_LABELS[tag]} onToggle={() => set({ sourceAutoTags: on ? autoTags.filter((x) => x !== tag) : [...autoTags, tag] })} />; })}
          </div>
        </div>
      </Card>
      {torrentsPlayHere && (
        <Card title={t("settings.sources.torrent.heading")} footer={os === "android" ? t("settings.sources.torrent.footerAndroid") : t("settings.sources.torrent.footer")}>
          <SettingRow id="torrentCacheGb" /><SettingRow id="torrentSpeedMbps" /><SettingRow id="torrentUploadMbps" /><SettingRow id="torrentKeepSharing" />
          {os === "android" && <SettingRow id="torrentMobileData" />}
          <SettingRow id="torrentNotice" />
        </Card>
      )}
    </>
  );
}
