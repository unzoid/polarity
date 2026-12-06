import "./shortcutsHud.css";
import { useEffect, useRef, useState } from "react";
import { Reset } from "../icons";

export const OSD_DURATION_MS = 1600;
const OSD_EXIT_MS = 180;

export interface PlayerOsdAction {
  label: string;
  onClick: () => void;
  ariaLabel?: string;
}

export interface PlayerOsdMessage {
  /** Monotonic id bumped on every trigger so rapid repeated values reset the dismiss timer. */
  id: number;
  /** Primary text (e.g. `Subtitle delay`, `Speed`, `50% · 24:10`). */
  label: string;
  /** Optional emphasized tabular value (e.g. `+0.15s`, `1.25x`). */
  detail?: string;
  /** Optional semantic kind for callers/styling. */
  kind?: "speed" | "subDelay" | "seek" | "loop" | "info";
  /** Optional inline action button (e.g. Reset for non-zero subtitle delay). */
  action?: PlayerOsdAction;
}

export interface PlayerOsdPillProps {
  message: PlayerOsdMessage | null;
  /** Auto-hide delay in milliseconds. Defaults to 1600ms. */
  durationMs?: number;
  /** Placement inside the player viewport. Defaults to `"top"`. */
  position?: "top" | "center";
  /** Invoked when the pill auto-hides after its timeout expires. */
  onDismiss?: () => void;
  className?: string;
}

export function PlayerOsdPill({
  message,
  durationMs = OSD_DURATION_MS,
  position = "top",
  onDismiss,
  className,
}: PlayerOsdPillProps) {
  const [displayed, setDisplayed] = useState<PlayerOsdMessage | null>(message);
  const [visible, setVisible] = useState(!!message);
  const hoveredRef = useRef(false);
  const dismissTimer = useRef<number | undefined>(undefined);
  const exitTimer = useRef<number | undefined>(undefined);
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  const clearTimers = () => {
    window.clearTimeout(dismissTimer.current);
    window.clearTimeout(exitTimer.current);
    dismissTimer.current = undefined;
    exitTimer.current = undefined;
  };

  const scheduleHide = (delay: number) => {
    window.clearTimeout(dismissTimer.current);
    window.clearTimeout(exitTimer.current);
    dismissTimer.current = undefined;
    exitTimer.current = undefined;
    if (delay <= 0) return;
    dismissTimer.current = window.setTimeout(() => {
      dismissTimer.current = undefined;
      setVisible(false);
      onDismissRef.current?.();
      exitTimer.current = window.setTimeout(() => {
        exitTimer.current = undefined;
        setDisplayed(null);
      }, OSD_EXIT_MS);
    }, delay);
  };

  useEffect(() => {
    clearTimers();
    if (!message) {
      setVisible(false);
      exitTimer.current = window.setTimeout(() => {
        exitTimer.current = undefined;
        setDisplayed(null);
      }, OSD_EXIT_MS);
      return clearTimers;
    }
    setDisplayed(message);
    setVisible(true);
    if (!hoveredRef.current) scheduleHide(durationMs);
    return clearTimers;
  }, [message, durationMs]);

  if (!displayed) return null;

  const hasAction = !!displayed.action;

  return (
    <div
      className={className ? `pl-osd-wrap ${className}` : "pl-osd-wrap"}
      data-position={position}
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <div
        className="pl-osd-pill"
        data-visible={visible ? "true" : "false"}
        data-kind={displayed.kind}
        onPointerEnter={() => {
          if (!hasAction) return;
          hoveredRef.current = true;
          clearTimers();
        }}
        onPointerLeave={() => {
          if (!hoveredRef.current) return;
          hoveredRef.current = false;
          if (visible) scheduleHide(durationMs);
        }}
      >
        <span className="pl-osd-text tabular">
          <span className="pl-osd-label">{displayed.label}</span>
          {displayed.detail ? (
            <>
              {" "}
              <span className="pl-osd-detail">{displayed.detail}</span>
            </>
          ) : null}
        </span>
        {displayed.action && (
          <button
            type="button"
            className="pl-osd-action"
            aria-label={displayed.action.ariaLabel ?? displayed.action.label}
            onClick={(e) => {
              e.stopPropagation();
              hoveredRef.current = false;
              displayed.action?.onClick();
            }}
          >
            <Reset size={12} />
            {displayed.action.label}
          </button>
        )}
      </div>
    </div>
  );
}
