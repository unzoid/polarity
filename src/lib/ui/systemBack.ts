import { useEffect, useRef } from "react";
import { onSystemBack, type BackDrag } from "../platform/back";
import { isTextField } from "./keyboard";

export type Where = { open: boolean; pushed: number; atHome: boolean; swipe?: boolean };

export function systemBackAction({ open, pushed, atHome, swipe }: Where): "escape" | "home" | "leave" | "none" {
  if (open || pushed > 0) return "escape";
  return swipe ? "none" : atHome ? "leave" : "home";
}

export function pressEscape(doc: Document = document) {
  let target: Element | null = doc.activeElement;
  if (isTextField(target)) { target.blur(); target = null; }
  (target ?? doc.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
}

export function useSystemBack(handler: () => void, drag?: () => BackDrag | undefined) {
  const latest = useRef({ handler, drag });
  latest.current = { handler, drag };
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void onSystemBack(() => latest.current.handler(), () => latest.current.drag?.()).then((u) => (gone ? u() : (off = u)));
    return () => { gone = true; off?.(); };
  }, []);
}
