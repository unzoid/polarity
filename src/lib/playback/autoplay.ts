import { useEffect } from "react";

let streak = 0;

export const autoplayStreak = () => streak;
export const countAutoplay = () => void (streak += 1);
export const resetAutoplay = () => void (streak = 0);

const INPUT_EVENTS = ["keydown", "pointerdown", "wheel"] as const;

export function useResetAutoplayOnInput() {
  useEffect(() => {
    for (const e of INPUT_EVENTS) window.addEventListener(e, resetAutoplay);
    return () => { for (const e of INPUT_EVENTS) window.removeEventListener(e, resetAutoplay); };
  }, []);
}
