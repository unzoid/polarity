import { createMemo, createRoot, createSignal } from "solid-js";

export type ThemePref = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

const STORAGE_KEY = "polarity:theme";
const LIGHT_META = "#FFFFFF";
const DARK_META = "#0A0A18";

function readStoredPref(): ThemePref {
  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    // Ignore storage errors (private mode / blocked storage).
  }
  return "system";
}

function readSystemDark(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

function updateMetaThemeColor(pref: ThemePref, resolved: ResolvedTheme) {
  if (typeof document === "undefined") return;
  const metas = document.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]');
  if (!metas.length) return;

  if (pref === "system") {
    for (const meta of metas) {
      const media = meta.getAttribute("media") ?? "";
      if (media.includes("dark")) meta.content = DARK_META;
      else if (media.includes("light")) meta.content = LIGHT_META;
      else meta.content = resolved === "dark" ? DARK_META : LIGHT_META;
    }
    return;
  }

  const computed = getComputedStyle(document.documentElement).getPropertyValue("--meta-theme").trim();
  const color = computed || (resolved === "dark" ? DARK_META : LIGHT_META);
  for (const meta of metas) {
    meta.content = color;
  }
}

function applyDomTheme(pref: ThemePref) {
  if (typeof document === "undefined") return;
  if (pref === "system") {
    delete document.documentElement.dataset.theme;
  } else {
    document.documentElement.dataset.theme = pref;
  }
}

const themeStore = createRoot(() => {
  const [pref, setPrefSignal] = createSignal<ThemePref>(readStoredPref());
  const [systemDark, setSystemDark] = createSignal<boolean>(readSystemDark());

  const resolved = createMemo<ResolvedTheme>(() => {
    const p = pref();
    if (p === "light" || p === "dark") return p;
    return systemDark() ? "dark" : "light";
  });

  if (typeof window !== "undefined") {
    applyDomTheme(pref());
    updateMetaThemeColor(pref(), resolved());

    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onMediaChange = (e: MediaQueryListEvent) => {
      setSystemDark(e.matches);
      updateMetaThemeColor(pref(), resolved());
    };
    mq.addEventListener("change", onMediaChange);

    window.addEventListener("storage", (e) => {
      if (e.key !== STORAGE_KEY) return;
      const nextPref: ThemePref = e.newValue === "light" || e.newValue === "dark" ? e.newValue : "system";
      setPrefSignal(nextPref);
      applyDomTheme(nextPref);
      updateMetaThemeColor(nextPref, resolved());
    });
  }

  function setThemePref(nextPref: ThemePref) {
    setPrefSignal(nextPref);
    try {
      if (nextPref === "system") localStorage.removeItem(STORAGE_KEY);
      else localStorage.setItem(STORAGE_KEY, nextPref);
    } catch {
      // Ignore storage errors.
    }
    applyDomTheme(nextPref);
    updateMetaThemeColor(nextPref, resolved());
  }

  return { pref, setThemePref };
});

/** Current appearance preference ("system" | "light" | "dark"). */
export const themePref = themeStore.pref;

/** Set appearance preference, persist to localStorage, update DOM and meta theme-color. */
export const setThemePref = themeStore.setThemePref;
