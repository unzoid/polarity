import { useRef, type InputHTMLAttributes, type KeyboardEvent, type Ref } from "react";
import { useT } from "../../lib/i18n";
import { Close, Search } from "../icons";

export type SearchFieldLook = "box" | "pill" | "mini" | "plain" | "large";
const ICON_SIZE: Record<SearchFieldLook, number> = { box: 16, pill: 15, mini: 13, plain: 16, large: 20 };

type Native = Omit<InputHTMLAttributes<HTMLInputElement>, "type" | "value" | "onChange" | "className" | "aria-label" | "ref">;
export type SearchFieldProps = Native & { value: string; onChange: (value: string) => void; label: string; look?: SearchFieldLook; kbd?: string; className?: string; ref?: Ref<HTMLInputElement> };

export function SearchField({ value, onChange, label, look = "box", kbd, className, ref, onKeyDown, ...rest }: SearchFieldProps) {
  const t = useT();
  const input = useRef<HTMLInputElement | null>(null);
  const setRef = (el: HTMLInputElement | null) => {
    input.current = el;
    if (typeof ref === "function") ref(el);
    else if (ref) ref.current = el;
  };
  const keyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    onKeyDown?.(e);
    if (e.defaultPrevented || e.key !== "Escape" || !value) return;
    e.stopPropagation();
    onChange("");
  };
  return (
    <label className={`search-field search-field-${look}${className ? ` ${className}` : ""}`}>
      <Search size={ICON_SIZE[look]} />
      <input ref={setRef} type="search" value={value} onChange={(e) => onChange(e.target.value)} onKeyDown={keyDown} aria-label={label} spellCheck={false} autoComplete="off" {...rest} />
      {value ? (
        <button type="button" className="search-field-clear" aria-label={t("common.clearSearch")} onMouseDown={(e) => e.preventDefault()} onClick={() => (onChange(""), input.current?.focus())}>
          <Close size={14} />
        </button>
      ) : (
        kbd && <kbd className="search-field-kbd">{kbd}</kbd>
      )}
    </label>
  );
}
