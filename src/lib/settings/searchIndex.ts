import { getLocale, t, type LocaleCode } from "../i18n";
import { englishPageLabel, sectionOf, type PageId } from "./pages";
import { ACTIONS, englishActionLabel } from "./keybinds";
import { SETTINGS } from "./schema";

/**
 * Every individual setting, for the settings search: the schema's entries, then each shortcut.
 * A result scrolls to the row marked `data-setting={id}`, or else to the row titled `title`.
 */
export type SettingEntry = {
  id: string;
  title: string;
  page: PageId;
  keywords?: string;
  /** English fallback title so English queries still match when the UI is in another language. */
  englishTitle?: string;
};

let cachedLocale: LocaleCode | undefined;
let cachedIndex: SettingEntry[] | undefined;

function getSettingsIndex(): SettingEntry[] {
  const locale = getLocale();
  if (!cachedIndex || cachedLocale !== locale) {
    const rows: SettingEntry[] = SETTINGS.map((def) => {
      const sec = sectionOf(def.page, def.id);
      const localizedKw = def.keywordsKey ? t(def.keywordsKey) : "";
      const extraKeywords = [
        localizedKw,
        def.keywords ?? "",
        def.caption ?? "",
        sec?.label ?? "",
        sec?.englishLabel ?? "",
        englishPageLabel(def.page),
      ]
        .filter(Boolean)
        .join(" ");
      return {
        id: def.id,
        title: def.title,
        englishTitle: def.englishTitle,
        page: def.page,
        keywords: extraKeywords,
      };
    });
    const shortcuts: SettingEntry[] = ACTIONS.map((a) => ({
      id: `shortcut:${a.id}`,
      title: a.label,
      englishTitle: englishActionLabel(a.id),
      page: "controls",
      keywords: `keyboard shortcut keybind hotkey ${t("settings.controls.shortcuts.title")} ${englishPageLabel("controls")}`,
    }));
    cachedIndex = [...rows, ...shortcuts];
    cachedLocale = locale;
  }
  return cachedIndex;
}

const WORD_SPLIT_RE = /[\s\p{P}]+/u;

/**
 * Settings matching a query, best first: localized title matches, then English fallback title
 * matches, then matches on the localized or English page name and keywords.
 */
export function searchSettings(query: string, pageLabel: (id: PageId) => string, pages: Set<PageId>) {
  const q = query.trim().toLowerCase();
  if (!q) return [];
  const scored: { entry: SettingEntry; score: number; i: number }[] = [];
  getSettingsIndex().forEach((entry, i) => {
    if (!pages.has(entry.page)) return;
    const title = entry.title.toLowerCase();
    const enTitle = (entry.englishTitle ?? "").toLowerCase();
    const score = title.startsWith(q)
      ? 0
      : title.split(WORD_SPLIT_RE).some((w) => w.startsWith(q))
        ? 1
        : title.includes(q)
          ? 2
          : enTitle && (enTitle.startsWith(q) || enTitle.split(WORD_SPLIT_RE).some((w) => w.startsWith(q)) || enTitle.includes(q))
            ? 2.5
            : `${pageLabel(entry.page)} ${entry.keywords ?? ""}`.toLowerCase().includes(q)
              ? 3
              : -1;
    if (score >= 0) scored.push({ entry, score, i });
  });
  return scored.sort((a, b) => a.score - b.score || a.i - b.i).map((s) => s.entry);
}
