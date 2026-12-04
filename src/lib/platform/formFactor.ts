import { createStore } from "../store";
import { devPhoneEmulation, os as deviceOs, isIpad, type Os } from "./device";

export type FormFactor = "desktop" | "tablet" | "phone";
export type ScreenInfo = { width: number; height: number; coarse: boolean; fine: boolean };
export const PHONE_MAX = 600;

export function formFactorOf(os: Os, { width, height, coarse, fine }: ScreenInfo, ipad = false): FormFactor {
  if (os === "ios" && ipad) return "tablet";
  if (os === "android" || os === "ios") return Math.min(width, height) < PHONE_MAX ? "phone" : "tablet";
  return coarse && !fine ? "tablet" : "desktop";
}

export const isTouchOf = (os: Os, { coarse, fine }: ScreenInfo): boolean => os === "android" || os === "ios" || (coarse && !fine);
export const isCompactOf = (form: FormFactor, { width }: ScreenInfo): boolean => form !== "desktop" && width < PHONE_MAX;

const media = (q: string) => typeof matchMedia !== "undefined" && matchMedia(q).matches;
const read = (): ScreenInfo =>
  typeof window === "undefined"
    ? { width: 1280, height: 800, coarse: false, fine: true }
    : { width: window.innerWidth, height: window.innerHeight, coarse: media("(any-pointer: coarse)"), fine: media("(any-pointer: fine)") };

function measure(s: ScreenInfo) {
  if (devPhoneEmulation) return { form: "phone" as FormFactor, touch: true, compact: true };
  const form = formFactorOf(deviceOs, s, isIpad);
  return { form, touch: isTouchOf(deviceOs, s), compact: isCompactOf(form, s) };
}

const store = createStore(measure(read()));
export const formFactor = store.get;
export const onFormFactor = store.subscribe;

function update() {
  const cur = store.get();
  const next = measure(read());
  if (next.form !== cur.form || next.touch !== cur.touch || next.compact !== cur.compact) store.set(next);
}

if (typeof window !== "undefined") {
  window.addEventListener("resize", update);
  for (const q of ["(any-pointer: coarse)", "(any-pointer: fine)"]) matchMedia(q).addEventListener?.("change", update);
}
