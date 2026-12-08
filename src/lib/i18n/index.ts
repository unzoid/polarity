import { useSyncExternalStore } from "react";
import {
  enBundle,
  LOCALE_LOADERS,
  RTL_LOCALES,
  SUPPORTED_LOCALES,
  type LocaleCode,
  type LocaleInfo,
  type MessageBundle,
  type MessageValue,
  type ParameterizedKey,
  type PlainKey,
  type PluralCategory,
  type TranslationKey,
  type TranslationParams,
} from "./generated";

export {
  enBundle,
  LOCALE_LOADERS,
  RTL_LOCALES,
  SUPPORTED_LOCALES,
  type LocaleCode,
  type LocaleInfo,
  type MessageBundle,
  type MessageValue,
  type ParameterizedKey,
  type PlainKey,
  type PluralCategory,
  type TranslationKey,
  type TranslationParams,
};

export type TextDirection = "ltr" | "rtl";
export type TranslateParams = Record<string, string | number>;

export interface TranslateFn {
  <K extends PlainKey>(key: K): string;
  <K extends ParameterizedKey>(key: K, params: TranslationParams[K]): string;
}

export interface LocaleSnapshot {
  readonly setting: string;
  readonly locale: LocaleCode;
  readonly dir: TextDirection;
  readonly version: number;
  readonly t: TranslateFn;
}

const DISALLOWED_RE = /^(?:he|iw)(?:[-_]|$)/i;
const PLACEHOLDER_RE = /\{([a-zA-Z_][a-zA-Z0-9_]*)\}/g;
const LOWER_TO_CODE = new Map<string, LocaleCode>(SUPPORTED_LOCALES.map((l) => [l.code.toLowerCase(), l.code]));

const bundles = new Map<LocaleCode, MessageBundle>([["en", enBundle]]);
const inFlight = new Map<LocaleCode, Promise<MessageBundle>>();
const pluralRulesCache = new Map<string, Intl.PluralRules>();
const numberFmtCache = new Map<string, Intl.NumberFormat>();
const listeners = new Set<() => void>();

let loadSeq = 0;
let snapshot: LocaleSnapshot = makeSnapshot("", "en", 0);

function directionOf(code: LocaleCode): TextDirection {
  return RTL_LOCALES.has(code) ? "rtl" : "ltr";
}

function getPluralRules(locale: string): Intl.PluralRules {
  let pr = pluralRulesCache.get(locale);
  if (!pr) {
    pr = new Intl.PluralRules(locale);
    pluralRulesCache.set(locale, pr);
  }
  return pr;
}

function getNumberFormatter(locale: string): Intl.NumberFormat {
  let nf = numberFmtCache.get(locale);
  if (!nf) {
    nf = new Intl.NumberFormat(locale);
    numberFmtCache.set(locale, nf);
  }
  return nf;
}

function matchLocaleTag(raw: string): LocaleCode | null {
  const tag = raw.trim().replaceAll("_", "-");
  if (!tag || DISALLOWED_RE.test(tag)) return null;
  const low = tag.toLowerCase();
  const exact = LOWER_TO_CODE.get(low);
  if (exact) return exact;

  const parts = low.split("-");
  const base = parts[0]!;
  if (base === "zh") {
    if (parts.includes("hant") || parts.includes("tw") || parts.includes("hk") || parts.includes("mo")) {
      return "zh-Hant";
    }
    return "zh-Hans";
  }
  if (base === "pt") return "pt-BR";
  if (base === "no" || base === "nb" || base === "nn") return "nb";
  if (base === "in") return "id";

  return LOWER_TO_CODE.get(base) ?? null;
}

function systemLanguages(): readonly string[] {
  if (typeof navigator === "undefined") return [];
  if (Array.isArray(navigator.languages) && navigator.languages.length > 0) return navigator.languages;
  return navigator.language ? [navigator.language] : [];
}

/** Resolves a `displayLanguage` setting (`""` = OS locale) to one of the 25 supported locales. */
export function resolveLocale(displayLanguage: string, preferredLanguages?: readonly string[]): LocaleCode {
  if (displayLanguage && displayLanguage.trim().length > 0) {
    return matchLocaleTag(displayLanguage) ?? "en";
  }
  const prefs = preferredLanguages ?? systemLanguages();
  for (const tag of prefs) {
    const matched = matchLocaleTag(tag);
    if (matched) return matched;
  }
  return "en";
}

function applyDocumentAttrs(locale: LocaleCode, dir: TextDirection): void {
  if (typeof document === "undefined" || !document.documentElement) return;
  document.documentElement.lang = locale;
  document.documentElement.dir = dir;
}

