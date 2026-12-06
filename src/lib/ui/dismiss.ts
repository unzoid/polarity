import { useEffect, useRef } from "react";
import { createListeners } from "../store";

type Entry = { dismiss: () => void };
type EscapeEvent = Pick<KeyboardEvent, "key" | "defaultPrevented" | "isComposing" | "preventDefault" | "stopPropagation"> & {
  stopImmediatePropagation?: () => void;
};

const stack: Entry[] = [];
const depth = createListeners();
const dismissed = createListeners();

export function pushDismiss(dismiss: () => void): () => void {
  const entry: Entry = { dismiss };
  stack.push(entry);
  install();
  depth.emit();
  return () => {
    const i = stack.lastIndexOf(entry);
    if (i < 0) return;
    stack.splice(i, 1);
    depth.emit();
  };
}

export const dismissDepth = () => stack.length;
export const onDismissDepth = depth.subscribe;
export const onDismissed = dismissed.subscribe;

export function dismissTop(): boolean {
  const top = stack[stack.length - 1];
  if (!top) return false;
  top.dismiss();
  dismissed.emit();
  return true;
}

export function handleDismissKey(e: EscapeEvent): boolean {
  if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || !stack.length) return false;
  e.preventDefault();
  e.stopPropagation();
  e.stopImmediatePropagation?.();
  return dismissTop();
}

let installed = false;
function install() {
  if (installed || typeof document === "undefined") return;
  installed = true;
  document.addEventListener("keydown", handleDismissKey);
}

// Install eagerly at module load so dismiss layers always run ahead of lazy @ui-sdk/core document listeners.
install();

export function useDismiss(active: boolean, onDismiss: () => void) {
  const latest = useRef(onDismiss);
  latest.current = onDismiss;
  useEffect(() => {
    if (!active) return;
    return pushDismiss(() => latest.current());
  }, [active]);
}
