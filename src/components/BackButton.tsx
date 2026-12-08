import type { ComponentPropsWithRef } from "react";
import { useT } from "../lib/i18n";
import { ChevronLeft } from "./icons";
import { Tip } from "./ui/Tooltip";

type BackButtonProps = Omit<ComponentPropsWithRef<"button">, "children" | "aria-label" | "title">;

/**
 * The one Back button (#348): the navbar's on the pages and the player's top bar draw this same button, so the two
 * look and press alike and can't drift apart. Both place it at the navbar's Back spot (`--nav-start`, `--back-top`
 * in styles/shell.css), so going into the player and back it doesn't move. `className` adds the surface's own
 * class: `navbar-back` (slides in and out), `player-back` (a shadow to read on the video).
 */
export function BackButton({ className, disabled, ...rest }: BackButtonProps) {
  const t = useT();
  const label = t("nav.back");
  return (
    <Tip content={label} shortcut="Esc" side="bottom" disabled={disabled}>
      <button className={className ? `back-button pressable ${className}` : "back-button pressable"} aria-label={label} disabled={disabled} {...rest}>
        <ChevronLeft size={22} strokeWidth={2.25} />
      </button>
    </Tip>
  );
}