function formatMessage(
  key: string,
  params: TranslateParams | undefined,
  locale: LocaleCode,
  activeBundle: MessageBundle | undefined,
): string {
  const fromActive = activeBundle?.[key];
  const entry = fromActive ?? (enBundle as MessageBundle)[key];
  if (entry === undefined) return key;

  let template: string;
  if (typeof entry === "string") {
    template = entry;
  } else {
    const countVal =
      typeof params?.count === "number"
        ? params.count
        : Object.values(params ?? {}).find((v): v is number => typeof v === "number") ?? 0;
    const ruleLocale = fromActive !== undefined ? locale : "en";
    const category = getPluralRules(ruleLocale).select(countVal) as PluralCategory;
    template = entry[category] ?? entry.other;
  }

  if (!params) return template;
  const nf = getNumberFormatter(locale);
  return template.replace(PLACEHOLDER_RE, (full, name: string) => {
    const val = params[name];
    if (val === undefined) return full;
    return typeof val === "number" ? nf.format(val) : String(val);
  });
}

function makeSnapshot(setting: string, locale: LocaleCode, version: number): LocaleSnapshot {
  const dir = directionOf(locale);
  const activeBundle = bundles.get(locale);
  const boundT = ((key: string, params?: TranslateParams) =>
    formatMessage(key, params, locale, activeBundle)) as TranslateFn;
  return { setting, locale, dir, version, t: boundT };
}

function commit(setting: string, locale: LocaleCode): void {
  const dir = directionOf(locale);
  applyDocumentAttrs(locale, dir);
  snapshot = makeSnapshot(setting, locale, snapshot.version + 1);
  for (const listener of listeners) listener();
}

async function ensureBundleLoaded(code: LocaleCode): Promise<MessageBundle> {
  const cached = bundles.get(code);
  if (cached) return cached;
  const loader = LOCALE_LOADERS[code];
  if (!loader) return enBundle;
  let pending = inFlight.get(code);
  if (!pending) {
    pending = loader()
      .then((mod) => {
        const bundle = mod?.default ?? enBundle;
        bundles.set(code, bundle);
        inFlight.delete(code);
        return bundle;
      })
      .catch(() => {
        inFlight.delete(code);
        return enBundle;
      });
    inFlight.set(code, pending);
  }
  return pending;
}

/** Preloads and activates the locale before first render so boot has zero English flash. */
export async function preloadLocale(displayLanguage: string, preferredLanguages?: readonly string[]): Promise<LocaleCode> {
  const seq = ++loadSeq;
  const target = resolveLocale(displayLanguage, preferredLanguages);
  await ensureBundleLoaded(target);
  if (seq === loadSeq) commit(displayLanguage, target);
  return target;
}

/** Switches the active UI display language at runtime without restarting the app. */
export async function setDisplayLanguage(code: string, preferredLanguages?: readonly string[]): Promise<LocaleCode> {
  const seq = ++loadSeq;
  const target = resolveLocale(code, preferredLanguages);
  if (bundles.has(target) || !LOCALE_LOADERS[target]) {
    if (snapshot.setting !== code || snapshot.locale !== target) {
      commit(code, target);
    }
    return target;
  }
  await ensureBundleLoaded(target);
  if (seq === loadSeq) commit(code, target);
  return target;
}

/** Registers an in-memory bundle for a locale (primarily for tests or custom preloads). */
export function registerLocaleBundle(code: LocaleCode, bundle: MessageBundle): void {
  bundles.set(code, bundle);
  if (snapshot.locale === code) commit(snapshot.setting, code);
}

/** Clears dynamically registered bundles and resets state to `"en"` (for test isolation). */
export function resetI18nForTests(): void {
  loadSeq++;
  bundles.clear();
  bundles.set("en", enBundle);
  inFlight.clear();
  snapshot = makeSnapshot("", "en", snapshot.version + 1);
  for (const listener of listeners) listener();
}

export function getLocale(): LocaleCode {
  return snapshot.locale;
}

export function getDirection(): TextDirection {
  return snapshot.dir;
}

export function getDisplayLanguage(): string {
  return snapshot.setting;
}

export function getLocaleInfo(code: LocaleCode = snapshot.locale): LocaleInfo {
  return SUPPORTED_LOCALES.find((l) => l.code === code) ?? SUPPORTED_LOCALES[0];
}

export function t<K extends PlainKey>(key: K): string;
export function t<K extends ParameterizedKey>(key: K, params: TranslationParams[K]): string;
export function t(key: TranslationKey, params?: TranslateParams): string {
  return snapshot.t(key as never, params as never);
}

/** Dynamic key lookup helper for data-driven tables; falls back to English and then raw key. */
export function tDynamic(key: string, params?: TranslateParams): string {
  return formatMessage(key, params, snapshot.locale, bundles.get(snapshot.locale));
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getSnapshot(): LocaleSnapshot {
  return snapshot;
}

/** React hook returning a locale-reactive typed `t` translator function. */
export function useT(): TranslateFn {
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot).t;
}

/** React hook returning the active resolved locale, direction, and raw setting code. */
export function useLocale(): { readonly locale: LocaleCode; readonly dir: TextDirection; readonly setting: string } {
  const snap = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  return snap;
}
