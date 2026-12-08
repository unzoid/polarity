import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import {
  getDirection,
  getDisplayLanguage,
  getLocale,
  LOCALE_LOADERS,
  preloadLocale,
  registerLocaleBundle,
  resetI18nForTests,
  resolveLocale,
  RTL_LOCALES,
  setDisplayLanguage,
  SUPPORTED_LOCALES,
  t,
  tDynamic,
} from "../src/lib/i18n";
import {
  formatDate,
  formatLanguageName,
  formatNumber,
  formatRelativeTime,
  formatShortDate,
} from "../src/lib/i18n/format";
import {
  buildSwiftL10n,
  buildXcstrings,
  pseudoAccent,
  pseudoRtl,
  runCheck,
  runGenerate,
  type LoadedCatalogs,
} from "../scripts/i18n";

afterEach(() => {
  resetI18nForTests();
});

describe("supported locales invariants", () => {
  test("defines exactly 25 target locales and excludes disallowed codes", () => {
    const codes = SUPPORTED_LOCALES.map((l) => l.code);
    expect(codes).toHaveLength(25);
    expect(new Set(codes).size).toBe(25);
    expect(codes).toEqual([
      "en", "ar", "de", "es", "fr", "it", "pt-BR", "nl", "pl", "ru",
      "tr", "sv", "da", "nb", "fi", "cs", "uk", "id", "th", "vi",
      "ja", "ko", "zh-Hans", "zh-Hant", "hi",
    ]);
    for (const code of codes) {
      expect(/^(?:he|iw)(?:[-_]|$)/i.test(code)).toBe(false);
    }
    expect([...RTL_LOCALES]).toEqual(["ar"]);
    expect(LOCALE_LOADERS.en).toBeDefined();
  });
});

describe("resolveLocale", () => {
  test("resolves explicit codes, regional variants, scripts, and legacy aliases", () => {
    expect(resolveLocale("en")).toBe("en");
    expect(resolveLocale("ar")).toBe("ar");
    expect(resolveLocale("ar-SA")).toBe("ar");
    expect(resolveLocale("PT-br")).toBe("pt-BR");
    expect(resolveLocale("pt-PT")).toBe("pt-BR");
    expect(resolveLocale("pt")).toBe("pt-BR");
    expect(resolveLocale("es-MX")).toBe("es");
    expect(resolveLocale("fr-CA")).toBe("fr");
    expect(resolveLocale("de-AT")).toBe("de");
    expect(resolveLocale("no")).toBe("nb");
    expect(resolveLocale("nb-NO")).toBe("nb");
    expect(resolveLocale("nn-NO")).toBe("nb");
    expect(resolveLocale("zh-Hans")).toBe("zh-Hans");
    expect(resolveLocale("zh-CN")).toBe("zh-Hans");
    expect(resolveLocale("zh-SG")).toBe("zh-Hans");
    expect(resolveLocale("zh")).toBe("zh-Hans");
    expect(resolveLocale("zh-Hant")).toBe("zh-Hant");
    expect(resolveLocale("zh-TW")).toBe("zh-Hant");
    expect(resolveLocale("zh-HK")).toBe("zh-Hant");
    expect(resolveLocale("zh-MO")).toBe("zh-Hant");
    expect(resolveLocale("in-ID")).toBe("id");
  });

  test("resolves system default from preferredLanguages in priority order", () => {
    expect(resolveLocale("", ["ja-JP", "en-US"])).toBe("ja");
    expect(resolveLocale("", ["xx-YY", "pl-PL", "en-US"])).toBe("pl");
    expect(resolveLocale("", ["zh-Hant-HK", "en-US"])).toBe("zh-Hant");
    expect(resolveLocale("", ["xx-YY"])).toBe("en");
    expect(resolveLocale("", [])).toBe("en");
  });

  test("never resolves disallowed locale codes and falls back cleanly", () => {
    expect(resolveLocale("he")).toBe("en");
    expect(resolveLocale("he-IL")).toBe("en");
    expect(resolveLocale("iw")).toBe("en");
    expect(resolveLocale("iw-IL")).toBe("en");
    expect(resolveLocale("", ["he-IL"])).toBe("en");
    expect(resolveLocale("", ["he-IL", "de-DE"])).toBe("de");
    expect(resolveLocale("", ["iw", "fr-FR"])).toBe("fr");
  });
});

