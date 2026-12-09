#!/usr/bin/env bun
/**
 * Cross-platform i18n pipeline for Polarity (Web/Desktop/Phone/TV + Apple iOS/tvOS).
 *
 * Usage:
 *   bun scripts/i18n.ts generate              Generate web bundles, generated.ts, Localizable.xcstrings, L10n.generated.swift
 *   bun scripts/i18n.ts check [--skip-freshness]  Validate catalogs, placeholders, CLDR plurals, and generated freshness
 *   bun scripts/i18n.ts pseudo                Generate dev-only pseudo-locales (en-XA, ar-XB) under src/lib/i18n/pseudo/
 *   bun scripts/i18n.ts stats                 Print key counts and per-language coverage table
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

export type TextDirection = "ltr" | "rtl";
export type ParamType = "string" | "int" | "number";
export type PlatformName = "web" | "apple";
export type PluralCategory = "zero" | "one" | "two" | "few" | "many" | "other";
export type PluralForms = Partial<Record<PluralCategory, string>> & { other: string };
export type MessageValue = string | PluralForms;
export type CatalogMap = Record<string, MessageValue>;

export interface LocaleDefinition {
  readonly code: string;
  readonly nativeName: string;
  readonly englishName: string;
  readonly dir: TextDirection;
  readonly tmdbDefault: string;
}

export interface KeyMeta {
  desc: string;
  params?: Record<string, ParamType>;
  platforms?: PlatformName[];
}

export type MetaMap = Record<string, KeyMeta>;

export interface ParamSpec {
  name: string;
  type: ParamType;
  position: number;
}

export interface WorkspacePaths {
  rootDir: string;
  localesDir: string;
  metaPath: string;
  metaDir: string;
  bundlesDir: string;
  pseudoDir: string;
  generatedTsPath: string;
  xcstringsPath: string;
  swiftL10nPath: string;
}

export const PLURAL_CATEGORY_ORDER: readonly PluralCategory[] = [
  "zero",
  "one",
  "two",
  "few",
  "many",
  "other",
] as const;

const PLURAL_CATEGORY_SET = new Set<string>(PLURAL_CATEGORY_ORDER);
const VALID_PARAM_TYPES = new Set<string>(["string", "int", "number"]);
const VALID_PLATFORMS = new Set<string>(["web", "apple"]);
const DISALLOWED_LOCALE_RE = /^(?:he|iw)(?:[-_]|$)/i;
const PLACEHOLDER_RE = /\{([a-zA-Z_][a-zA-Z0-9_]*)\}/g;

/** Canonical 25 supported UI locales (BCP 47 / Apple .lproj codes). */
export const SUPPORTED_LOCALES: readonly LocaleDefinition[] = [
  { code: "en", nativeName: "English", englishName: "English", dir: "ltr", tmdbDefault: "en-US" },
  { code: "ar", nativeName: "العربية", englishName: "Arabic", dir: "rtl", tmdbDefault: "ar-SA" },
  { code: "de", nativeName: "Deutsch", englishName: "German", dir: "ltr", tmdbDefault: "de-DE" },
  { code: "es", nativeName: "Español", englishName: "Spanish", dir: "ltr", tmdbDefault: "es-ES" },
  { code: "fr", nativeName: "Français", englishName: "French", dir: "ltr", tmdbDefault: "fr-FR" },
  { code: "it", nativeName: "Italiano", englishName: "Italian", dir: "ltr", tmdbDefault: "it-IT" },
  { code: "pt-BR", nativeName: "Português (Brasil)", englishName: "Portuguese (Brazil)", dir: "ltr", tmdbDefault: "pt-BR" },
  { code: "nl", nativeName: "Nederlands", englishName: "Dutch", dir: "ltr", tmdbDefault: "nl-NL" },
  { code: "pl", nativeName: "Polski", englishName: "Polish", dir: "ltr", tmdbDefault: "pl-PL" },
  { code: "ru", nativeName: "Русский", englishName: "Russian", dir: "ltr", tmdbDefault: "ru-RU" },
  { code: "tr", nativeName: "Türkçe", englishName: "Turkish", dir: "ltr", tmdbDefault: "tr-TR" },
  { code: "sv", nativeName: "Svenska", englishName: "Swedish", dir: "ltr", tmdbDefault: "sv-SE" },
  { code: "da", nativeName: "Dansk", englishName: "Danish", dir: "ltr", tmdbDefault: "da-DK" },
  { code: "nb", nativeName: "Norsk (Bokmål)", englishName: "Norwegian (Bokmål)", dir: "ltr", tmdbDefault: "nb-NO" },
  { code: "fi", nativeName: "Suomi", englishName: "Finnish", dir: "ltr", tmdbDefault: "fi-FI" },
  { code: "cs", nativeName: "Čeština", englishName: "Czech", dir: "ltr", tmdbDefault: "cs-CZ" },
  { code: "uk", nativeName: "Українська", englishName: "Ukrainian", dir: "ltr", tmdbDefault: "uk-UA" },
  { code: "id", nativeName: "Bahasa Indonesia", englishName: "Indonesian", dir: "ltr", tmdbDefault: "id-ID" },
  { code: "th", nativeName: "ไทย", englishName: "Thai", dir: "ltr", tmdbDefault: "th-TH" },
  { code: "vi", nativeName: "Tiếng Việt", englishName: "Vietnamese", dir: "ltr", tmdbDefault: "vi-VN" },
  { code: "ja", nativeName: "日本語", englishName: "Japanese", dir: "ltr", tmdbDefault: "ja-JP" },
  { code: "ko", nativeName: "한국어", englishName: "Korean", dir: "ltr", tmdbDefault: "ko-KR" },
  { code: "zh-Hans", nativeName: "中文（简体）", englishName: "Chinese (Simplified)", dir: "ltr", tmdbDefault: "zh-CN" },
  { code: "zh-Hant", nativeName: "中文（繁體）", englishName: "Chinese (Traditional)", dir: "ltr", tmdbDefault: "zh-TW" },
  { code: "hi", nativeName: "हिन्दी", englishName: "Hindi", dir: "ltr", tmdbDefault: "hi-IN" },
] as const;

export const SUPPORTED_LOCALE_SET = new Set<string>(SUPPORTED_LOCALES.map((l) => l.code));

