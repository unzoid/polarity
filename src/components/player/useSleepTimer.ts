import { useEffect, useState } from "react";
import type { MediaLike } from "./mpvMedia";
import { extendSleep, FADE_MS, sleepDone, sleepGain, sleepLeft, sleepWarns, startSleep, type SleepChoice, type SleepTimer } from "../../lib/playback/sleepTimer";

export function useSleepTimer(media: MediaLike | null) {
  const [choice, setChoice] = useState<SleepChoice>("off");
  const [timer, setTimer] = useState<SleepTimer | null>(null);
  const [asleep, setAsleep] = useState(false);
  const [now, setNow] = useState(() => Date.now());

  const left = timer && media ? sleepLeft(timer, now, media.duration - media.currentTime, media.playbackRate) : null;
  const fading = left != null && left < FADE_MS + 1000;

  useEffect(() => {
    if (!timer) return;
    setNow(Date.now());
    const t = window.setInterval(() => setNow(Date.now()), fading ? 250 : 1000);
    return () => window.clearInterval(t);
  }, [timer, fading]);

  const fallAsleep = () => { setTimer(null); setChoice("off"); setAsleep(true); };
  useEffect(() => { if (timer && sleepDone(left)) fallAsleep(); }, [timer, left]);
  useEffect(() => {
    if (!media || timer?.kind !== "episode") return;
    media.addEventListener("ended", fallAsleep);
    return () => media.removeEventListener("ended", fallAsleep);
  }, [media, timer]);

  return {
    choice, left, gain: sleepGain(left), warning: sleepWarns(left), asleep,
    set(next: SleepChoice) { setChoice(next); setTimer(startSleep(next, Date.now())); setAsleep(false); },
    extend() {
      if (!timer) return;
      const t = Date.now();
      setTimer(extendSleep(timer, t, left));
      if (timer.kind === "episode") setChoice("15");
      setNow(t);
    },
    cancel() { setTimer(null); setChoice("off"); },
    wake() { setAsleep(false); },
  };
}
