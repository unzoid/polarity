import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { appWindow } from "../../lib/platform";
import { watch } from "../../lib/playback/watchLog";

export const PAUSED_HIDE_MS = 5000;

export function usePlayerChrome(hideAfter: number, paused = false) {
  const [chrome, setChrome] = useState({ visible: true, instant: false });
  const visibleRef = useRef(true);
  visibleRef.current = chrome.visible;
  const hideTimer = useRef<number>(undefined);
  const overControls = useRef(false);
  const wait = useRef(hideAfter);
  const why = useRef("opened");
  wait.current = paused ? Math.max(PAUSED_HIDE_MS, hideAfter) : hideAfter;

  const arm = useCallback(() => {
    window.clearTimeout(hideTimer.current);
    hideTimer.current = window.setTimeout(() => {
      why.current = "time";
      if (!overControls.current) setChrome((c) => (c.visible ? { visible: false, instant: false } : c));
    }, wait.current);
  }, []);

  const poke = useCallback((instant = false, reason = "pointer") => {
    why.current = reason;
    setChrome((c) => (c.visible && c.instant === instant ? c : { visible: true, instant }));
    arm();
  }, [arm]);

  const controlHover = useMemo(() => ({
    onPointerEnter: (e: { pointerType?: string }) => { if (e.pointerType !== "touch" && visibleRef.current) overControls.current = true; },
    onPointerLeave: () => { if (!overControls.current) return; overControls.current = false; if (visibleRef.current) arm(); },
  }), [arm]);

  useEffect(() => {
    if (paused) {
      why.current = "paused";
      setChrome((c) => (c.visible ? c : { visible: true, instant: false }));
    }
    arm();
  }, [paused, arm]);

  const hide = useCallback((reason = "hidden") => {
    why.current = reason;
    window.clearTimeout(hideTimer.current);
    overControls.current = false;
    setChrome((c) => (!c.visible && !c.instant ? c : { visible: false, instant: false }));
  }, []);

  useEffect(() => {
    const away = () => hide("left the window");
    const onVis = () => document.hidden && away();
    const root = document.documentElement;
    window.addEventListener("blur", away);
    document.addEventListener("visibilitychange", onVis);
    root.addEventListener("mouseleave", away);
    const unlisten = appWindow.onFocusChanged((focused) => !focused && away());
    return () => {
      window.clearTimeout(hideTimer.current);
      window.removeEventListener("blur", away);
      document.removeEventListener("visibilitychange", onVis);
      root.removeEventListener("mouseleave", away);
      void unlisten.then((f) => f());
    };
  }, [hide]);

  useEffect(() => watch(`controls ${chrome.visible ? "shown" : "hidden"}: ${why.current}`), [chrome.visible]);
  return { chrome, poke, hide, overControls, controlHover };
}