describe("runtime switching, interpolation, and fallback", () => {
  test("preloadLocale and setDisplayLanguage update locale, direction, and raw setting", async () => {
    expect(getLocale()).toBe("en");
    expect(getDirection()).toBe("ltr");

    await preloadLocale("ar");
    expect(getLocale()).toBe("ar");
    expect(getDirection()).toBe("rtl");
    expect(getDisplayLanguage()).toBe("ar");

    await setDisplayLanguage("ja");
    expect(getLocale()).toBe("ja");
    expect(getDirection()).toBe("ltr");
    expect(getDisplayLanguage()).toBe("ja");

    await setDisplayLanguage("", ["es-MX"]);
    expect(getLocale()).toBe("es");
    expect(getDirection()).toBe("ltr");
    expect(getDisplayLanguage()).toBe("");
  });

  test("interpolates string and number parameters and formats numbers per locale", async () => {
    expect(t("common.cancel")).toBe("Cancel");
    expect(t("profile.pin.enter", { name: "Alex" })).toBe("Enter PIN for Alex");
    expect(t("media.seasonEpisode", { season: 2, episode: 14 })).toBe("S2, E14");
    expect(t("media.episodes", { count: 1 })).toBe("1 Episode");
    expect(t("media.episodes", { count: 1200 })).toBe("1,200 Episodes");

    registerLocaleBundle("de", {
      "media.episodes": { one: "{count} Folge", other: "{count} Folgen" },
    });
    await setDisplayLanguage("de");
    expect(t("media.episodes", { count: 1200 })).toBe("1.200 Folgen");
  });

  test("falls back to English for missing keys and uses English plural rules on fallback", async () => {
    registerLocaleBundle("ru", {
      "common.cancel": "Отмена",
    });
    await setDisplayLanguage("ru");
    expect(t("common.cancel")).toBe("Отмена");
    // Missing key falls back to English; 21 is `one` in Russian but `other` in English!
    expect(t("media.episodes", { count: 21 })).toBe("21 Episodes");
    expect(t("media.episodes", { count: 1 })).toBe("1 Episode");
    // Completely unknown key returns raw key safely.
    expect(tDynamic("nonexistent.demo.key")).toBe("nonexistent.demo.key");
  });
});

describe("CLDR plural rules across en, ar, pl, ru, ja", () => {
  test("English (en): one, other", async () => {
    await setDisplayLanguage("en");
    expect(t("media.episodes", { count: 0 })).toBe("0 Episodes");
    expect(t("media.episodes", { count: 1 })).toBe("1 Episode");
    expect(t("media.episodes", { count: 2 })).toBe("2 Episodes");
  });

  test("Arabic (ar): zero, one, two, few, many, other", async () => {
    registerLocaleBundle("ar", {
      "media.episodes": {
        zero: "لا توجد حلقات ({count})",
        one: "حلقة واحدة ({count})",
        two: "حلقتان ({count})",
        few: "{count} حلقات",
        many: "{count} حلقة",
        other: "{count} حلقة أخرى",
      },
    });
    await setDisplayLanguage("ar");
    expect(getDirection()).toBe("rtl");
    expect(t("media.episodes", { count: 0 })).toBe("لا توجد حلقات (0)");
    expect(t("media.episodes", { count: 1 })).toBe("حلقة واحدة (1)");
    expect(t("media.episodes", { count: 2 })).toBe("حلقتان (2)");
    expect(t("media.episodes", { count: 3 })).toBe("3 حلقات");
    expect(t("media.episodes", { count: 10 })).toBe("10 حلقات");
    expect(t("media.episodes", { count: 11 })).toBe("11 حلقة");
    expect(t("media.episodes", { count: 99 })).toBe("99 حلقة");
    expect(t("media.episodes", { count: 100 })).toBe("100 حلقة أخرى");
  });

  test("Polish (pl): one, few, many, other", async () => {
    registerLocaleBundle("pl", {
      "media.episodes": {
        one: "{count} odcinek",
        few: "{count} odcinki",
        many: "{count} odcinków",
        other: "{count} odcinka",
      },
    });
    await setDisplayLanguage("pl");
    expect(t("media.episodes", { count: 1 })).toBe("1 odcinek");
    expect(t("media.episodes", { count: 2 })).toBe("2 odcinki");
    expect(t("media.episodes", { count: 4 })).toBe("4 odcinki");
    expect(t("media.episodes", { count: 22 })).toBe("22 odcinki");
    expect(t("media.episodes", { count: 0 })).toBe("0 odcinków");
    expect(t("media.episodes", { count: 5 })).toBe("5 odcinków");
    expect(t("media.episodes", { count: 12 })).toBe("12 odcinków");
    expect(t("media.episodes", { count: 1.5 })).toBe("1,5 odcinka");
  });

  test("Russian (ru): one, few, many, other", async () => {
    registerLocaleBundle("ru", {
      "media.episodes": {
        one: "{count} серия",
        few: "{count} серии",
        many: "{count} серий",
        other: "{count} серии (дроб.)",
      },
    });
    await setDisplayLanguage("ru");
    expect(t("media.episodes", { count: 1 })).toBe("1 серия");
    expect(t("media.episodes", { count: 21 })).toBe("21 серия");
    expect(t("media.episodes", { count: 2 })).toBe("2 серии");
    expect(t("media.episodes", { count: 24 })).toBe("24 серии");
    expect(t("media.episodes", { count: 0 })).toBe("0 серий");
    expect(t("media.episodes", { count: 5 })).toBe("5 серий");
    expect(t("media.episodes", { count: 11 })).toBe("11 серий");
    expect(t("media.episodes", { count: 1.5 })).toBe("1,5 серии (дроб.)");
  });

  test("Japanese (ja): other only", async () => {
    registerLocaleBundle("ja", {
      "media.episodes": {
        other: "{count}エピソード",
      },
    });
    await setDisplayLanguage("ja");
    expect(t("media.episodes", { count: 0 })).toBe("0エピソード");
    expect(t("media.episodes", { count: 1 })).toBe("1エピソード");
    expect(t("media.episodes", { count: 42 })).toBe("42エピソード");
  });
});

