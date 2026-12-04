import { useEffect, useRef, type RefObject } from "react";
import { warnFailed } from "../lib/errors";
import { nativeBackAvailable, onNativeBack, setNativeBack } from "../lib/platform";

type Holder = { el: RefObject<HTMLElement | null>; shown: boolean; history: string[]; onBack: (steps: number) => void };
const holders: Holder[] = [];
let listening = false;
let swipe = false;
const top = () => holders.findLast((h) => h.shown);

function restingRect(el: HTMLElement) {
  const r = el.getBoundingClientRect();
  const margin = el.classList.contains("navbar-back") ? parseFloat(getComputedStyle(el).marginLeft) || 0 : 0;
  return { x: r.x - margin, y: r.y, width: r.width, height: r.height };
}

function sync() {
  const holder = top();
  const el = holder?.el.current;
  const rect = el && el.getBoundingClientRect().width > 0 ? restingRect(el) : null;
  setNativeBack({ shown: !!rect, rect, history: holder?.history ?? [], swipe }).catch(warnFailed("back button"));
}

export function useNativeSwipe(on: boolean) {
  useEffect(() => {
    if (!nativeBackAvailable || swipe === on) return;
    swipe = on;
    sync();
  }, [on]);
}

export function useNativeBack(button: RefObject<HTMLElement | null>, shown: boolean, history: string[], onBack: (steps: number) => void): boolean {
  const holder = useRef<Holder>({ el: button, shown: false, history: [], onBack });
  Object.assign(holder.current, { shown, history, onBack });
  const key = JSON.stringify([shown, history]);

  useEffect(() => {
    if (!nativeBackAvailable) return;
    const h = holder.current;
    holders.push(h);
    if (!listening) {
      listening = true;
      void onNativeBack((steps) => top()?.onBack(steps));
    }
    const ro = new ResizeObserver(sync);
    if (button.current) ro.observe(button.current);
    window.addEventListener("resize", sync);
    return () => {
      holders.splice(holders.indexOf(h), 1);
      ro.disconnect();
      window.removeEventListener("resize", sync);
      sync();
    };
  }, [button]);

  useEffect(() => {
    if (!nativeBackAvailable) return;
    sync();
    const later = [350, 700].map((ms) => window.setTimeout(sync, ms));
    return () => later.forEach(clearTimeout);
  }, [key]);

  return nativeBackAvailable && shown;
}
