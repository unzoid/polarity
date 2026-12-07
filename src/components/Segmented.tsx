import { type ReactNode, useLayoutEffect, useRef } from "react";
import { useTvMode } from "../tv/tvMode";
import { Tip } from "./ui/Tooltip";

interface Option<T extends string | number> {
  id: T;
  label: string;
  icon?: ReactNode;
}

export function Segmented<T extends string | number>({ options, value, onChange, label, variant = "default", tv }: { options: Option<T>[]; value: T; onChange: (v: T) => void; label: string; variant?: "default" | "large"; tv?: boolean }) {
  const tvMode = useTvMode();
  const isTv = tv ?? tvMode;
  const list = useRef<HTMLDivElement>(null);
  const active = useRef<HTMLDivElement>(null);
  const instant = useRef(true);
  const placed = useRef(value);
  const optionsKey = options.map((o) => `${o.id}:${o.label}`).join("|");

  useLayoutEffect(() => {
    placed.current = value;
    if (place(list.current, active.current, value, instant.current)) instant.current = false;
  }, [value, optionsKey]);

  useLayoutEffect(() => {
    const root = list.current;
    if (!root) return;
    const ro = new ResizeObserver(() => {
      if (place(root, active.current, placed.current, true)) instant.current = false;
    });
    ro.observe(root);
    return () => ro.disconnect();
  }, []);

  const select = (id: T, viaKeyboard = false) => {
    if (id === value) return;
    instant.current = viaKeyboard;
    onChange(id);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step || !options.length) return;
    if (isTv) {
      const items = [...(list.current?.querySelectorAll<HTMLElement>("[role=radio]") ?? [])];
      const focused = items.indexOf(document.activeElement as HTMLElement);
      const cur = focused >= 0 ? focused : options.findIndex((x) => x.id === value);
      const nextIdx = cur + step;
      if (nextIdx < 0 || nextIdx >= options.length) return;
      e.preventDefault();
      items[nextIdx]?.focus();
      return;
    }
    e.preventDefault();
    const o = options[(options.findIndex((x) => x.id === value) + step + options.length) % options.length];
    select(o.id, true);
    list.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(String(o.id))}"]`)?.focus();
  };

  return (
    <div className="segmented" data-variant={variant} role="radiogroup" aria-label={label} ref={list} onKeyDown={onKeyDown}>
      {options.map((o) => {
        const btn = (
          <button
            key={o.id}
            role="radio"
            data-id={o.id}
            aria-checked={o.id === value}
            tabIndex={isTv || o.id === value ? 0 : -1}
            className="segmented-item t-callout"
            onPointerDown={() => select(o.id)}
            onClick={(e) => select(o.id, e.detail === 0)}
            aria-label={o.icon ? o.label : undefined}
          >
            {o.icon ?? o.label}
          </button>
        );
        return o.icon ? <Tip key={o.id} content={o.label} side="top">{btn}</Tip> : btn;
      })}
      <div className="segmented-active" ref={active} aria-hidden>
        {options.map((o) => <span key={o.id} className="segmented-item t-callout">{o.icon ?? o.label}</span>)}
      </div>
    </div>
  );
}

function place(root: HTMLElement | null, overlay: HTMLElement | null, value: string | number, instant: boolean): boolean {
  const el = root?.querySelector<HTMLElement>(`[data-id="${CSS.escape(String(value))}"]`);
  if (!root || !overlay || !el || !el.offsetWidth) return false;
  const left = el.offsetLeft - overlay.offsetLeft;
  const right = overlay.clientWidth - left - el.offsetWidth;
  overlay.dataset.instant = String(instant);
  overlay.style.clipPath = `inset(0 ${right}px 0 ${left}px round 999px)`;
  return true;
}
