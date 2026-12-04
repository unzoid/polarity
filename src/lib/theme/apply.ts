import { useSyncExternalStore } from "react";
import { accentForeground, accentSpectrum, baseFor, DARK_BASE, type ColorScheme } from "./themes";

function reducedMotion(root: HTMLElement) {
  const setting = root.dataset.reduceMotion;
  if (setting === "on") return true;
  if (setting === "off") return false;
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function applyAccent(accent: string, scheme: ColorScheme, root: HTMLElement = document.documentElement): void {
  const [sp1, sp2, sp3] = accentSpectrum(accent);
  const apply = () => {
    const props: Record<string, string> = {
      "--accent": accent, "--accent-fg": accentForeground(accent),
      "--accent-sp-1": sp1, "--accent-sp-2": sp2, "--accent-sp-3": sp3,
      "--theme-base": baseFor(scheme), "--theme-base-dark": DARK_BASE, "--theme-tint": "0%",
    };
    for (const [k, v] of Object.entries(props)) root.style.setProperty(k, v);
    root.dataset.scheme = scheme;
    document.querySelector('meta[name="theme-color"]')?.setAttribute("content", baseFor(scheme));
  };
  const switching = !!root.dataset.scheme && root.dataset.scheme !== scheme && root === document.documentElement;
  const start = (document as Document & { startViewTransition?: (update: () => void) => unknown }).startViewTransition;
  if (switching && start && !reducedMotion(root)) start.call(document, apply);
  else apply();
}

export const schemeStyle = (accent: string, scheme: ColorScheme): Record<string, string> => ({
  "--accent": accent, "--accent-fg": accentForeground(accent), "--theme-base": baseFor(scheme), "--theme-tint": "0%",
});

const LIGHT_QUERY = "(prefers-color-scheme: light)";
const lightListeners = new Set<() => void>();
let lightMedia: MediaQueryList | null | undefined;
let lightValue = false;

function onLightChange() {
  const next = lightMedia?.matches ?? false;
  if (next === lightValue) return;
  lightValue = next;
  lightListeners.forEach((l) => l());
}

function ensureLightMedia() {
  if (lightMedia !== undefined) return lightMedia;
  lightMedia = typeof matchMedia === "function" ? matchMedia(LIGHT_QUERY) : null;
  lightValue = lightMedia?.matches ?? false;
  return lightMedia;
}

function subscribeLight(listener: () => void) {
  const m = ensureLightMedia();
  if (lightListeners.size === 0) {
    lightValue = m?.matches ?? false;
    m?.addEventListener("change", onLightChange);
  }
  lightListeners.add(listener);
  return () => {
    lightListeners.delete(listener);
    if (lightListeners.size === 0) m?.removeEventListener("change", onLightChange);
  };
}

function getSystemPrefersLight(): boolean {
  const m = ensureLightMedia();
  if (lightListeners.size === 0) lightValue = m?.matches ?? false;
  return lightValue;
}

const getServerLight = () => false;

/** Whether the system is in light mode, kept up to date via a single shared MediaQueryList listener. */
export const useSystemPrefersLight = (): boolean => useSyncExternalStore(subscribeLight, getSystemPrefersLight, getServerLight);

const schemeListeners = new Set<() => void>();
let schemeObserver: MutationObserver | null = null;
const readAppliedScheme = (): "light" | "dark" =>
  typeof document !== "undefined" && document.documentElement.dataset.scheme === "light" ? "light" : "dark";
let appliedScheme: "light" | "dark" = readAppliedScheme();

function syncAppliedScheme() {
  const next = readAppliedScheme();
  if (next === appliedScheme) return;
  appliedScheme = next;
  schemeListeners.forEach((l) => l());
}

function subscribeAppliedScheme(listener: () => void) {
  if (schemeListeners.size === 0 && typeof document !== "undefined" && typeof MutationObserver !== "undefined") {
    appliedScheme = readAppliedScheme();
    schemeObserver = new MutationObserver(syncAppliedScheme);
    schemeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-scheme"] });
  }
  schemeListeners.add(listener);
  return () => {
    schemeListeners.delete(listener);
    if (schemeListeners.size === 0 && schemeObserver) {
      schemeObserver.disconnect();
      schemeObserver = null;
    }
  };
}

function getAppliedScheme(): "light" | "dark" {
  if (!schemeObserver) appliedScheme = readAppliedScheme();
  return appliedScheme;
}

const getServerScheme = (): "light" | "dark" => "dark";

/** The colour scheme on the page now (`data-scheme`, light or dark), kept up to date via a single shared MutationObserver. */
export const useAppliedScheme = (): "light" | "dark" => useSyncExternalStore(subscribeAppliedScheme, getAppliedScheme, getServerScheme);
