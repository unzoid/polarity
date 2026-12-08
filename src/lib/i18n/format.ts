import { LruMap } from "../lru";
import { ISO3 } from "../playback/languages";
import { getLocale } from "./index";

const dateFmtCache = new LruMap<string, Intl.DateTimeFormat>(32);
const relativeFmtCache = new LruMap<string, Intl.RelativeTimeFormat>(32);
const numberFmtCache = new LruMap<string, Intl.NumberFormat>(32);
const displayNamesCache = new LruMap<string, Intl.DisplayNames>(32);

const DEFAULT_DATE_OPTIONS: Intl.DateTimeFormatOptions = {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
};

const SHORT_DATE_OPTIONS: Intl.DateTimeFormatOptions = {
  month: "short",
  day: "numeric",
  timeZone: "UTC",
};

function optionsKey(options?: Record<string, unknown>): string {
  if (!options) return "";
  return Object.keys(options)
    .sort()
    .map((k) => `${k}=${String(options[k])}`)
    .join("&");
}

function toTimestamp(input: Date | number | string | null | undefined): number | null {
  if (input == null || input === "") return null;
  const ts = input instanceof Date ? input.getTime() : typeof input === "number" ? input : Date.parse(input);
  return Number.isNaN(ts) ? null : ts;
}

function getDateFormatter(locale: string, options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = `${locale}|${optionsKey(options as Record<string, unknown>)}`;
  let fmt = dateFmtCache.get(key);
  if (!fmt) {
    fmt = new Intl.DateTimeFormat(locale, options);
    dateFmtCache.set(key, fmt);
  }
  return fmt;
}

function getRelativeFormatter(locale: string, options: Intl.RelativeTimeFormatOptions): Intl.RelativeTimeFormat {
  const key = `${locale}|${optionsKey(options as Record<string, unknown>)}`;
  let fmt = relativeFmtCache.get(key);
  if (!fmt) {
    fmt = new Intl.RelativeTimeFormat(locale, options);
    relativeFmtCache.set(key, fmt);
  }
  return fmt;
}

function getNumberFormatter(locale: string, options?: Intl.NumberFormatOptions): Intl.NumberFormat {
  const key = `${locale}|${optionsKey(options as Record<string, unknown> | undefined)}`;
  let fmt = numberFmtCache.get(key);
  if (!fmt) {
    fmt = new Intl.NumberFormat(locale, options);
    numberFmtCache.set(key, fmt);
  }
  return fmt;
}

function getLanguageDisplayNames(locale: string): Intl.DisplayNames {
  let dn = displayNamesCache.get(locale);
  if (!dn) {
    dn = new Intl.DisplayNames(locale, { type: "language" });
    displayNamesCache.set(locale, dn);
  }
  return dn;
}

/** Formats a date (ISO string, epoch ms, or Date) in the active UI locale. */
export function formatDate(
  input: Date | number | string | null | undefined,
  options: Intl.DateTimeFormatOptions = DEFAULT_DATE_OPTIONS,
  locale: string = getLocale(),
): string {
  const ts = toTimestamp(input);
  if (ts === null) return "";
  return getDateFormatter(locale, options).format(ts);
}

/** Formats a compact month + day date (e.g. "Mar 15") in the active UI locale. */
export function formatShortDate(
  input: Date | number | string | null | undefined,
  locale: string = getLocale(),
): string {
  const ts = toTimestamp(input);
  if (ts === null) return "";
  return getDateFormatter(locale, SHORT_DATE_OPTIONS).format(ts);
}

const RELATIVE_UNITS: readonly (readonly [Intl.RelativeTimeFormatUnit, number])[] = [
  ["year", 365 * 86_400],
  ["month", 30 * 86_400],
  ["week", 7 * 86_400],
  ["day", 86_400],
  ["hour", 3_600],
  ["minute", 60],
  ["second", 1],
];

/**
 * Formats a relative time expression in the active UI locale.
 * Accepts either `(value, unit, locale?)` or `(targetDate, now?, locale?)`.
 */
export function formatRelativeTime(value: number, unit: Intl.RelativeTimeFormatUnit, locale?: string): string;
export function formatRelativeTime(target: Date | number, now?: Date | number, locale?: string): string;
export function formatRelativeTime(
  first: Date | number,
  second?: Intl.RelativeTimeFormatUnit | Date | number,
  locale: string = getLocale(),
): string {
  const fmt = getRelativeFormatter(locale, { numeric: "auto" });
  if (typeof second === "string") {
    return fmt.format(Number(first), second);
  }
  const targetMs = first instanceof Date ? first.getTime() : first;
  const nowMs = second instanceof Date ? second.getTime() : typeof second === "number" ? second : Date.now();
  if (!Number.isFinite(targetMs) || !Number.isFinite(nowMs)) return "";
  const diffSec = Math.round((targetMs - nowMs) / 1000);
  const absSec = Math.abs(diffSec);
  for (const [unit, threshold] of RELATIVE_UNITS) {
    if (absSec >= threshold || unit === "second") {
      return fmt.format(Math.round(diffSec / threshold), unit);
    }
  }
  return fmt.format(0, "second");
}

/** Formats a number using locale-aware grouping and decimal rules. */
export function formatNumber(
  value: number,
  options?: Intl.NumberFormatOptions,
  locale: string = getLocale(),
): string {
  if (!Number.isFinite(value)) return "";
  return getNumberFormatter(locale, options).format(value);
}

/** Returns the localized display name of a BCP-47 or ISO-639-2 language code in the active UI locale. */
export function formatLanguageName(code: string | undefined, locale: string = getLocale()): string | undefined {
  if (!code || code === "und") return undefined;
  const norm = ISO3[code.toLowerCase()] ?? code;
  try {
    return getLanguageDisplayNames(locale).of(norm) ?? code;
  } catch {
    return code;
  }
}
