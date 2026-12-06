import { createContext, useContext, useEffect, type RefObject } from "react";
import { useDismiss } from "../lib/ui";
import { focusWhenReady, landingIn } from "./spatial";

/** Whether this screen is the one on top (not under a pushed page, the player, or the menu). */
export const PageActive = createContext(true);
export const usePageActive = () => useContext(PageActive);

/**
 * While `active`, Back (Esc, Backspace, B) runs `handler` instead of leaving the page. A layer on the one
 * dismiss stack (lib/ui/dismiss.ts), so TV panels and the app's sheets and overlays close in the order they
 * opened.
 */
export const useBack = useDismiss;

/** Whether a panel or menu is in its exit transition: focus leaves it at once, before unmount. */
export const PanelLeaving = createContext(false);

/**
 * For panels and menus: take focus when opened, and hand it back to whatever
 * opened them when closed, so Back lands you where you were.
 */
export function useFocusTrap(ref: RefObject<HTMLElement | null>, active = true) {
  const leaving = useContext(PanelLeaving);
  const trapped = active && !leaving;
  useEffect(() => {
    if (!trapped) return;
    const opener = document.activeElement;
    const el = ref.current;
    if (el && !landingIn(el)) el.focus({ preventScroll: true });
    const cancel = focusWhenReady(el);
    return () => {
      cancel();
      if (opener instanceof HTMLElement && opener.isConnected && !opener.closest("[inert]")) {
        opener.focus({ preventScroll: true });
      }
    };
  }, [ref, trapped]);
}
