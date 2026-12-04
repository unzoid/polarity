import { Select } from "@base-ui/react/select";
import { createContext, memo, useCallback, useContext } from "react";
import { ChevronDown as LucideChevronDown } from "lucide-react";
import { warnFailed } from "../lib/errors";
import { anchorOf, nativeDialogsAvailable, showNativeDialog } from "../lib/platform";
import { Check, ChevronDown } from "./icons";

interface Option<T extends string> {
  value: T;
  label: string;
}

export const DropdownLook = createContext<"default" | "t3">("default");

function DropdownInner<T extends string>({
  value,
  options,
  onChange,
  label,
  size = "default",
}: {
  value: T;
  options: Option<T>[];
  onChange: (v: T) => void;
  label: string;
  size?: "default" | "large";
}) {
  const t3 = useContext(DropdownLook) === "t3" && size === "default";
  const chevron = t3 ? <LucideChevronDown size={14} aria-hidden /> : <ChevronDown size={size === "large" ? 20 : 15} strokeWidth={2.25} />;
  const handleValueChange = useCallback((v: T | null) => v != null && onChange(v), [onChange]);
  if (nativeDialogsAvailable) {
    return (
      <button
        type="button"
        className="select-trigger"
        data-size={size}
        data-look={t3 ? "t3" : undefined}
        aria-label={label}
        aria-haspopup="menu"
        onClick={(e) =>
          void showNativeDialog({
            kind: "menu",
            title: label,
            anchor: anchorOf(e.currentTarget),
            actions: options.map((o) => ({ id: o.value, label: o.label, style: "default", checked: o.value === value })),
          })
            .then((picked) => {
              const o = options.find((x) => x.value === picked);
              if (o && o.value !== value) onChange(o.value);
            })
            .catch(warnFailed("menu"))
        }
      >
        <span className="select-value">{options.find((o) => o.value === value)?.label}</span>
        <span className="select-icon">{chevron}</span>
      </button>
    );
  }
  return (
    <Select.Root value={value} onValueChange={handleValueChange} items={options}>
      <Select.Trigger className="select-trigger" data-size={size} data-look={t3 ? "t3" : undefined} aria-label={label}>
        <Select.Value className="select-value" />
        <Select.Icon className="select-icon">{chevron}</Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner className="select-positioner" sideOffset={t3 ? 4 : 6} alignItemWithTrigger={false} align={t3 ? "end" : "start"}>
          <Select.Popup className="select-popup" data-size={size} data-look={t3 ? "t3" : undefined}>
            <Select.List className="select-list">
              {options.map((o) => (
                <Select.Item key={o.value} value={o.value} className="select-item">
                  <Select.ItemText className="select-item-text">{o.label}</Select.ItemText>
                  {!t3 && (
                    <Select.ItemIndicator className="select-item-check">
                      <Check size={15} strokeWidth={2.5} />
                    </Select.ItemIndicator>
                  )}
                </Select.Item>
              ))}
            </Select.List>
          </Select.Popup>
        </Select.Positioner>
      </Select.Portal>
    </Select.Root>
  );
}

export const Dropdown = memo(DropdownInner) as typeof DropdownInner;
