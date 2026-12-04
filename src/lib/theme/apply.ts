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

const media = () => (typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: light)") : null);

export const useSystemPrefersLight = (): boolean =>
  useSyncExternalStore(
    (changed) => {
      const m = media();
      m?.addEventListener("change", changed);
      return () => m?.removeEventListener("change", changed);
    },
    () => media()?.matches ?? false,
    () => false,
  );

export const useAppliedScheme = (): "light" | "dark" =>
  useSyncExternalStore(
    (changed) => {
      const watch = new MutationObserver(changed);
      watch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-scheme"] });
      return () => watch.disconnect();
    },
    () => (document.documentElement.dataset.scheme === "light" ? "light" : "dark"),
    () => "dark",
  );