describe("locale-aware Intl formatters", () => {
  test("formatDate, formatShortDate, formatRelativeTime, formatNumber, formatLanguageName follow active locale", async () => {
    expect(formatDate("2025-03-15", undefined, "en")).toContain("2025");
    expect(formatDate("2025-03-15", undefined, "ja")).toContain("2025");
    expect(formatDate("invalid-date")).toBe("");
    expect(formatShortDate("2025-03-15", "en")).toContain("15");
    expect(formatShortDate(null)).toBe("");

    expect(formatRelativeTime(-1, "day", "en")).toBe("yesterday");
    expect(formatRelativeTime(-2, "hour", "en")).toBe("2 hours ago");
    const now = Date.UTC(2025, 4, 10, 12, 0, 0);
    expect(formatRelativeTime(now - 3 * 3600_000, now, "en")).toBe("3 hours ago");

    expect(formatNumber(12345.6, undefined, "en")).toBe("12,345.6");
    expect(formatNumber(12345.6, undefined, "de")).toBe("12.345,6");
    expect(formatNumber(Number.NaN)).toBe("");

    await setDisplayLanguage("en");
    expect(formatLanguageName("jpn")).toBe("Japanese");
    expect(formatLanguageName("und")).toBeUndefined();

    await setDisplayLanguage("fr");
    expect(formatLanguageName("jpn")?.toLowerCase()).toBe("japonais");
    expect(formatNumber(1234)).not.toBe("1,234");
  });
});

