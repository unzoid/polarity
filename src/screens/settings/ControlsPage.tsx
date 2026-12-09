import { ActionRow, Card } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { ShortcutSettings } from "../../components/ShortcutSettings";
import { useT } from "../../lib/i18n";
import { closeSettings, usePrefs } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";
import { playSound } from "../../tv/sounds";
import { setTvMode, tvModeAvailable } from "../../tv/tvMode";

export function ControlsPage() {
  const t = useT();
  const prefs = usePrefs();
  const { touch } = useFormFactor();
  const ping = () => playSound("select", { force: true });
  return (
    <>
      <Card title={tvModeAvailable ? t("nav.tvMode") : t("settings.controls.soundsHeading")}>
        {tvModeAvailable && <><ActionRow data-setting="tvMode" title={t("settings.controls.tvMode")} label={t("nav.controller.openTvMode")} onClick={() => { closeSettings(); setTvMode(true); }} /><SettingRow id="showTvButton" /></>}
        <SettingRow id="uiSounds" onChanged={(v) => v && ping()} />
        {prefs.uiSounds && <SettingRow id="uiSoundPack" onChanged={ping} />}
        {prefs.uiSounds && <SettingRow id="uiSoundVolume" onChanged={ping} />}
      </Card>
      {touch && <Card title={t("settings.controls.touchHeading")}><SettingRow id="swipeGestures" /></Card>}
      <ShortcutSettings />
    </>
  );
}
