import { on } from "../../lib/platform";
import { useCallback, useRef, useState } from "react";
import { describeProbe, redact, type ProbeEvent, type StartStage, type StartStep, type StepTone } from "../../lib/playback";

const MAX_STEPS = 200;
const SAME_STEP_MS = 250;

export type LogStep = (text: string, tone?: StepTone, stage?: StartStage, key?: string) => void;

export function useStartLog() {
  const t0 = useRef(performance.now());
  const keyOfLast = useRef<string | undefined>(undefined);
  const lastSaid = useRef(new Map<string, number>());
  const [steps, setSteps] = useState<StartStep[]>([]);
  const add = useCallback<LogStep>((text, tone = "info", stage, key) => {
    const now = performance.now();
    const said = `${tone}|${stage}|${text}`;
    const before = lastSaid.current.get(said);
    lastSaid.current.set(said, now);
    if (key == null && before !== undefined && now - before < SAME_STEP_MS) return;
    const step = { at: now - t0.current, text: redact(text), tone, stage };
    const replace = key != null && keyOfLast.current === key;
    keyOfLast.current = key;
    setSteps((s) => (replace ? [...s.slice(0, -1), step] : s.length >= MAX_STEPS ? s : [...s, step]));
  }, []);
  return { steps, add };
}

let probeIds = 0;
export const nextProbeId = () => ++probeIds;
export const listenProbe = (id: number, handler: (e: ProbeEvent) => void) =>
  on<{ id: number; event: ProbeEvent }>("player://probe", (p) => { if (p.id === id) handler(p.event); });
export const probeStep = (e: ProbeEvent): Parameters<LogStep> => {
  const { text, tone, stage } = describeProbe(e);
  return [text, tone, stage];
};
