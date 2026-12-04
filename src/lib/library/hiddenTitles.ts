import { contentType, isRecord, listOf, str } from "../parse";
import { getPrefs, setPrefs, usePref } from "../settings/prefs";
import { createListeners } from "../store";
import type { ContentType, MetaPreview } from "../types";
import { uniqueBy } from "./_shared";

export interface HiddenTitle { id: string; type: ContentType; name: string; at: number; }

export const HIDDEN_LIMIT = 300;
const NAME_MAX = 120;

export function readHiddenTitles(stored: string): HiddenTitle[] {
  if (!stored) return [];
  let v: unknown;
  try {
    v = JSON.parse(stored);
  } catch {
    return [];
  }
  const items = listOf(v, (r): HiddenTitle | undefined => {
    if (!isRecord(r)) return;
    const [id, type] = [str(r.id), contentType(r.type)];
    return id && type
      ? { id, type, name: typeof r.name === "string" ? r.name.slice(0, NAME_MAX) : "", at: typeof r.at === "number" ? r.at : 0 }
      : undefined;
  });
  return uniqueBy(items, (h) => h.id).sort((a, b) => b.at - a.at).slice(0, HIDDEN_LIMIT);
}

export const writeHiddenTitles = (list: readonly HiddenTitle[]) => (list.length ? JSON.stringify(list) : "");
export const withHidden = (list: readonly HiddenTitle[], item: Pick<MetaPreview, "id" | "type" | "name">, at: number): HiddenTitle[] =>
  [{ id: item.id, type: item.type, name: item.name.slice(0, NAME_MAX), at }, ...list.filter((h) => h.id !== item.id)].slice(0, HIDDEN_LIMIT);
export const withoutHidden = (list: readonly HiddenTitle[], id: string) => list.filter((h) => h.id !== id);

const hiddenListeners = createListeners<[MetaPreview]>();
export const onTitleHidden = hiddenListeners.subscribe;

export function hideTitle(item: MetaPreview) {
  setPrefs({ hiddenTitles: writeHiddenTitles(withHidden(readHiddenTitles(getPrefs().hiddenTitles), item, Date.now())) });
  hiddenListeners.emit(item);
}

export function unhideTitle(id: string) {
  const list = readHiddenTitles(getPrefs().hiddenTitles);
  if (list.some((h) => h.id === id)) setPrefs({ hiddenTitles: writeHiddenTitles(withoutHidden(list, id)) });
}

let cache: { raw: string; list: HiddenTitle[]; ids: ReadonlySet<string> } | undefined;
function parsedHidden(raw: string) {
  if (cache?.raw !== raw) {
    const list = readHiddenTitles(raw);
    cache = { raw, list, ids: new Set(list.map((h) => h.id)) };
  }
  return cache;
}

export const useHiddenTitles = (): HiddenTitle[] => parsedHidden(usePref("hiddenTitles")).list;
export const useHiddenIds = (): ReadonlySet<string> => parsedHidden(usePref("hiddenTitles")).ids;
export const useIsHidden = (id: string) => useHiddenIds().has(id);
