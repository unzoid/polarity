import { useT } from "../../lib/i18n";
import { useFormFactor } from "../../lib/ui";
import { Dropdown } from "../Dropdown";
import { Segmented } from "../Segmented";

/** A title's seasons: segmented tabs up to 6 on desktop, dropdown when more or on phone. */
export function SeasonPicker({ value, options, onChange }: { value: number; options: { id: number; label: string }[]; onChange: (id: number) => void }) {
  const t = useT();
  return options.length > (useFormFactor().form === "phone" ? 0 : 6)
    ? <Dropdown label={t("detail.season")} size="large" value={String(value)} onChange={(v) => onChange(Number(v))} options={options.map((o) => ({ value: String(o.id), label: o.label }))} />
    : <Segmented label={t("detail.season")} variant="large" value={value} onChange={onChange} options={options} />;
}
