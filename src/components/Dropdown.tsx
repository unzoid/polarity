import { Select } from "@base-ui/react/select";
import { createContext, memo, useCallback, useContext, type ReactNode } from "react";
import { ChevronDown as LucideChevronDown } from "lucide-react";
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
  disabled,
  className = "select-trigger",
  children,
}: {
  value: T;
  options: Option<T>[];
  onChange: (v: T) => void;
  label: string;
  size?: "default" | "large";
  disabled?: boolean;
  className?: string;
  /** Drawn inside the trigger in place of the value and chevron; the menu then opens at the trigger's end at its own width. */
  children?: ReactNode;
}) {
  const t3 = useContext(DropdownLook) === "t3" && size === "default";
  const chevron = t3 ? <LucideChevronDown size={14} aria-hidden /> : <ChevronDown size={size === "large" ? 20 : 15} strokeWidth={2.25} />;
  const handleValueChange = useCallback((v: T | null) => v != null && onChange(v), [onChange]);
  return (
    <Select.Root value={value} onValueChange={handleValueChange} items={options} disabled={disabled}>
      <Select.Trigger className={className} data-size={size} data-look={t3 ? "t3" : undefined} aria-label={label} disabled={disabled}>
        {children ?? (
          <>
            <Select.Value className="select-value" />
            <Select.Icon className="select-icon">{chevron}</Select.Icon>
          </>
        )}
      </Select.Trigger>
      <Select.Portal>
        <Select.Positioner className="select-positioner" sideOffset={t3 ? 4 : 6} alignItemWithTrigger={false} align={t3 || children ? "end" : "start"}>
          <Select.Popup className="select-popup" data-size={size} data-look={t3 ? "t3" : undefined} data-fit={children ? "content" : undefined}>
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