describe("scripts/i18n.ts check, generate, and pseudo", () => {
  function makeTempRepo(): string {
    const dir = mkdtempSync(join(tmpdir(), "polar-i18n-test-"));
    mkdirSync(join(dir, "locales", "en"), { recursive: true });
    writeFileSync(
      join(dir, "locales", "_meta.json"),
      JSON.stringify(
        {
          "common.cancel": { desc: "Cancel button" },
          "common.default": { desc: "Default option" },
          "media.episodes": { desc: "Episode count", params: { count: "int" } },
          "profile.pin.enter": { desc: "Enter PIN", params: { name: "string" } },
        },
        null,
        2,
      ) + "\n",
    );
    writeFileSync(
      join(dir, "locales", "en", "common.json"),
      JSON.stringify(
        {
          "common.cancel": "Cancel",
          "common.default": "Default",
          "media.episodes": { one: "{count} Episode", other: "{count} Episodes" },
          "profile.pin.enter": "Enter PIN for {name}",
        },
        null,
        2,
      ) + "\n",
    );
    return dir;
  }

  test("real repository passes i18n check cleanly", () => {
    const res = runCheck();
    expect(res.errors).toEqual([]);
    expect(res.ok).toBe(true);
  });

  test("generate + check succeeds on valid temp workspace and catches stale generated files", () => {
    const dir = makeTempRepo();
    try {
      const gen = runGenerate(dir);
      expect(gen.keyCount).toBe(4);
      expect(gen.localeCount).toBe(1);
      expect(runCheck(dir).ok).toBe(true);

      // Mutate generated file to trigger freshness failure.
      writeFileSync(join(dir, "src", "lib", "i18n", "generated.ts"), "// stale\n");
      const stale = runCheck(dir);
      expect(stale.ok).toBe(false);
      expect(stale.errors.some((e) => e.includes("out of date"))).toBe(true);
      expect(runCheck(dir, { skipFreshness: true }).ok).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("check rejects disallowed locale directories, unsorted JSON, key drift, placeholder mismatch, and missing CLDR plurals", () => {
    // 1. Disallowed locale directory
    const dirDisallowed = makeTempRepo();
    try {
      mkdirSync(join(dirDisallowed, "locales", "he"), { recursive: true });
      writeFileSync(join(dirDisallowed, "locales", "he", "common.json"), "{}\n");
      const res = runCheck(dirDisallowed, { skipFreshness: true });
      expect(res.ok).toBe(false);
      expect(res.errors.some((e) => e.includes("disallowed locale"))).toBe(true);
    } finally {
      rmSync(dirDisallowed, { recursive: true, force: true });
    }

    // 2. Unsorted keys
    const dirUnsorted = makeTempRepo();
    try {
      writeFileSync(
        join(dirUnsorted, "locales", "en", "common.json"),
        '{\n  "profile.pin.enter": "Enter PIN for {name}",\n  "common.cancel": "Cancel",\n  "common.default": "Default",\n  "media.episodes": { "one": "{count} Episode", "other": "{count} Episodes" }\n}\n',
      );
      const res = runCheck(dirUnsorted, { skipFreshness: true });
      expect(res.ok).toBe(false);
      expect(res.errors.some((e) => e.includes("not sorted"))).toBe(true);
    } finally {
      rmSync(dirUnsorted, { recursive: true, force: true });
    }

    // 3. Missing key, extra key, placeholder mismatch, and missing Arabic CLDR plural categories
    const dirBadAr = makeTempRepo();
    try {
      mkdirSync(join(dirBadAr, "locales", "ar"), { recursive: true });
      writeFileSync(
        join(dirBadAr, "locales", "ar", "common.json"),
        JSON.stringify(
          {
            "common.cancel": "إلغاء",
            "extra.unknown": "extra",
            "media.episodes": {
              one: "{count} حلقة",
              other: "حلقات بدون رقم",
            },
            "profile.pin.enter": "أدخل رمز PIN لـ {wrong}",
          },
          null,
          2,
        ) + "\n",
      );
      const res = runCheck(dirBadAr, { skipFreshness: true });
      expect(res.ok).toBe(false);
      expect(res.errors.some((e) => e.includes('missing key "common.default"'))).toBe(true);
      expect(res.errors.some((e) => e.includes('extra key "extra.unknown"'))).toBe(true);
      expect(res.errors.some((e) => e.includes("placeholder mismatch") && e.includes("profile.pin.enter"))).toBe(true);
      expect(res.errors.some((e) => e.includes("placeholder mismatch") && e.includes("media.episodes"))).toBe(true);
      expect(res.errors.some((e) => e.includes('missing required CLDR plural category "zero"'))).toBe(true);
      expect(res.errors.some((e) => e.includes('missing required CLDR plural category "two"'))).toBe(true);
      expect(res.errors.some((e) => e.includes('missing required CLDR plural category "few"'))).toBe(true);
      expect(res.errors.some((e) => e.includes('missing required CLDR plural category "many"'))).toBe(true);
    } finally {
      rmSync(dirBadAr, { recursive: true, force: true });
    }
  });

  test("buildXcstrings and buildSwiftL10n handle string/int/number specifiers, percent escaping, keywords, and multi-param plurals", () => {
    const loaded: LoadedCatalogs = {
      meta: {
        "common.default": { desc: "Default label with 100% literal" },
        "stats.ratio": { desc: "Completion ratio", params: { label: "string", pct: "number" } },
        "library.ownerItems": { desc: "Multi-param plural", params: { count: "int", owner: "string" } },
      },
      locales: ["en"],
      catalogs: {
        en: {
          "common.default": "100% Default",
          "stats.ratio": "{label}: {pct}%",
          "library.ownerItems": {
            one: "{owner} saved {count} title",
            other: "{owner} saved {count} titles",
          },
        },
      },
      errors: [],
    };

    const xc = JSON.parse(buildXcstrings(loaded));
    expect(xc.version).toBe("1.0");
    expect(xc.sourceLanguage).toBe("en");
    expect(xc.strings["common.default"].localizations.en.stringUnit.value).toBe("100% Default");
    expect(xc.strings["stats.ratio"].localizations.en.stringUnit.value).toBe("%1$@: %2$lf%%");
    expect(xc.strings["library.ownerItems"].localizations.en.stringUnit.value).toBe("%#@count@");
    expect(xc.strings["library.ownerItems"].localizations.en.substitutions.count.argNum).toBe(2);
    expect(xc.strings["library.ownerItems"].localizations.en.substitutions.count.formatSpecifier).toBe("lld");
    expect(xc.strings["library.ownerItems"].localizations.en.substitutions.count.variations.plural.one.stringUnit.value).toBe(
      "%1$@ saved %arg title",
    );

    const swift = buildSwiftL10n(loaded);
    expect(swift).toContain("public static var `default`: String");
    expect(swift).toContain('PolarL10n.string("common.default", defaultValue: "100% Default")');
    expect(swift).toContain("public static func ratio(label: String, pct: Double) -> String");
    expect(swift).toContain('PolarL10n.format("stats.ratio", defaultValue: "%1$@: %2$lf%%", label, pct)');
    expect(swift).toContain("public static func ownerItems(owner: String, count: Int) -> String");
    expect(swift).toContain('PolarL10n.format("library.ownerItems", defaultValue: "%1$@ saved %2$lld titles", owner, Int64(count))');
  });

  test("dynamically discovers extra domain files, merges locales/_meta/*.json, and enforces domain filename parity", () => {
    const dir = makeTempRepo();
    try {
      mkdirSync(join(dir, "locales", "_meta"), { recursive: true });
      writeFileSync(
        join(dir, "locales", "en", "apple_settings.json"),
        JSON.stringify({ "apple.settings.haptics": "Haptic feedback" }, null, 2) + "\n",
      );
      writeFileSync(
        join(dir, "locales", "_meta", "apple_settings.json"),
        JSON.stringify(
          { "apple.settings.haptics": { desc: "Toggle for iOS haptics", platforms: ["apple"] } },
          null,
          2,
        ) + "\n",
      );

      // Matching non-en locale with exact same domain files passes.
      mkdirSync(join(dir, "locales", "ja"), { recursive: true });
      writeFileSync(
        join(dir, "locales", "ja", "common.json"),
        JSON.stringify(
          {
            "common.cancel": "キャンセル",
            "common.default": "デフォルト",
            "media.episodes": { other: "{count}エピソード" },
            "profile.pin.enter": "{name}のPINを入力",
          },
          null,
          2,
        ) + "\n",
      );
      writeFileSync(
        join(dir, "locales", "ja", "apple_settings.json"),
        JSON.stringify({ "apple.settings.haptics": "触覚フィードバック" }, null, 2) + "\n",
      );

      const gen = runGenerate(dir);
      expect(gen.keyCount).toBe(5);
      expect(gen.localeCount).toBe(2);
      expect(runCheck(dir).ok).toBe(true);

      // Missing domain file or extra domain file in non-en locale fails check.
      rmSync(join(dir, "locales", "ja", "apple_settings.json"));
      writeFileSync(
        join(dir, "locales", "ja", "extra_domain.json"),
        JSON.stringify({ "apple.settings.haptics": "触覚フィードバック" }, null, 2) + "\n",
      );
      const mismatch = runCheck(dir, { skipFreshness: true });
      expect(mismatch.ok).toBe(false);
      expect(mismatch.errors.some((e) => e.includes('missing domain file "apple_settings.json"'))).toBe(true);
      expect(mismatch.errors.some((e) => e.includes('extra domain file "extra_domain.json"'))).toBe(true);

      // Duplicate metadata key across _meta.json and _meta/*.json fails check.
      writeFileSync(
        join(dir, "locales", "_meta", "dup.json"),
        JSON.stringify({ "common.cancel": { desc: "Duplicate cancel" } }, null, 2) + "\n",
      );
      const dup = runCheck(dir, { skipFreshness: true });
      expect(dup.ok).toBe(false);
      expect(dup.errors.some((e) => e.includes("duplicate metadata key") && e.includes("common.cancel"))).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("pseudo-localization preserves placeholders and expands en-XA by at least 35%", () => {
    const src = "Enter PIN for {name}";
    const xa = pseudoAccent(src);
    expect(xa).toContain("{name}");
    expect(xa.length).toBeGreaterThanOrEqual(Math.ceil(src.length * 1.35));

    const xb = pseudoRtl(src);
    expect(xb).toContain("{name}");
    expect(xb.includes("\u202B")).toBe(true);
    expect(xb.includes("\u202C")).toBe(true);
  });
});