const SWIFT_KEYWORDS = new Set<string>([
  "associatedtype", "class", "deinit", "enum", "extension", "fileprivate", "func", "import",
  "init", "inout", "internal", "let", "open", "operator", "private", "precedencegroup",
  "protocol", "public", "rethrows", "static", "struct", "subscript", "typealias", "var",
  "break", "case", "catch", "continue", "default", "defer", "do", "else", "fallthrough",
  "for", "guard", "if", "in", "repeat", "return", "switch", "throw", "where", "while",
  "Any", "as", "await", "false", "is", "nil", "self", "Self", "super", "throws", "true",
  "try", "Type", "Protocol", "any", "some",
]);

export function workspacePaths(rootDir = resolve(import.meta.dirname, "..")): WorkspacePaths {
  return {
    rootDir,
    localesDir: join(rootDir, "locales"),
    metaPath: join(rootDir, "locales", "_meta.json"),
    metaDir: join(rootDir, "locales", "_meta"),
    bundlesDir: join(rootDir, "src", "lib", "i18n", "bundles"),
    pseudoDir: join(rootDir, "src", "lib", "i18n", "pseudo"),
    generatedTsPath: join(rootDir, "src", "lib", "i18n", "generated.ts"),
    xcstringsPath: join(rootDir, "apple", "PolarKit", "Sources", "PolarKit", "Resources", "Localizable.xcstrings"),
    swiftL10nPath: join(rootDir, "apple", "PolarKit", "Sources", "PolarKit", "L10n", "L10n.generated.swift"),
  };
}

