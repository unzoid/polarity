import { ActionRow, Card } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { ShortcutSettings } from "../../components/ShortcutSettings";
import { closeSettings, usePrefs } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";
import { playSound } from "../../tv/sounds";
import { setTvMode, tvModeAvailable } from "../../tv/tvMode";

export function ControlsPage() {
  const prefs = usePrefs();
  const { touch } = useFormFactor();
  const ping = () => playSound("select", { force: true });
  return (
    <>
      <Card title={tvModeAvailable ? "TV Mode" : "Sounds"}>
        {tvModeAvailable && <><ActionRow title="TV mode" label="Open TV Mode" onClick={() => { closeSettings(); setTvMode(true); }} /><SettingRow id="showTvButton" /></>}
        <SettingRow id="uiSounds" onChanged={(v) => v && ping()} />
        {prefs.uiSounds && <SettingRow id="uiSoundPack" onChanged={ping} />}
        {prefs.uiSounds && <SettingRow id="uiSoundVolume" onChanged={ping} />}
      </Card>
      {touch && <Card title="Touch"><SettingRow id="swipeGestures" /></Card>}
      <ShortcutSettings />
    </>
  );
}
