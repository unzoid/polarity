import { AccentPicker } from "../../components/settings/AccentPicker";
import { Card, NumberRow } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { useT } from "../../lib/i18n";
import { setPrefs, usePrefs } from "../../lib/settings";

export function AppearancePage() {
  const t = useT();
  const prefs = usePrefs();
  return (
    <>
      <AccentPicker />
      <Card title={t("settings.appearance.titlePagesHeading")}>
        <SettingRow id="pageBackdrop" />
        {prefs.pageBackdrop && <SettingRow id="pageBackdropIntensity" />}
      </Card>
      <Card title={t("settings.appearance.sizeHeading")}>
        <NumberRow data-setting="uiScale" title={t("settings.appearance.uiScale")} value={Math.round((prefs.uiScale > 0 ? prefs.uiScale : 1) * 100)} min={70} max={175} step={5} unit="%" onChange={(n) => setPrefs({ uiScale: n / 100 })} />
        <SettingRow id="cardSize" />
      </Card>
      <Card title={t("settings.appearance.textMotionHeading")}><SettingRow id="uiFont" /><SettingRow id="reduceMotion" /></Card>
    </>
  );
}
