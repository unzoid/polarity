import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";
import { BusyLabel } from "../BusyLabel";
import { pillEdgeAttrs } from "./pillEdge";

export type ButtonVariant = "primary" | "glass" | "plain" | "danger" | "accent" | "outline";
export type ButtonSize = "md" | "sm" | "block";
export type SurfaceIconVariant = "player" | "transport" | "panel" | "settings" | "party";

const SURFACE_ICON: Record<SurfaceIconVariant, string> = {
  player: "player-icon pressable",
  transport: "player-transport pressable",
  panel: "options-head-btn",
  settings: "t3s-icon-btn",
  party: "party-dialog-close pressable",
};

export function buttonClass(variant: ButtonVariant = "plain", icon = false, extra?: string, size: ButtonSize = "md"): string {
  return ["btn", variant !== "plain" && `btn-${variant}`, size !== "md" && `btn-${size}`, icon && "btn-icon", extra].filter(Boolean).join(" ");
}

export function iconButtonClass(variant: ButtonVariant | SurfaceIconVariant = "plain", extra?: string): string {
  if (variant in SURFACE_ICON) {
    const c = SURFACE_ICON[variant as SurfaceIconVariant];
    return extra ? `${c} ${extra}` : c;
  }
  return buttonClass(variant as ButtonVariant, true, extra);
}

type Native = Omit<ButtonHTMLAttributes<HTMLButtonElement>, "className">;
export type ButtonProps = Native & { variant?: ButtonVariant; size?: ButtonSize; busy?: boolean; className?: string; ref?: Ref<HTMLButtonElement>; children?: ReactNode };

export function Button({ variant = "plain", size, busy, className, children, ...rest }: ButtonProps) {
  return (
    <button className={buttonClass(variant, false, className, size)} aria-busy={busy || undefined} {...pillEdgeAttrs(children)} {...rest}>
      {busy === undefined ? children : <BusyLabel busy={busy}>{children}</BusyLabel>}
    </button>
  );
}

export type IconButtonProps = Omit<ButtonProps, "busy" | "aria-label" | "variant" | "size"> & { variant?: ButtonVariant | SurfaceIconVariant; label: string };

export function IconButton({ variant = "plain", label, className, children, ...rest }: IconButtonProps) {
  return (
    <button className={iconButtonClass(variant, className)} aria-label={label} {...rest}>
      {children}
    </button>
  );
}
