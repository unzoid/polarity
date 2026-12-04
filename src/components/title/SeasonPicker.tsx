import { useFormFactor } from "../../lib/ui";
import { Dropdown } from "../Dropdown";
import { Segmented } from "../Segmented";

/** A title's seasons: segmented tabs up to 6 on desktop, dropdown when more or on phone. */
export function SeasonPicker({ value, options, onChange }: { value: number; options: { id: number; label: string }[]; onChange: (id: number) => void }) {
  return options.length > (useFormFactor().form === "phone" ? 0 : 6)
    ? <Dropdown label="Season" size="large" value={String(value)} onChange={(v) => onChange(Number(v))} options={options.map((o) => ({ value: String(o.id), label: o.label }))} />
    : <Segmented label="Season" variant="large" value={value} onChange={onChange} options={options} />;
}
