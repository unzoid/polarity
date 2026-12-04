import { useEffect, useState } from "react";
import { isTvMode } from "../../tv/tvMode";

export function useKeyboardFocus(): boolean {
  const [keyboard, setKeyboard] = useState(isTvMode);
  useEffect(() => {
    if (isTvMode()) return;
    let byKey = false;
    const onKey = () => (byKey = true);
    const onPointer = () => { byKey = false; setKeyboard(false); };
    const onFocus = () => byKey && setKeyboard(true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onPointer, true);
    window.addEventListener("focusin", onFocus, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onPointer, true);
      window.removeEventListener("focusin", onFocus, true);
    };
  }, []);
  return keyboard;
}
