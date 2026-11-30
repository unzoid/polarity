import {
  Tooltip as SdkTooltip,
  TooltipArrow,
  TooltipContent,
  TooltipTrigger,
  createTooltipController,
  type TooltipContentProps,
  type TooltipOptions,
} from "@ui-sdk/react/tooltip";
import type { ReactElement, ReactNode } from "react";
import { useTvMode } from "../../tv/tvMode";

export { createTooltipController, SdkTooltip as Tooltip, TooltipArrow, TooltipContent, TooltipTrigger };

export type TipSide = NonNullable<TooltipContentProps["side"]>;
export type TipAlign = NonNullable<TooltipContentProps["align"]>;

export interface TipProps {
  /** Short plain-text label or hint. When empty/falsy, renders `children` directly with no tooltip. */
  content?: ReactNode;
  /** Optional keyboard shortcut hint rendered as inline keycaps (e.g. `"Esc"`, `"M"`, `shortcutText("mute")`). */
  shortcut?: string | string[] | null;
  /** Which side of the trigger to open on. Auto-flips when near viewport edges. Default `"top"`. */
  side?: TipSide;
  /** Alignment along the chosen side. Default `"center"`. */
  align?: TipAlign;
  /** Gap between trigger and tooltip in px. Default `7`. */
  sideOffset?: number;
  /** Minimum distance from viewport edges in px. Default `10`. */
  collisionPadding?: number;
  /** Pointer dwell before the first tooltip in a group opens (ms). Subsequent hovers open instantly. Default `450`. */
  delay?: number;
  /** Keep the tooltip open on click/press (ideal for Copy -> "Copied" and two-step Confirm Delete). */
  closeOnPress?: boolean;
  /** Also toggle open/closed on tap/click (for dedicated info triggers on touch devices). */
  toggleable?: boolean;
  /** Temporarily suppress the tooltip while keeping the trigger active. */
  disabled?: boolean;
  /** Override ARIA relationship (`"label"` names an unnamed control; `"description"` supplements a named one). */
  type?: TooltipOptions["type"];
  /** Show a subtle pointer arrow aimed at the trigger. Default `true`. */
  arrow?: boolean;
  /** Allow multi-line wrapping up to 280px (for descriptions or error reasons). */
  multiline?: boolean;
  /** Extra class on the tooltip popup. */
  className?: string;
  /** Single interactive element whose props and ref merge directly with `TooltipTrigger` (zero extra DOM wrapper). */
  children: ReactElement;
}

/** Splits a display shortcut like `"Ctrl+Shift+T"` into individual keycap tokens, keeping literal `"+"` safe. */
function formatKeys(shortcut: string | string[] | null | undefined): string[] {
  if (!shortcut) return [];
  if (Array.isArray(shortcut)) return shortcut.filter(Boolean);
  const trimmed = shortcut.trim();
  if (!trimmed) return [];
  if (trimmed === "+") return ["+"];
  return trimmed.split("+").filter(Boolean);
}

/**
 * Polarity's in-app tooltip built on `@ui-sdk/react/tooltip`.
 *
 * - Renders in the browser top layer so dialogs, players, scroll areas, and navbars never clip it.
 * - Groups globally without a provider: the first hover waits `delay` ms; moving across adjacent toolbar
 *   controls opens the next tooltip instantly (`data-instant`) with zero animation lag.
 * - Merges directly onto its child element via `render` — no wrapper `<div>`, no broken flex/grid rules.
 * - Automatically stays off in 10-foot TV mode and ignores touch taps unless `toggleable` is set.
 */
export function Tip({
  content,
  shortcut,
  side = "top",
  align = "center",
  sideOffset = 7,
  collisionPadding = 10,
  delay = 450,
  closeOnPress = true,
  toggleable = false,
  disabled = false,
  type,
  arrow = true,
  multiline = false,
  className,
  children,
}: TipProps) {
  const tv = useTvMode();
  const hasContent = content !== null && content !== undefined && content !== false && content !== "";
  if (tv || !hasContent) return children;

  const keys = formatKeys(shortcut);
  const cls = ["ui-tip", multiline && "ui-tip-multi", className].filter(Boolean).join(" ");

  return (
    <SdkTooltip delay={delay} closeOnPress={closeOnPress} toggleable={toggleable} disabled={disabled} type={type}>
      <TooltipTrigger render={children} />
      <TooltipContent
        className={cls}
        side={side}
        align={align}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        arrowPadding={8}
      >
        {arrow && <TooltipArrow className="ui-tip-arrow" />}
        <span className="ui-tip-text">{content}</span>
        {keys.length > 0 && (
          <span className="ui-tip-keys" aria-hidden="true">
            {keys.map((k, i) => (
              <kbd key={`${k}-${i}`} className="ui-tip-key">
                {k}
              </kbd>
            ))}
          </span>
        )}
      </TooltipContent>
    </SdkTooltip>
  );
}
