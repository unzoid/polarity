import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { Close, Search } from "../icons";
import { Tip } from "./Tooltip";

export function ExpandingSearch({ value, onChange, label, placeholder, className }: { value: string; onChange: (value: string) => void; label: string; placeholder?: string; className?: string }) {
  const t = useT();
  const [open, setOpen] = useState(!!value);
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open || value) return;
    const onDown = (e: PointerEvent) => {
      if (box.current?.contains(e.target as Node)) return;
      input.current?.blur();
      setOpen(false);
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, [open, value]);

  return (
    <div ref={box} className={className ? `expanding-search ${className}` : "expanding-search"} data-open={open}>
      <Tip content={label} side="top" disabled={open}>
        <button type="button" className="expanding-search-icon" aria-label={label} tabIndex={open ? -1 : 0} onClick={() => (setOpen(true), input.current?.focus())}>
          <Search size={16} />
        </button>
      </Tip>
      <input
        ref={input}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onBlur={() => !value && setOpen(false)}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.stopPropagation();
          if (value) onChange("");
          else input.current?.blur();
        }}
        placeholder={placeholder}
        spellCheck={false}
        aria-label={label}
        tabIndex={open ? 0 : -1}
      />
      {open && value && (
        <Tip content={t("common.clearSearch")} shortcut="Esc" side="top">
          <button
            type="button"
            className="expanding-search-clear"
            aria-label={t("common.clearSearch")}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => (onChange(""), input.current?.focus())}
          >
            <Close size={14} />
          </button>
        </Tip>
      )}
    </div>
  );
}
