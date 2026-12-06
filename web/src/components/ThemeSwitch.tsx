import { For, type Component } from "solid-js";
import { setThemePref, themePref, type ThemePref } from "../lib/theme";
import { MonitorIcon, MoonIcon, SunIcon, type IconProps } from "./Icons";

const OPTIONS: { value: ThemePref; label: string; Icon: Component<IconProps> }[] = [
  { value: "system", label: "System", Icon: MonitorIcon },
  { value: "light", label: "Light", Icon: SunIcon },
  { value: "dark", label: "Dark", Icon: MoonIcon },
];

/** Footer appearance segmented control: System / Light / Dark with roving-tabindex radiogroup keyboard navigation. */
export function ThemeSwitch(props: { class?: string }) {
  const buttons: HTMLButtonElement[] = [];

  function onKeyDown(index: number, e: KeyboardEvent) {
    let next = -1;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      next = (index + 1) % OPTIONS.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      next = (index - 1 + OPTIONS.length) % OPTIONS.length;
    } else if (e.key === "Home") {
      next = 0;
    } else if (e.key === "End") {
      next = OPTIONS.length - 1;
    }
    if (next === -1) return;
    e.preventDefault();
    setThemePref(OPTIONS[next].value);
    buttons[next]?.focus();
  }

  return (
    <div
      role="radiogroup"
      aria-label="Appearance"
      class={`inline-flex h-8 items-center rounded-full bg-surface-2 p-0.5 ${props.class ?? ""}`}
    >
      <For each={OPTIONS}>
        {(opt, i) => {
          const active = () => themePref() === opt.value;
          return (
            <button
              ref={(el) => {
                buttons[i()] = el;
              }}
              type="button"
              role="radio"
              aria-checked={active()}
              tabIndex={active() ? 0 : -1}
              onClick={() => setThemePref(opt.value)}
              onKeyDown={(e) => onKeyDown(i(), e)}
              class={`inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-full px-2.5 text-[0.8125rem] font-medium whitespace-nowrap transition-[background-color,color,box-shadow] duration-160 select-none ${
                active()
                  ? "bg-surface text-ink shadow-[var(--shadow-card)]"
                  : "text-ink-2 hover:text-ink"
              }`}
            >
              <opt.Icon class="size-3.5 shrink-0" stroke-width={1.9} />
              {opt.label}
            </button>
          );
        }}
      </For>
    </div>
  );
}