function lexCompare(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function isPlainObject(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

export function isPluralValue(v: unknown): v is PluralForms {
  return isPlainObject(v);
}

export function extractPlaceholders(text: string): { names: string[]; invalid: boolean } {
  const names: string[] = [];
  const seen = new Set<string>();
  const stripped = text.replace(PLACEHOLDER_RE, (_, name: string) => {
    if (!seen.has(name)) {
      seen.add(name);
      names.push(name);
    }
    return "";
  });
  const invalid = stripped.includes("{") || stripped.includes("}");
  return { names, invalid };
}

export function requiredPluralCategories(locale: string): PluralCategory[] {
  const cats = new Intl.PluralRules(locale).resolvedOptions().pluralCategories as PluralCategory[];
  return PLURAL_CATEGORY_ORDER.filter((c) => cats.includes(c));
}

export function inferParamSpecs(key: string, enValue: MessageValue, meta?: KeyMeta): ParamSpec[] {
  const ordered: string[] = [];
  const seen = new Set<string>();
  const addFrom = (text: string) => {
    for (const name of extractPlaceholders(text).names) {
      if (!seen.has(name)) {
        seen.add(name);
        ordered.push(name);
      }
    }
  };

  if (typeof enValue === "string") {
    addFrom(enValue);
  } else {
    if (typeof enValue.other === "string") addFrom(enValue.other);
    for (const cat of PLURAL_CATEGORY_ORDER) {
      if (cat !== "other" && typeof enValue[cat] === "string") addFrom(enValue[cat]!);
    }
  }

  if (meta?.params) {
    for (const name of Object.keys(meta.params).sort(lexCompare)) {
      if (!seen.has(name)) {
        seen.add(name);
        ordered.push(name);
      }
    }
  }

  const plural = isPluralValue(enValue);
  return ordered.map((name, idx) => {
    let type: ParamType = meta?.params?.[name] ?? "string";
    if (!meta?.params?.[name] && plural && (name === "count" || ordered.length === 1)) {
      type = "int";
    }
    if (!VALID_PARAM_TYPES.has(type)) {
      throw new Error(`Invalid param type "${type}" for key "${key}" param "${name}"`);
    }
    return { name, type, position: idx + 1 };
  });
}

function specifierFor(type: ParamType): string {
  switch (type) {
    case "string":
      return "@";
    case "int":
      return "lld";
    case "number":
      return "lf";
  }
}

export function toAppleFormatString(template: string, params: readonly ParamSpec[], argOverrideName?: string): string {
  if (params.length === 0) return template;
  const byName = new Map(params.map((p) => [p.name, p]));
  const escaped = template.replaceAll("%", "%%");
  return escaped.replace(PLACEHOLDER_RE, (full, name: string) => {
    const spec = byName.get(name);
    if (!spec) return full;
    if (argOverrideName && name === argOverrideName) return "%arg";
    return `%${spec.position}$${specifierFor(spec.type)}`;
  });
}

function escapeSwiftString(value: string): string {
  return value
    .replaceAll("\\", "\\\\")
    .replaceAll("\"", "\\\"")
    .replaceAll("\n", "\\n")
    .replaceAll("\r", "\\r")
    .replaceAll("\t", "\\t");
}

function toSwiftSegments(raw: string): string[] {
  return raw
    .split(/[^a-zA-Z0-9]+/)
    .filter(Boolean);
}

function toPascalCase(segment: string): string {
  const parts = toSwiftSegments(segment);
  const joined = parts
    .map((p) => p.charAt(0).toUpperCase() + p.slice(1))
    .join("");
  const ident = /^[0-9]/.test(joined) ? `N${joined}` : joined || "Item";
  return SWIFT_KEYWORDS.has(ident) ? `\`${ident}\`` : ident;
}

function toCamelCase(segment: string): string {
  const parts = toSwiftSegments(segment);
  if (parts.length === 0) return "item";
  const first = parts[0]!.charAt(0).toLowerCase() + parts[0]!.slice(1);
  const rest = parts.slice(1).map((p) => p.charAt(0).toUpperCase() + p.slice(1));
  const joined = [first, ...rest].join("");
  const ident = /^[0-9]/.test(joined) ? `n${joined}` : joined;
  return SWIFT_KEYWORDS.has(ident) ? `\`${ident}\`` : ident;
}

function escapeSwiftParam(name: string): string {
  const ident = toCamelCase(name);
  return ident;
}

function platformIncludes(meta: KeyMeta | undefined, platform: PlatformName): boolean {
  if (!meta?.platforms || meta.platforms.length === 0) return true;
  return meta.platforms.includes(platform);
}

export interface LoadedCatalogs {
  meta: MetaMap;
  metaSourceByKey?: Record<string, string>;
  locales: string[];
  domainFilesByLocale?: Record<string, string[]>;
  catalogs: Record<string, CatalogMap>;
  errors: string[];
}

function checkKeyOrder(keys: readonly string[], fileLabel: string, errors: string[]): void {
  for (let i = 1; i < keys.length; i++) {
    if (lexCompare(keys[i - 1]!, keys[i]!) > 0) {
      errors.push(`${fileLabel}: keys are not sorted lexicographically ("${keys[i - 1]}" appears before "${keys[i]}")`);
      return;
    }
  }
}

function loadMetaFile(
  filePath: string,
  fileLabel: string,
  meta: MetaMap,
  metaSourceByKey: Record<string, string>,
  errors: string[],
): void {
  try {
    const raw = JSON.parse(readFileSync(filePath, "utf8")) as unknown;
    if (!isPlainObject(raw)) {
      errors.push(`${fileLabel}: top-level value must be a JSON object`);
      return;
    }
    const metaKeys = Object.keys(raw);
    checkKeyOrder(metaKeys, fileLabel, errors);
    for (const k of metaKeys) {
      if (metaSourceByKey[k]) {
        errors.push(`${fileLabel}[${k}]: duplicate metadata key (already defined in ${metaSourceByKey[k]})`);
        continue;
      }
      metaSourceByKey[k] = fileLabel;

      const entry = raw[k];
      if (!isPlainObject(entry)) {
        errors.push(`${fileLabel}[${k}]: entry must be an object`);
        continue;
      }
      if (typeof entry.desc !== "string" || entry.desc.trim().length === 0) {
        errors.push(`${fileLabel}[${k}]: "desc" must be a non-empty string`);
      }
      const parsed: KeyMeta = { desc: typeof entry.desc === "string" ? entry.desc : "" };
      if (entry.params !== undefined) {
        if (!isPlainObject(entry.params)) {
          errors.push(`${fileLabel}[${k}]: "params" must be an object`);
        } else {
          const pKeys = Object.keys(entry.params);
          checkKeyOrder(pKeys, `${fileLabel}[${k}].params`, errors);
          const paramsOut: Record<string, ParamType> = {};
          for (const pk of pKeys) {
            const pt = entry.params[pk];
            if (typeof pt !== "string" || !VALID_PARAM_TYPES.has(pt)) {
              errors.push(`${fileLabel}[${k}].params.${pk}: invalid type "${String(pt)}" (expected string | int | number)`);
            } else {
              paramsOut[pk] = pt as ParamType;
            }
          }
          parsed.params = paramsOut;
        }
      }
      if (entry.platforms !== undefined) {
        if (!Array.isArray(entry.platforms) || entry.platforms.length === 0) {
          errors.push(`${fileLabel}[${k}]: "platforms" must be a non-empty array`);
        } else {
          const plats: PlatformName[] = [];
          for (const p of entry.platforms) {
            if (typeof p !== "string" || !VALID_PLATFORMS.has(p)) {
              errors.push(`${fileLabel}[${k}]: invalid platform "${String(p)}" (expected "web" or "apple")`);
            } else {
              plats.push(p as PlatformName);
            }
          }
          parsed.platforms = plats;
        }
      }
      meta[k] = parsed;
    }
  } catch (err) {
    errors.push(`${fileLabel}: invalid JSON (${err instanceof Error ? err.message : String(err)})`);
  }
}

export function loadWorkspaceCatalogs(paths: WorkspacePaths): LoadedCatalogs {
  const errors: string[] = [];
  const meta: MetaMap = {};
  const metaSourceByKey: Record<string, string> = {};
  const catalogs: Record<string, CatalogMap> = {};
  const domainFilesByLocale: Record<string, string[]> = {};
  const locales: string[] = [];

  // Sanity guard on SUPPORTED_LOCALES itself.
  for (const loc of SUPPORTED_LOCALES) {
    if (DISALLOWED_LOCALE_RE.test(loc.code)) {
      errors.push(`SUPPORTED_LOCALES contains disallowed locale code "${loc.code}"`);
    }
  }

  if (!existsSync(paths.localesDir)) {
    errors.push(`Missing locales directory: ${paths.localesDir}`);
    return { meta, metaSourceByKey, locales, domainFilesByLocale, catalogs, errors };
  }

  // Load locales/_meta.json and optional locales/_meta/*.json fragments (merged; errors on duplicates).
  const hasRootMeta = existsSync(paths.metaPath);
  const splitMetaFiles = existsSync(paths.metaDir)
    ? readdirSync(paths.metaDir, { withFileTypes: true })
        .filter((f) => f.isFile() && f.name.endsWith(".json") && !f.name.startsWith("."))
        .map((f) => f.name)
        .sort(lexCompare)
    : [];

  if (!hasRootMeta && splitMetaFiles.length === 0) {
    errors.push(`Missing metadata catalog: ${paths.metaPath}`);
  } else {
    if (hasRootMeta) {
      loadMetaFile(paths.metaPath, "locales/_meta.json", meta, metaSourceByKey, errors);
    }
    for (const fileName of splitMetaFiles) {
      loadMetaFile(join(paths.metaDir, fileName), `locales/_meta/${fileName}`, meta, metaSourceByKey, errors);
    }
  }

  // Discover locale subdirectories under locales/
  const entries = readdirSync(paths.localesDir, { withFileTypes: true }).sort((a, b) => lexCompare(a.name, b.name));
  for (const entry of entries) {
    if (!entry.isDirectory()) continue;
    if (entry.name.startsWith(".") || entry.name.startsWith("_")) continue;
    const code = entry.name;
    if (DISALLOWED_LOCALE_RE.test(code)) {
      errors.push(`locales/${code}: disallowed locale directory`);
      continue;
    }
    if (!SUPPORTED_LOCALE_SET.has(code)) {
      errors.push(`locales/${code}: unsupported locale code (not in SUPPORTED_LOCALES)`);
      continue;
    }
    locales.push(code);
    const localeDir = join(paths.localesDir, code);
    const domainFiles = readdirSync(localeDir, { withFileTypes: true })
      .filter((f) => f.isFile() && f.name.endsWith(".json") && !f.name.startsWith("_"))
      .map((f) => f.name)
      .sort(lexCompare);
    domainFilesByLocale[code] = domainFiles;

    if (domainFiles.length === 0) {
      errors.push(`locales/${code}: no domain *.json files found`);
    }

    const merged: CatalogMap = {};
    const seenInFile = new Map<string, string>();
    for (const fileName of domainFiles) {
      const rel = `locales/${code}/${fileName}`;
      const fullPath = join(localeDir, fileName);
      let raw: unknown;
      try {
        raw = JSON.parse(readFileSync(fullPath, "utf8")) as unknown;
      } catch (err) {
        errors.push(`${rel}: invalid JSON (${err instanceof Error ? err.message : String(err)})`);
        continue;
      }
      if (!isPlainObject(raw)) {
        errors.push(`${rel}: top-level value must be a JSON object`);
        continue;
      }
      const fileKeys = Object.keys(raw);
      checkKeyOrder(fileKeys, rel, errors);

      for (const k of fileKeys) {
        if (!/^[a-zA-Z][a-zA-Z0-9_]*(\.[a-zA-Z0-9_-]+)+$/.test(k)) {
          errors.push(`${rel}[${k}]: key must be a valid dot-separated identifier (e.g. "common.cancel")`);
        }
        if (seenInFile.has(k)) {
          errors.push(`${rel}[${k}]: duplicate key (already defined in ${seenInFile.get(k)})`);
          continue;
        }
        seenInFile.set(k, rel);

        const val = raw[k];
        if (typeof val === "string") {
          if (val.length === 0) {
            errors.push(`${rel}[${k}]: translation string must not be empty`);
          }
          merged[k] = val;
        } else if (isPlainObject(val)) {
          const pluralOut: Record<string, string> = {};
          const cats = Object.keys(val);
          if (cats.length === 0) {
            errors.push(`${rel}[${k}]: plural object must not be empty`);
          }
          for (const cat of cats) {
            if (!PLURAL_CATEGORY_SET.has(cat)) {
              errors.push(`${rel}[${k}]: unknown CLDR plural category "${cat}"`);
              continue;
            }
            const branchVal = val[cat];
            if (typeof branchVal !== "string" || branchVal.length === 0) {
              errors.push(`${rel}[${k}].${cat}: plural branch must be a non-empty string`);
            } else {
              pluralOut[cat] = branchVal;
            }
          }
          merged[k] = pluralOut as PluralForms;
        } else {
          errors.push(`${rel}[${k}]: value must be a string or a CLDR plural object`);
        }
      }
    }

    catalogs[code] = merged;
  }

  if (!catalogs.en) {
    errors.push(`Missing canonical English locale directory: locales/en/`);
  }

  const result: LoadedCatalogs = { meta, metaSourceByKey, locales, domainFilesByLocale, catalogs, errors };
  Object.defineProperties(result, {
    domainFiles: {
      get() {
        return this.domainFilesByLocale;
      },
      set(v: Record<string, string[]>) {
        this.domainFilesByLocale = v;
      },
      configurable: true,
    },
    loadErrors: {
      get() {
        return this.errors;
      },
      set(v: string[]) {
        this.errors = v;
      },
      configurable: true,
    },
  });
  return result;
}

export function validateLoadedCatalogs(loaded: LoadedCatalogs): string[] {
  const errors = [...loaded.errors];
  const en = loaded.catalogs.en;
  if (!en) return errors;

  const enKeys = Object.keys(en).sort(lexCompare);
  const enKeySet = new Set(enKeys);
  const enDomainFiles = loaded.domainFilesByLocale?.en;
  const enDomainSet = enDomainFiles ? new Set(enDomainFiles) : null;

  // Check _meta parity & param declarations against en.
  for (const mk of Object.keys(loaded.meta)) {
    if (!enKeySet.has(mk)) {
      const src = loaded.metaSourceByKey?.[mk] ?? "locales/_meta.json";
      errors.push(`${src}[${mk}]: orphan metadata key not present in locales/en/`);
    }
  }

  const enPlaceholderSets = new Map<string, Set<string>>();

  for (const key of enKeys) {
    const val = en[key]!;
    const meta = loaded.meta[key];
    if (typeof val === "string") {
      const { names, invalid } = extractPlaceholders(val);
      if (invalid) errors.push(`locales/en[${key}]: malformed placeholder braces in "${val}"`);
      enPlaceholderSets.set(key, new Set(names));
    } else {
      const reqCats = requiredPluralCategories("en");
      for (const req of reqCats) {
        if (!(req in val)) {
          errors.push(`locales/en[${key}]: missing required CLDR plural category "${req}"`);
        }
      }
      const otherText = val.other;
      const base = otherText ? extractPlaceholders(otherText) : { names: [], invalid: false };
      if (base.invalid) errors.push(`locales/en[${key}].other: malformed placeholder braces`);
      const baseSet = new Set(base.names);
      enPlaceholderSets.set(key, baseSet);

      for (const [cat, text] of Object.entries(val)) {
        if (typeof text !== "string") continue;
        const parsed = extractPlaceholders(text);
        if (parsed.invalid) {
          errors.push(`locales/en[${key}].${cat}: malformed placeholder braces`);
          continue;
        }
        const branchSet = new Set(parsed.names);
        if (!sameSet(baseSet, branchSet)) {
          errors.push(
            `locales/en[${key}].${cat}: placeholder mismatch vs "other" (expected {${[...baseSet].sort().join(", ")}}, got {${[...branchSet].sort().join(", ")}})`,
          );
        }
      }

      const specs = inferParamSpecs(key, val, meta);
      const hasIntParam = specs.some((s) => s.type === "int");
      if (!hasIntParam) {
        errors.push(`locales/en[${key}]: plural key must declare or include an integer count parameter`);
      }
    }

    // Validate _meta params against actual placeholders in en.
    if (meta?.params) {
      const expected = enPlaceholderSets.get(key) ?? new Set<string>();
      const declared = new Set(Object.keys(meta.params));
      if (!sameSet(expected, declared)) {
        const src = loaded.metaSourceByKey?.[key] ?? "locales/_meta.json";
        errors.push(
          `${src}[${key}].params: mismatch vs English placeholders (expected {${[...expected].sort().join(", ")}}, declared {${[...declared].sort().join(", ")}})`,
        );
      }
    }
  }

  // Validate every locale against en (domain filename parity, key parity, shape, CLDR plural categories, exact placeholder parity).
  for (const code of loaded.locales) {
    if (code === "en") continue;
    if (enDomainFiles && enDomainSet) {
      const locFiles = loaded.domainFilesByLocale?.[code] ?? [];
      const locFileSet = new Set(locFiles);
      for (const f of enDomainFiles) {
        if (!locFileSet.has(f)) {
          errors.push(`locales/${code}: missing domain file "${f}" (must match locales/en/)`);
        }
      }
      for (const f of locFiles) {
        if (!enDomainSet.has(f)) {
          errors.push(`locales/${code}: extra domain file "${f}" not present in locales/en/`);
        }
      }
    }
    const cat = loaded.catalogs[code]!;
    const reqPluralCats = requiredPluralCategories(code);
    const catKeys = new Set(Object.keys(cat));

    for (const key of enKeys) {
      if (!catKeys.has(key)) {
        errors.push(`locales/${code}: missing key "${key}"`);
        continue;
      }
      const enVal = en[key]!;
      const locVal = cat[key]!;
      const expectedPlaceholders = enPlaceholderSets.get(key) ?? new Set<string>();

      if (typeof enVal === "string") {
        if (typeof locVal !== "string") {
          errors.push(`locales/${code}[${key}]: expected plain string (matching en), got plural object`);
          continue;
        }
        const parsed = extractPlaceholders(locVal);
        if (parsed.invalid) {
          errors.push(`locales/${code}[${key}]: malformed placeholder braces`);
          continue;
        }
        const got = new Set(parsed.names);
        if (!sameSet(expectedPlaceholders, got)) {
          errors.push(
            `locales/${code}[${key}]: placeholder mismatch (expected {${[...expectedPlaceholders].sort().join(", ")}}, got {${[...got].sort().join(", ")}})`,
          );
        }
      } else {
        if (typeof locVal === "string") {
          errors.push(`locales/${code}[${key}]: expected plural object (matching en), got plain string`);
          continue;
        }
        for (const req of reqPluralCats) {
          if (!(req in locVal)) {
            errors.push(`locales/${code}[${key}]: missing required CLDR plural category "${req}" for locale "${code}" (required: ${reqPluralCats.join(", ")})`);
          }
        }
        for (const [branch, text] of Object.entries(locVal)) {
          if (typeof text !== "string") continue;
          const parsed = extractPlaceholders(text);
          if (parsed.invalid) {
            errors.push(`locales/${code}[${key}].${branch}: malformed placeholder braces`);
            continue;
          }
          const got = new Set(parsed.names);
          if (!sameSet(expectedPlaceholders, got)) {
            errors.push(
              `locales/${code}[${key}].${branch}: placeholder mismatch (expected {${[...expectedPlaceholders].sort().join(", ")}}, got {${[...got].sort().join(", ")}})`,
            );
          }
        }
      }
    }

    for (const key of catKeys) {
      if (!enKeySet.has(key)) {
        errors.push(`locales/${code}: extra key "${key}" not present in locales/en/`);
      }
    }
  }

  // Validate Swift namespace / member collisions.
  try {
    buildSwiftL10n(loaded);
  } catch (err) {
    errors.push(`Swift L10n generation error: ${err instanceof Error ? err.message : String(err)}`);
  }

  return errors;
}

function sameSet(a: ReadonlySet<string>, b: ReadonlySet<string>): boolean {
  if (a.size !== b.size) return false;
  for (const item of a) if (!b.has(item)) return false;
  return true;
}

export function buildWebBundle(loaded: LoadedCatalogs, locale: string): string {
  const source = loaded.catalogs[locale] ?? {};
  const en = loaded.catalogs.en ?? {};
  const keys = Object.keys(en)
    .filter((k) => platformIncludes(loaded.meta[k], "web"))
    .sort(lexCompare);

  const out: Record<string, MessageValue> = {};
  for (const k of keys) {
    const val = source[k];
    if (val === undefined) continue;
    if (typeof val === "string") {
      out[k] = val;
    } else {
      const ordered: Record<string, string> = {};
      for (const cat of PLURAL_CATEGORY_ORDER) {
        if (val[cat] !== undefined) ordered[cat] = val[cat]!;
      }
      out[k] = ordered as PluralForms;
    }
  }
  return `${JSON.stringify(out, null, 2)}\n`;
}

export function buildGeneratedTs(loaded: LoadedCatalogs): string {
  const en = loaded.catalogs.en ?? {};
  const webKeys = Object.keys(en)
    .filter((k) => platformIncludes(loaded.meta[k], "web"))
    .sort(lexCompare);

  const rtlCodes = SUPPORTED_LOCALES.filter((l) => l.dir === "rtl").map((l) => JSON.stringify(l.code));

  const paramLines: string[] = [];
  for (const key of webKeys) {
    const specs = inferParamSpecs(key, en[key]!, loaded.meta[key]);
    if (specs.length === 0) continue;
    const fields = specs
      .map((s) => `${s.name}: ${s.type === "string" ? "string" : "number"}`)
      .join("; ");
    paramLines.push(`  ${JSON.stringify(key)}: { ${fields} };`);
  }

  const presentLocales = loaded.locales.filter((c) => SUPPORTED_LOCALE_SET.has(c)).sort(lexCompare);
  const loaderLines = presentLocales.map((code) => {
    const propKey = /^[a-zA-Z_$][a-zA-Z0-9_$]*$/.test(code) ? code : JSON.stringify(code);
    if (code === "en") {
      return `  ${propKey}: async () => ({ default: enBundle }),`;
    }
    return `  ${propKey}: () => import("./bundles/${code}.json") as Promise<{ default: MessageBundle }>,`;
  });

  const localeLines = SUPPORTED_LOCALES.map(
    (l) =>
      `  { code: ${JSON.stringify(l.code)}, nativeName: ${JSON.stringify(l.nativeName)}, englishName: ${JSON.stringify(l.englishName)}, dir: ${JSON.stringify(l.dir)}, tmdbDefault: ${JSON.stringify(l.tmdbDefault)} },`,
  );

  const keyUnionLines = webKeys.map((k) => `  | ${JSON.stringify(k)}`);

  return [
    "// Generated by scripts/i18n.ts — do not edit manually.",
    'import enBundleJson from "./bundles/en.json";',
    "",
    'export type PluralCategory = "zero" | "one" | "two" | "few" | "many" | "other";',
    "export type PluralForms = Partial<Record<PluralCategory, string>> & { other: string };",
    "export type MessageValue = string | PluralForms;",
    "export type MessageBundle = Record<string, MessageValue>;",
    "",
    "export interface LocaleInfo {",
    "  readonly code: LocaleCode;",
    "  readonly nativeName: string;",
    "  readonly englishName: string;",
    '  readonly dir: "ltr" | "rtl";',
    "  readonly tmdbDefault: string;",
    "}",
    "",
    "export const SUPPORTED_LOCALES = [",
    ...localeLines,
    "] as const;",
    "",
    'export type LocaleCode = (typeof SUPPORTED_LOCALES)[number]["code"];',
    "",
    `export const RTL_LOCALES: ReadonlySet<LocaleCode> = new Set<LocaleCode>([${rtlCodes.join(", ")}]);`,
    "",
    "export type TranslationKey =",
    ...(keyUnionLines.length > 0 ? keyUnionLines : ["  never"]),
    ";",
    "",
    "export interface TranslationParams {",
    ...paramLines,
    "}",
    "",
    "export type ParameterizedKey = keyof TranslationParams;",
    "export type PlainKey = Exclude<TranslationKey, ParameterizedKey>;",
    "",
    "export const enBundle: Record<TranslationKey, MessageValue> = enBundleJson as Record<TranslationKey, MessageValue>;",
    "",
    "export const LOCALE_LOADERS: Partial<Record<LocaleCode, () => Promise<{ default: MessageBundle }>>> = {",
    ...loaderLines,
    "};",
    "",
  ].join("\n");
}

interface XcstringsStringUnit {
  state: "translated";
  value: string;
}

interface XcstringsLocalization {
  stringUnit?: XcstringsStringUnit;
  variations?: {
    plural: Record<string, { stringUnit: XcstringsStringUnit }>;
  };
  substitutions?: Record<
    string,
    {
      argNum: number;
      formatSpecifier: string;
      variations: {
        plural: Record<string, { stringUnit: XcstringsStringUnit }>;
      };
    }
  >;
}

interface XcstringsEntry {
  comment?: string;
  extractionState: "manual";
  localizations: Record<string, XcstringsLocalization>;
}

export function buildXcstrings(loaded: LoadedCatalogs): string {
  const en = loaded.catalogs.en ?? {};
  const appleKeys = Object.keys(en)
    .filter((k) => platformIncludes(loaded.meta[k], "apple"))
    .sort(lexCompare);

  const presentLocales = [...loaded.locales].sort(lexCompare);
  const strings: Record<string, XcstringsEntry> = {};

  for (const key of appleKeys) {
    const enVal = en[key]!;
    const meta = loaded.meta[key];
    const params = inferParamSpecs(key, enVal, meta);
    const localizations: Record<string, XcstringsLocalization> = {};

    for (const loc of presentLocales) {
      const val = loaded.catalogs[loc]?.[key];
      if (val === undefined) continue;

      if (typeof val === "string") {
        localizations[loc] = {
          stringUnit: {
            state: "translated",
            value: toAppleFormatString(val, params),
          },
        };
      } else {
        const pluralParam =
          params.find((p) => p.name === "count" && p.type === "int") ??
          params.find((p) => p.type === "int");

        if (!pluralParam) {
          throw new Error(`Plural key "${key}" has no int parameter for Apple .xcstrings`);
        }

        if (params.length === 1 && pluralParam.position === 1) {
          const pluralMap: Record<string, { stringUnit: XcstringsStringUnit }> = {};
          for (const cat of PLURAL_CATEGORY_ORDER) {
            const branch = val[cat];
            if (branch === undefined) continue;
            pluralMap[cat] = {
              stringUnit: {
                state: "translated",
                value: toAppleFormatString(branch, params),
              },
            };
          }
          localizations[loc] = {
            variations: {
              plural: pluralMap,
            },
          };
        } else {
          // Multi-parameter plural: use .xcstrings substitutions so Apple selects the exact plural int argNum.
          const pluralMap: Record<string, { stringUnit: XcstringsStringUnit }> = {};
          for (const cat of PLURAL_CATEGORY_ORDER) {
            const branch = val[cat];
            if (branch === undefined) continue;
            pluralMap[cat] = {
              stringUnit: {
                state: "translated",
                value: toAppleFormatString(branch, params, pluralParam.name),
              },
            };
          }
          localizations[loc] = {
            stringUnit: {
              state: "translated",
              value: `%#@${pluralParam.name}@`,
            },
            substitutions: {
              [pluralParam.name]: {
                argNum: pluralParam.position,
                formatSpecifier: "lld",
                variations: {
                  plural: pluralMap,
                },
              },
            },
          };
        }
      }
    }

    const entry: XcstringsEntry = {
      ...(meta?.desc ? { comment: meta.desc } : {}),
      extractionState: "manual",
      localizations,
    };
    strings[key] = entry;
  }

  const catalog = {
    sourceLanguage: "en",
    strings,
    version: "1.0",
  };
  return `${JSON.stringify(catalog, null, 2)}\n`;
}

interface SwiftLeaf {
  key: string;
  memberName: string;
  doc?: string;
  defaultValue: string;
  params: ParamSpec[];
}

interface SwiftNode {
  name: string;
  children: Map<string, SwiftNode>;
  leaves: SwiftLeaf[];
}

export function buildSwiftL10n(loaded: LoadedCatalogs): string {
  const en = loaded.catalogs.en ?? {};
  const appleKeys = Object.keys(en)
    .filter((k) => platformIncludes(loaded.meta[k], "apple"))
    .sort(lexCompare);

  const root: SwiftNode = { name: "L10n", children: new Map(), leaves: [] };

  for (const key of appleKeys) {
    const segments = key.split(".");
    if (segments.length < 2) {
      throw new Error(`Key "${key}" must have at least two dot-separated segments for Swift L10n`);
    }
    let cur = root;
    for (let i = 0; i < segments.length - 1; i++) {
      const enumName = toPascalCase(segments[i]!);
      let next = cur.children.get(enumName);
      if (!next) {
        next = { name: enumName, children: new Map(), leaves: [] };
        cur.children.set(enumName, next);
      }
      cur = next;
    }

    const leafName = toCamelCase(segments[segments.length - 1]!);
    if (cur.leaves.some((l) => l.memberName === leafName)) {
      throw new Error(`Swift identifier collision in L10n namespace "${cur.name}": duplicate member "${leafName}" from key "${key}"`);
    }

    const enVal = en[key]!;
    const meta = loaded.meta[key];
    const params = inferParamSpecs(key, enVal, meta);
    const baseText = typeof enVal === "string" ? enVal : enVal.other;
    const defaultValue = toAppleFormatString(baseText, params);

    cur.leaves.push({
      key,
      memberName: leafName,
      doc: meta?.desc,
      defaultValue,
      params,
    });
  }

  const lines: string[] = [
    "// Generated by scripts/i18n.ts — do not edit manually.",
    "import Foundation",
    "",
    "public enum L10n: Sendable {",
  ];

  const emitNode = (node: SwiftNode, indent: string) => {
    const childNames = [...node.children.keys()].sort(lexCompare);
    const leaves = [...node.leaves].sort((a, b) => lexCompare(a.memberName, b.memberName));

    for (const leaf of leaves) {
      if (leaf.doc) {
        const cleanDoc = leaf.doc.replace(/\s+/g, " ").trim();
        lines.push(`${indent}/// ${cleanDoc}`);
      }
      const keyLit = escapeSwiftString(leaf.key);
      const defLit = escapeSwiftString(leaf.defaultValue);
      if (leaf.params.length === 0) {
        lines.push(`${indent}public static var ${leaf.memberName}: String {`);
        lines.push(`${indent}    PolarL10n.string("${keyLit}", defaultValue: "${defLit}")`);
        lines.push(`${indent}}`);
      } else {
        const sigParams = leaf.params
          .map((p) => {
            const pName = escapeSwiftParam(p.name);
            const swiftType = p.type === "string" ? "String" : p.type === "int" ? "Int" : "Double";
            return `${pName}: ${swiftType}`;
          })
          .join(", ");
        const callArgs = leaf.params
          .map((p) => {
            const pName = escapeSwiftParam(p.name);
            if (p.type === "int") return `Int64(${pName})`;
            return pName;
          })
          .join(", ");
        lines.push(`${indent}public static func ${leaf.memberName}(${sigParams}) -> String {`);
        lines.push(`${indent}    PolarL10n.format("${keyLit}", defaultValue: "${defLit}", ${callArgs})`);
        lines.push(`${indent}}`);
      }
    }

    for (const childName of childNames) {
      const child = node.children.get(childName)!;
      if (lines[lines.length - 1] !== "" && !lines[lines.length - 1]!.endsWith("{")) {
        lines.push("");
      }
      lines.push(`${indent}public enum ${child.name}: Sendable {`);
      emitNode(child, `${indent}    `);
      lines.push(`${indent}}`);
    }
  };

  emitNode(root, "    ");
  lines.push("}", "");
  return lines.join("\n");
}

export interface GeneratedArtifacts {
  bundles: Record<string, string>;
  generatedTs: string;
  xcstrings: string;
  swiftL10n: string;
}

export function buildAllArtifacts(loaded: LoadedCatalogs): GeneratedArtifacts {
  const bundles: Record<string, string> = {};
  for (const loc of loaded.locales) {
    bundles[loc] = buildWebBundle(loaded, loc);
  }
  return {
    bundles,
    generatedTs: buildGeneratedTs(loaded),
    xcstrings: buildXcstrings(loaded),
    swiftL10n: buildSwiftL10n(loaded),
  };
}

function writeIfChanged(filePath: string, content: string): boolean {
  mkdirSync(dirname(filePath), { recursive: true });
  if (existsSync(filePath) && readFileSync(filePath, "utf8") === content) {
    return false;
  }
  writeFileSync(filePath, content, "utf8");
  return true;
}

export function runGenerate(rootDir?: string): { written: string[]; removed: string[]; localeCount: number; keyCount: number } {
  const paths = workspacePaths(rootDir);
  const loaded = loadWorkspaceCatalogs(paths);
  const errors = validateLoadedCatalogs(loaded);
  if (errors.length > 0) {
    throw new Error(`Cannot generate: catalog validation failed:\n${errors.map((e) => `  - ${e}`).join("\n")}`);
  }

  const artifacts = buildAllArtifacts(loaded);
  const written: string[] = [];
  const removed: string[] = [];

  mkdirSync(paths.bundlesDir, { recursive: true });
  const expectedBundleFiles = new Set(Object.keys(artifacts.bundles).map((l) => `${l}.json`));
  for (const entry of readdirSync(paths.bundlesDir, { withFileTypes: true })) {
    if (entry.isFile() && entry.name.endsWith(".json") && !expectedBundleFiles.has(entry.name)) {
      rmSync(join(paths.bundlesDir, entry.name));
      removed.push(join(paths.bundlesDir, entry.name));
    }
  }

  for (const [loc, content] of Object.entries(artifacts.bundles)) {
    const dest = join(paths.bundlesDir, `${loc}.json`);
    if (writeIfChanged(dest, content)) written.push(dest);
  }
  if (writeIfChanged(paths.generatedTsPath, artifacts.generatedTs)) written.push(paths.generatedTsPath);
  if (writeIfChanged(paths.xcstringsPath, artifacts.xcstrings)) written.push(paths.xcstringsPath);
  if (writeIfChanged(paths.swiftL10nPath, artifacts.swiftL10n)) written.push(paths.swiftL10nPath);

  return {
    written,
    removed,
    localeCount: loaded.locales.length,
    keyCount: Object.keys(loaded.catalogs.en ?? {}).length,
  };
}

export function runCheck(rootDir?: string, options?: { skipFreshness?: boolean }): { ok: boolean; errors: string[] } {
  const paths = workspacePaths(rootDir);
  const loaded = loadWorkspaceCatalogs(paths);
  const errors = validateLoadedCatalogs(loaded);

  // Check bundles dir for disallowed locales even if freshness is skipped.
  if (existsSync(paths.bundlesDir)) {
    for (const entry of readdirSync(paths.bundlesDir, { withFileTypes: true })) {
      if (!entry.isFile() || !entry.name.endsWith(".json")) continue;
      const code = entry.name.slice(0, -".json".length);
      if (DISALLOWED_LOCALE_RE.test(code)) {
        errors.push(`src/lib/i18n/bundles/${entry.name}: disallowed locale bundle`);
      }
    }
  }

  if (errors.length === 0 && !options?.skipFreshness) {
    const expected = buildAllArtifacts(loaded);
    const checkFile = (filePath: string, label: string, want: string) => {
      if (!existsSync(filePath)) {
        errors.push(`${label}: missing generated file (run "bun run i18n:generate")`);
        return;
      }
      const actual = readFileSync(filePath, "utf8");
      if (actual !== want) {
        errors.push(`${label}: generated file is out of date (run "bun run i18n:generate")`);
      }
    };

    for (const [loc, content] of Object.entries(expected.bundles)) {
      checkFile(join(paths.bundlesDir, `${loc}.json`), `src/lib/i18n/bundles/${loc}.json`, content);
    }
    if (existsSync(paths.bundlesDir)) {
      const expectedSet = new Set(Object.keys(expected.bundles).map((l) => `${l}.json`));
      for (const entry of readdirSync(paths.bundlesDir, { withFileTypes: true })) {
        if (entry.isFile() && entry.name.endsWith(".json") && !expectedSet.has(entry.name)) {
          errors.push(`src/lib/i18n/bundles/${entry.name}: stale bundle not present under locales/ (run "bun run i18n:generate")`);
        }
      }
    }

    checkFile(paths.generatedTsPath, "src/lib/i18n/generated.ts", expected.generatedTs);
    checkFile(paths.xcstringsPath, "apple/PolarKit/Sources/PolarKit/Resources/Localizable.xcstrings", expected.xcstrings);
    checkFile(paths.swiftL10nPath, "apple/PolarKit/Sources/PolarKit/L10n/L10n.generated.swift", expected.swiftL10n);
  }

  return { ok: errors.length === 0, errors };
}

const ACCENT_MAP: Record<string, string> = {
  A: "Å", B: "ß", C: "Ç", D: "Ð", E: "Ë", F: "Ƒ", G: "Ğ", H: "Ħ", I: "Ï", J: "Ĵ",
  K: "Ķ", L: "Ŀ", M: "Ḿ", N: "Ñ", O: "Ö", P: "Þ", Q: "Ǫ", R: "Ř", S: "Ş", T: "Ŧ",
  U: "Ü", V: "Ṽ", W: "Ŵ", X: "Ẍ", Y: "Ý", Z: "Ž",
  a: "å", b: "ƀ", c: "ç", d: "ð", e: "ë", f: "ƒ", g: "ğ", h: "ħ", i: "ï", j: "ĵ",
  k: "ķ", l: "ŀ", m: "ṁ", n: "ñ", o: "ö", p: "þ", q: "ǫ", r: "ř", s: "ş", t: "ŧ",
  u: "ü", v: "ṽ", w: "ŵ", x: "ẍ", y: "ý", z: "ž",
};

/** Pseudo-localizes text into en-XA (accented Latin + ~35% length expansion, preserving `{placeholders}`). */
export function pseudoAccent(input: string): string {
  const tokens = input.split(/(\{[a-zA-Z_][a-zA-Z0-9_]*\})/g);
  const accented = tokens
    .map((tok) => {
      if (tok.startsWith("{") && tok.endsWith("}")) return tok;
      let out = "";
      for (const ch of tok) {
        out += ACCENT_MAP[ch] ?? ch;
      }
      return out;
    })
    .join("");
  const extraCount = Math.max(4, Math.ceil(input.length * 0.35));
  const pad = "·".repeat(Math.max(1, extraCount - 3));
  return `[${accented} ${pad}]`;
}

/** Pseudo-localizes text into ar-XB (RTL directional markers around text while keeping `{placeholders}` intact). */
export function pseudoRtl(input: string): string {
  const RLE = "\u202B";
  const PDF = "\u202C";
  const LRI = "\u2066";
  const PDI = "\u2069";
  const wrapped = input.replace(PLACEHOLDER_RE, (m) => `${LRI}${m}${PDI}`);
  return `${RLE}\u200F${wrapped}\u200F${PDF}`;
}

function mapCatalogStrings(catalog: CatalogMap, fn: (s: string) => string): CatalogMap {
  const out: CatalogMap = {};
  for (const key of Object.keys(catalog).sort(lexCompare)) {
    const val = catalog[key]!;
    if (typeof val === "string") {
      out[key] = fn(val);
    } else {
      const pluralOut: Record<string, string> = {};
      for (const cat of PLURAL_CATEGORY_ORDER) {
        if (val[cat] !== undefined) pluralOut[cat] = fn(val[cat]!);
      }
      out[key] = pluralOut as PluralForms;
    }
  }
  return out;
}

export function runPseudo(rootDir?: string): { xaPath: string; xbPath: string } {
  const paths = workspacePaths(rootDir);
  const loaded = loadWorkspaceCatalogs(paths);
  if (!loaded.catalogs.en) {
    throw new Error("Cannot generate pseudo-locales: locales/en/ not found");
  }
  const en = loaded.catalogs.en;
  const xa = mapCatalogStrings(en, pseudoAccent);
  const xb = mapCatalogStrings(en, pseudoRtl);
  mkdirSync(paths.pseudoDir, { recursive: true });
  const xaPath = join(paths.pseudoDir, "en-XA.json");
  const xbPath = join(paths.pseudoDir, "ar-XB.json");
  writeFileSync(xaPath, `${JSON.stringify(xa, null, 2)}\n`, "utf8");
  writeFileSync(xbPath, `${JSON.stringify(xb, null, 2)}\n`, "utf8");
  return { xaPath, xbPath };
}

export function formatStats(rootDir?: string): string {
  const paths = workspacePaths(rootDir);
  const loaded = loadWorkspaceCatalogs(paths);
  const en = loaded.catalogs.en ?? {};
  const enKeys = Object.keys(en);
  const total = enKeys.length;
  const pluralCount = enKeys.filter((k) => isPluralValue(en[k])).length;
  const webCount = enKeys.filter((k) => platformIncludes(loaded.meta[k], "web")).length;
  const appleCount = enKeys.filter((k) => platformIncludes(loaded.meta[k], "apple")).length;

  const lines: string[] = [
    `Polarity i18n catalog stats: ${total} keys (${total - pluralCount} plain, ${pluralCount} plural; web=${webCount}, apple=${appleCount})`,
    "",
    `${"Locale".padEnd(9)} ${"Dir".padEnd(4)} ${"Coverage".padEnd(14)} ${"Status".padEnd(10)} Language`,
    `${"-".repeat(9)} ${"-".repeat(4)} ${"-".repeat(14)} ${"-".repeat(10)} ${"-".repeat(24)}`,
  ];

  for (const loc of SUPPORTED_LOCALES) {
    const cat = loaded.catalogs[loc.code];
    const present = cat ? enKeys.filter((k) => k in cat).length : 0;
    const pct = total === 0 ? 100 : Math.round((present / total) * 100);
    const status = !cat ? "missing" : present === total ? "complete" : "partial";
    const cov = `${present}/${total} (${pct}%)`;
    lines.push(
      `${loc.code.padEnd(9)} ${loc.dir.padEnd(4)} ${cov.padEnd(14)} ${status.padEnd(10)} ${loc.englishName} (${loc.nativeName})`,
    );
  }
  return `${lines.join("\n")}\n`;
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  const cmd = args[0];
  const flags = new Set(args.slice(1));

  try {
    switch (cmd) {
      case "generate": {
        const res = runGenerate();
        console.log(
          `i18n generate: ${res.keyCount} keys across ${res.localeCount} locale(s) (${res.written.length} updated, ${res.removed.length} removed).`,
        );
        break;
      }
      case "check": {
        const res = runCheck(undefined, { skipFreshness: flags.has("--skip-freshness") });
        if (!res.ok) {
          console.error(`i18n check failed (${res.errors.length} issue${res.errors.length === 1 ? "" : "s"}):`);
          for (const err of res.errors) console.error(`  - ${err}`);
          process.exit(1);
        }
        console.log("i18n check passed.");
        break;
      }
      case "pseudo": {
        const res = runPseudo();
        console.log(`i18n pseudo generated:\n  - ${res.xaPath}\n  - ${res.xbPath}`);
        break;
      }
      case "stats": {
        process.stdout.write(formatStats());
        break;
      }
      default: {
        console.error("Usage: bun scripts/i18n.ts <generate|check|pseudo|stats> [--skip-freshness]");
        process.exit(2);
      }
    }
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}
