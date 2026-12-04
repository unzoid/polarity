/** Holds a TV sign-in code arriving via QR/deep link until Settings → Account consumes it. */
import { useEffect, useRef } from "react";
import { createListeners } from "../store";
import { isTvCode, normalizeTvCode } from "./tvSignIn";

let pending: string | null = null;
const listeners = createListeners();

export const offerTvCode = (code: string) => { if (isTvCode(code)) { pending = normalizeTvCode(code); listeners.emit(); } };
export const hasTvCode = () => pending !== null;
export const takeTvCode = (): string | null => { const code = pending; pending = null; return code; };

export function useLinkedTvCode(onCode: (code: string) => void) {
  const latest = useRef(onCode);
  latest.current = onCode;
  useEffect(() => {
    const take = () => { const code = takeTvCode(); if (code) latest.current(code); };
    take();
    return listeners.subscribe(take);
  }, []);
}
