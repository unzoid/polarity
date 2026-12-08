import { useState } from "react";
import { useT } from "../../lib/i18n";
import { choicesOf, shownNumber, storedNumber, useSetting, type Value } from "../../lib/settings/catalog";
import { useFormFactor } from "../../lib/ui";
import { Dropdown } from "../Dropdown";
import { FamilyPickerTray } from "./FamilyTray";
import { NumberRow, PhoneChoiceButton, PickRow, ToggleRow } from "./rows";

export function SettingRow({ id, caption, status, disabled, onChanged, omit }: {
  id: string; caption?: string; status?: string | null; disabled?: boolean; onChanged?: (v: Value) => void; omit?: Value[];
}) {
  useT();
  const { def, value, set } = useSetting(id);
  const phone = useFormFactor().form === "phone";
  const [trayOpen, setTrayOpen] = useState(false);
  if (value === undefined || !def.control) return null;
  const change = (v: Value) => { set(v); onChanged?.(v); };
  const shared = { setting: def.id, title: def.title, caption: caption ?? def.caption };
  const control = def.control;

  switch (control.kind) {
    case "toggle":
      return <ToggleRow {...shared} status={status} checked={!!value} disabled={disabled} onChange={change} />;
    case "number":
      return (
        <NumberRow
          {...shared}
          value={shownNumber(control, Number(value))}
          min={control.min}
          max={control.max}
          step={control.step}
          unit={control.unit}
          zero={control.zero}
          disabled={disabled}
          onChange={(n) => change(storedNumber(control, n))}
        />
      );
    case "choice": {
      const choices = choicesOf(control, value).filter((c) => c.value === value || !omit?.includes(c.value));
      if (phone) {
        const current = choices.find((c) => c.value === value)?.label ?? String(value);
        return (
          <>
            <PhoneChoiceButton setting={def.id} title={def.title} caption={caption ?? def.caption} value={current} open={trayOpen} disabled={disabled} onClick={() => setTrayOpen(true)} />
            <FamilyPickerTray open={trayOpen} onClose={() => setTrayOpen(false)} title={def.controlLabel ?? def.title} value={value} options={choices} onPick={change} />
          </>
        );
      }
      return (
        <PickRow {...shared}>
          <Dropdown
            label={def.controlLabel ?? def.title}
            value={String(choices.findIndex((c) => c.value === value))}
            disabled={disabled}
            onChange={(i) => change(choices[Number(i)].value)}
            options={choices.map((c, i) => ({ value: String(i), label: c.label }))}
          />
        </PickRow>
      );
    }
  }
}
