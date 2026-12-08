import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { Dropdown } from "../../components/Dropdown";
import { Reset } from "../../components/icons";
import { ActionRow, Card, RowText } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { useT } from "../../lib/i18n";
import { usePref } from "../../lib/settings";
import { useControllerDetected, useGamepadConnected, useLastPadPress } from "../../tv/gamepad";
import { canBind, NAV_ACTIONS, PAD_BUTTONS, padBindingsCustomized, PLAYER_ACTIONS, resetPadBindings, setPadBinding, usePadBindings, type Layout, type PadButton } from "../../tv/padBindings";
import { PadGlyph } from "../../tv/TvChrome";
import { useTvMode } from "../../tv/tvMode";

const PAD_BUTTON_KEYS = {
  a: "settings.controller.btn.a",
  b: "settings.controller.btn.b",
  x: "settings.controller.btn.x",
  y: "settings.controller.btn.y",
  lb: "settings.controller.btn.lb",
  rb: "settings.controller.btn.rb",
  menu: "settings.controller.btn.menu",
  view: "settings.controller.btn.view",
} as const satisfies Record<PadButton, string>;

function usePressedButton() {
  const last = useLastPadPress();
  const [lit, setLit] = useState<string | null>(null);
  useEffect(() => {
    if (!last || performance.now() - last.at > 700) return;
    setLit(last.button);
    const t = window.setTimeout(() => setLit(null), 700);
    return () => window.clearTimeout(t);
  }, [last]);
  return lit;
}

const PadBindingRow = memo(function PadBindingRow({ layout, button, lit }: { layout: Layout; button: PadButton; lit: boolean }) {
  const t = useT();
  const bindings = usePadBindings();
  const tv = useTvMode();
  const options = useMemo(() => {
    // TV mode is always full screen: there Fullscreen does nothing, so it isn't offered (#431).
    const actions: { id: string; label: string }[] =
      layout === "nav" ? NAV_ACTIONS : PLAYER_ACTIONS.filter((a) => !(tv && a.id === "fullscreen" && bindings.player[button] !== "fullscreen"));
    // A button that's alone in doing Select or Back can only trade it for another button's job.
    return actions
      .filter((a) => canBind(bindings, layout, button, a.id as never))
      .map((a) => ({ value: a.id, label: a.label }));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bindings, layout, button, tv, t]);
  const onChange = useCallback((v: string) => setPadBinding(layout, button, v as never), [layout, button]);
  const name = t(PAD_BUTTON_KEYS[button]);
  return (
    <div className="settings-row pad-binding-row" data-lit={lit || undefined}>
      <span className="pad-binding-button">
        <PadGlyph button={button} />
        <RowText title={name} />
      </span>
      <Dropdown
        label={layout === "nav" ? t("settings.controller.dropdownBrowsing", { button: name }) : t("settings.controller.dropdownPlayer", { button: name })}
        value={bindings[layout][button] as string}
        options={options}
        onChange={onChange}
      />
    </div>
  );
});

function PadBindingsCard({ layout, title, "data-setting": dataSetting }: { layout: Layout; title: string; "data-setting"?: string }) {
  const t = useT();
  const bindings = usePadBindings();
  const lit = usePressedButton();
  return (
    <Card data-setting={dataSetting} title={title}>
      {PAD_BUTTONS.map((b) => <PadBindingRow key={b} layout={layout} button={b} lit={lit === b} />)}
      <ActionRow title={t("settings.controller.standardLayout")} label={t("common.reset")} glyph={<Reset size={15} />} disabled={!padBindingsCustomized(bindings, layout)} onClick={() => resetPadBindings(layout)} />
    </Card>
  );
}

export function ControllerPage() {
  const t = useT();
  const padStick = usePref("padStick");
  const connected = useGamepadConnected();
  const detected = useControllerDetected();
  return (
    <>
      <Card title={t("settings.section.controller")}>
        <div className="settings-row">
          <RowText
            title={connected ? t("settings.controller.status.connectedTitle") : detected ? t("settings.controller.status.foundTitle") : t("settings.controller.status.noneTitle")}
            caption={connected ? t("settings.controller.status.connectedCaption") : detected ? t("settings.controller.status.foundCaption") : t("settings.controller.status.noneCaption")}
          />
        </div>
        <SettingRow id="controllerAlerts" />
        <SettingRow id="suggestTvMode" />
        <SettingRow id="padLabels" />
        <SettingRow id="padHints" />
      </Card>
      <Card title={t("settings.controller.dpadHeading")}>
        <SettingRow id="padRepeat" />
        <SettingRow id="padStick" />
        {padStick && <SettingRow id="padStickSensitivity" />}
      </Card>
      <PadBindingsCard data-setting="padNav" layout="nav" title={t("settings.controller.navTitle")} />
      <PadBindingsCard data-setting="padPlayer" layout="player" title={t("settings.controller.playerTitle")} />
    </>
  );
}
