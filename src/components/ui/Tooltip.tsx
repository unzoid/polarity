import { Tooltip as SdkTooltip, TooltipArrow, TooltipContent, TooltipTrigger, createTooltipController, type TooltipContentProps, type TooltipOptions } from "@ui-sdk/react/tooltip";
import type { ReactElement, ReactNode } from "react";
import { useTvMode } from "../../tv/tvMode";

export { createTooltipController, SdkTooltip as Tooltip, TooltipArrow, TooltipContent, TooltipTrigger };
export type TipSide = NonNullable<TooltipContentProps["side"]>;
export type TipAlign = NonNullable<TooltipContentProps["align"]>;

export interface TipProps {
  content?: ReactNode;
  shortcut?: string | string[] | null;
  side?: TipSide;
  align?: TipAlign;
  sideOffset?: number;
  collisionPadding?: number;
  delay?: number;
  closeOnPress?: boolean;
  toggleable?: boolean;
  disabled?: boolean;
  type?: TooltipOptions["type"];
  arrow?: boolean;
  multiline?: boolean;
  className?: string;
  children: ReactElement;
}

function formatKeys(shortcut: string | string[] | null | undefined): string[] {
  if (!shortcut) return [];
  if (Array.isArray(shortcut)) return shortcut.filter(Boolean);
  const trimmed = shortcut.trim();
  return !trimmed ? [] : trimmed === "+" ? ["+"] : trimmed.split("+").filter(Boolean);
}

export function Tip({
  content, shortcut, side = "top", align = "center", sideOffset = 7, collisionPadding = 10,
  delay = 450, closeOnPress = true, toggleable = false, disabled = false, type, arrow = true, multiline = false, className, children,
}: TipProps) {
  const tv = useTvMode();
  if (tv || content == null || content === false || content === "") return children;

  const keys = formatKeys(shortcut);
  const cls = ["ui-tip", multiline && "ui-tip-multi", className].filter(Boolean).join(" ");

  return (
    <SdkTooltip delay={delay} closeOnPress={closeOnPress} toggleable={toggleable} disabled={disabled} type={type}>
      <TooltipTrigger render={children} />
      <TooltipContent className={cls} side={side} align={align} sideOffset={sideOffset} collisionPadding={collisionPadding} arrowPadding={8}>
        {arrow && <TooltipArrow className="ui-tip-arrow" />}
        <span className="ui-tip-text">{content}</span>
        {keys.length > 0 && (
          <span className="ui-tip-keys" aria-hidden="true">
            {keys.map((k, i) => <kbd key={`${k}-${i}`} className="ui-tip-key">{k}</kbd>)}
          </span>
        )}
      </TooltipContent>
    </SdkTooltip>
  );
}
