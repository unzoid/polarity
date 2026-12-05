import { useEffect, useRef } from "react";
import { recordPlayedThrough, recordStart, recordThroughput, type SourceKind } from "../../lib/playback";
import { isMpv, type MediaLike } from "./mpvMedia";

export function useSourceRecord(kind: SourceKind, resolving: boolean, started: boolean, finished: boolean, attemptKey?: unknown) {
  const tried = useRef({ at: 0, started: false, through: false });
  const kindRef = useRef(kind);
  kindRef.current = kind;
  useEffect(() => { if (resolving) tried.current = { at: performance.now(), started: false, through: false }; }, [resolving, attemptKey]);
  useEffect(() => {
    const t = tried.current;
    if (started && !t.started && t.at) { t.started = true; recordStart(kindRef.current, performance.now() - t.at); }
  }, [started]);
  useEffect(() => {
    const t = tried.current;
    if (finished && t.started && !t.through) { t.through = true; recordPlayedThrough(kindRef.current); }
  }, [finished]);
}

const SAMPLE_MS = 5000;
const MIN_SAMPLES = 3;

export function useThroughput(media: MediaLike | null, playing: boolean, enabled: boolean) {
  const samples = useRef<number[]>([]);
  useEffect(() => {
    if (!media || !isMpv(media) || !playing || !enabled) return;
    const id = window.setInterval(() => {
      void Promise.all([media.command("get_property", "cache-speed"), media.command("get_property", "demuxer-cache-idle").catch(() => false)])
        .then(([v, idle]) => { if (idle !== true && typeof v === "number" && v > 0) samples.current.push((v * 8) / 1e6); })
        .catch(() => {});
    }, SAMPLE_MS);
    return () => window.clearInterval(id);
  }, [media, playing, enabled]);
  useEffect(() => () => {
    const s = samples.current.sort((a, b) => a - b);
    samples.current = [];
    if (s.length >= MIN_SAMPLES) recordThroughput(s[Math.floor(s.length * 0.75)]);
  }, [media]);
}
