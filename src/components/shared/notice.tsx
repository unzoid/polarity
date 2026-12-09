import { useState, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { usePartySurface } from "../../lib/party";
import { usePresence, useVisibleTimeout } from "../../lib/ui";
import { Close } from "../icons";
import { Button, IconButton } from "../ui/Button";
import { TOAST_OUT_MS, Toast } from "../ui/Toast";

export const SAVE_FAILURE_MS = 12_000;
export { TOAST_OUT_MS };

export interface NoticeAction {
  label: string;
  variant: "primary" | "glass";
  className?: string;
  onClick: () => void;
}

export function NoticeToast<T>({
  value,
  onDismiss,
  tv = false,
  timeoutMs,
  resetKey,
  pauseOnHover = false,
  waitForParty = false,
  lines = false,
  className,
  dataKind,
  icon,
  action,
  itemKey,
  children,
}: {
  value: T | null;
  onDismiss: () => void;
  tv?: boolean;
  timeoutMs?: number;
  resetKey?: unknown;
  pauseOnHover?: boolean;
  waitForParty?: boolean;
  lines?: boolean;
  className?: string;
  dataKind?: string | ((shown: T) => string | undefined);
  icon?: ReactNode;
  action?: (shown: T) => NoticeAction | null | undefined;
  itemKey?: (shown: T) => string | number;
  children: (shown: T) => ReactNode;
}) {
  const t = useT();
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  if (!value && (hovered || focused)) {
    setHovered(false);
    setFocused(false);
  }
  const waiting = !!usePartySurface() && waitForParty;
  const active = !!value && !waiting;
  useVisibleTimeout(active && timeoutMs != null, timeoutMs ?? 0, onDismiss, {
    paused: pauseOnHover && (hovered || focused),
    resetKey: resetKey !== undefined ? resetKey : value,
  });
  const { shown, leaving } = usePresence(active ? value : null, TOAST_OUT_MS);
  if (!shown) return null;

  const act = action?.(shown);
  const actions = !tv && (
    <>
      {act && (
        <Button size="sm" variant={act.variant} className={act.className} onClick={act.onClick}>
          {act.label}
        </Button>
      )}
      <IconButton label={t("common.dismiss")} onClick={onDismiss}>
        <Close size={18} />
      </IconButton>
    </>
  );

  const hoverProps = pauseOnHover
    ? {
        onMouseEnter: () => setHovered(true),
        onMouseLeave: () => setHovered(false),
        onFocus: () => setFocused(true),
        onBlur: (e: React.FocusEvent<HTMLDivElement>) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setFocused(false);
        },
      }
    : undefined;

  return (
    <Toast
      key={itemKey?.(shown)}
      variant={tv ? "tv" : undefined}
      lines={lines}
      icon={icon}
      actions={actions}
      leaving={leaving}
      className={className}
      data-kind={typeof dataKind === "function" ? dataKind(shown) : dataKind}
      {...hoverProps}
    >
      {children(shown)}
    </Toast>
  );
}
