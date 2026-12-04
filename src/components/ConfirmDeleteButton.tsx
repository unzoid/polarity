import { useEffect, useState, type ButtonHTMLAttributes } from "react";
import { warnFailed } from "../lib/errors";
import { anchorOf, nativeDialogsAvailable, showNativeDialog } from "../lib/platform";
import { iconLength } from "./icons";
import { IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

const DISARM_AFTER = 3000;

export function useConfirmDelete(onConfirm: () => void, action = "Delete") {
  const [armed, setArmed] = useState(false);

  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), DISARM_AFTER);
    return () => window.clearTimeout(t);
  }, [armed]);

  const props: ButtonHTMLAttributes<HTMLButtonElement> & { "data-armed"?: true } = {
    "data-armed": armed || undefined,
    onClick: (e) => {
      if (!nativeDialogsAvailable) return armed ? onConfirm() : setArmed(true);
      showNativeDialog({
        kind: "sheet",
        actions: [{ id: "delete", label: action, style: "destructive" }, { id: "cancel", label: "Cancel", style: "cancel" }],
        anchor: anchorOf(e.currentTarget),
      })
        .then((picked) => picked === "delete" && onConfirm())
        .catch(warnFailed("delete confirmation"));
    },
    onBlur: () => setArmed(false),
    onKeyDown: (e) => {
      if (e.key === "Escape" && armed) {
        e.stopPropagation();
        setArmed(false);
      }
    },
  };
  return { armed, props };
}

export function ConfirmDeleteButton({ label, onConfirm, className = "" }: { label: string; onConfirm: () => void; className?: string }) {
  const { armed, props } = useConfirmDelete(onConfirm, `Delete ${label[0].toUpperCase()}${label.slice(1)}`);
  return (
    <Tip content={armed ? "Click again to delete" : `Delete ${label}`} closeOnPress={false} side="top">
      <IconButton
        className={className ? `confirm-delete quiet-btn ${className}` : "confirm-delete quiet-btn"}
        label={armed ? `Click again to delete ${label}` : `Delete ${label}`}
        {...props}
      >
        <TrashLid />
      </IconButton>
    </Tip>
  );
}

export function TrashLid({ size = 18 }: { size?: number }) {
  return (
    <svg width={iconLength(size)} height={iconLength(size)} viewBox="0 0 20 20" fill="currentColor" aria-hidden className="confirm-delete-icon">
      <g className="confirm-delete-lid">
        <path d="M7.5 4.75v-1c0-.69.56-1.25 1.25-1.25h2.5c.69 0 1.25.56 1.25 1.25v1" fill="none" stroke="currentColor" strokeWidth="1.5" />
        <rect x="2.75" y="4.5" width="14.5" height="1.75" rx="0.875" />
      </g>
      <path
        fillRule="evenodd"
        d="M4.6 7.5h10.8l-.78 8.66A2 2 0 0 1 12.63 18H7.37a2 2 0 0 1-1.99-1.84L4.6 7.5ZM8 10.25a.75.75 0 0 1 .75.75v4a.75.75 0 0 1-1.5 0v-4a.75.75 0 0 1 .75-.75Zm4 0a.75.75 0 0 1 .75.75v4a.75.75 0 0 1-1.5 0v-4a.75.75 0 0 1 .75-.75Z"
      />
    </svg>
  );
}
