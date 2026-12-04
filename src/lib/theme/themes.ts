import type { CustomTheme, Settings } from "../types";

export const DARK_BASE = "#0a0a0a";
export const LIGHT_BASE = "#f4f4f6";
export const ACCENT_THEME = "accent";

export const ACCENTS = [
  { value: "#5E5CE6", label: "Indigo" },
  { value: "#0A84FF", label: "Blue" },
  { value: "#64D2FF", label: "Teal" },
  { value: "#30D158", label: "Green" },
  { value: "#FFD60A", label: "Yellow" },
  { value: "#FF9F0A", label: "Orange" },
  { value: "#FF453A", label: "Red" },
  { value: "#FF375F", label: "Pink" },
  { value: "#BF5AF2", label: "Purple" },
  { value: "#8E8E93", label: "Graphite" },
] as const;

export const DEFAULT_ACCENT = ACCENTS[0].value;

const THEME_ACCENTS: Record<string, string> = {
  polar: "#5E5CE6", oled: "#5E5CE6", graphite: "#8E8E93", midnight: "#0A84FF", iris: "#BF5AF2", rose: "#FF375F",
  ember: "#FF9F0A", dune: "#E3B26A", grove: "#30D158", moss: "#A3C44A", tide: "#64D2FF", ink: "#FF6B5E",
};
const BEFORE_THEMES = new Set(["dark", "black"]);
const OLD_DEFAULT_ACCENT = "#0A84FF";

type AccentSettings = Pick<Settings, "theme" | "accentColor"> & { customThemes?: CustomTheme[] | null };
const HEX = /^#[0-9a-f]{6}$/i;
const valid = (hex: unknown): hex is string => typeof hex === "string" && HEX.test(hex);

export function resolveAccent(s: AccentSettings): string {
  if (s.theme === ACCENT_THEME) return valid(s.accentColor) ? s.accentColor.toUpperCase() : DEFAULT_ACCENT;
  if (Object.hasOwn(THEME_ACCENTS, s.theme)) return THEME_ACCENTS[s.theme];
  if (typeof s.theme === "string" && s.theme.startsWith("custom:")) {
    const mine = (s.customThemes ?? []).find((t) => `custom:${t?.id}` === s.theme);
    if (valid(mine?.accent)) return mine.accent.toUpperCase();
  }
  if (BEFORE_THEMES.has(s.theme) && valid(s.accentColor) && s.accentColor.toUpperCase() !== OLD_DEFAULT_ACCENT) return s.accentColor.toUpperCase();
  return DEFAULT_ACCENT;
}

export const accentName = (accent: string) => ACCENTS.find((a) => a.value === accent.toUpperCase())?.label ?? "Custom";

function channels(hex: string): [number, number, number] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

export function accentForeground(accent: string): string {
  const [r, g, b] = channels(accent);
  return (0.299 * r + 0.587 * g + 0.114 * b) / 255 > 0.62 ? "#0b0b0b" : "#fff";
}

const ACCENT_SPECTRA: Record<string, readonly [string, string, string]> = {
  "#5E5CE6": ["#4F7BFF", "#6E6BFF", "#A47BFF"],
  "#0A84FF": ["#1EC8FF", "#0A84FF", "#637BFF"],
  "#64D2FF": ["#22D3EE", "#64D2FF", "#38BDF8"],
  "#30D158": ["#059669", "#30D158", "#34D399"],
  "#FFD60A": ["#F59E0B", "#FFD60A", "#FDE047"],
  "#FF9F0A": ["#F97316", "#FF9F0A", "#FBBF24"],
  "#FF453A": ["#F43F5E", "#FF453A", "#FB7185"],
  "#FF375F": ["#D946EF", "#FF375F", "#FB7185"],
  "#BF5AF2": ["#818CF8", "#BF5AF2", "#E879F9"],
  "#8E8E93": ["#64748B", "#94A3B8", "#CBD5E1"],
};

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  const h = max === r ? (g - b) / d + (g < b ? 6 : 0) : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h * 60, s, l];
}

const hslToCss = (h: number, s: number, l: number) =>
  `hsl(${Math.round(((h % 360) + 360) % 360)} ${Math.round(Math.min(1, Math.max(0, s)) * 100)}% ${Math.round(Math.min(1, Math.max(0, l)) * 100)}%)`;

export function accentSpectrum(accent: string): readonly [string, string, string] {
  const key = accent.toUpperCase();
  if (Object.hasOwn(ACCENT_SPECTRA, key)) return ACCENT_SPECTRA[key];
  if (!valid(accent)) return ACCENT_SPECTRA[DEFAULT_ACCENT];
  const [h, s, l] = rgbToHsl(...channels(accent));
  if (s < 0.14) return ACCENT_SPECTRA["#8E8E93"];
  const sat = Math.min(0.92, Math.max(0.68, s));
  const midL = Math.min(0.62, Math.max(0.5, l));
  let h1 = h - 18, h3 = h + 18;
  if (h >= 82 && h <= 168) { const base = Math.max(138, h); h1 = base + 12; h3 = base + 26; }
  else if (h >= 40 && h < 82) { h1 = Math.max(28, h - 14); h3 = Math.min(54, h + 4); }
  else if (h >= 315 || h < 12) { h1 = h - 22; h3 = h + 10; }
  return [hslToCss(h1, sat, Math.max(0.44, midL - 0.04)), hslToCss(h, sat, midL), hslToCss(h3, sat, Math.min(0.68, midL + 0.08))];
}

export type ColorScheme = "dark" | "light";
export type ColorSchemeSetting = ColorScheme | "system";
export const baseFor = (scheme: ColorScheme) => (scheme === "dark" ? DARK_BASE : LIGHT_BASE);
export const resolveScheme = (setting: string | undefined, systemPrefersLight: boolean): ColorScheme =>
  setting === "light" ? "light" : setting === "system" ? (systemPrefersLight ? "light" : "dark") : "dark";
