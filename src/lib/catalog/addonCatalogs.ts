import { strings } from "../parse";
import type { CatalogExtra, ContentType, InstalledAddon } from "../types";

export interface AddonCatalog {
  addon: string;
  addonName: string;
  type: ContentType;
  id: string;
  name: string;
  genre: boolean;
  genres: string[];
  genreRequired: boolean;
  pages: boolean;
  search: boolean;
  searchRequired: boolean;
  unusable: boolean;
}

export interface HomeCatalogs { on: string[]; order: string[] }

const TYPES: readonly string[] = ["movie", "series"] satisfies ContentType[];
const KNOWN = ["genre", "skip", "search"];
const text = (v: unknown) => (typeof v === "string" && v.trim() ? v.trim() : undefined);

function extras(raw: unknown): CatalogExtra[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((e): CatalogExtra[] => {
    const name = text((e as CatalogExtra)?.name);
    if (!name) return [];
    const options = (e as CatalogExtra).options;
    return [{ name, options: Array.isArray(options) ? options.filter((o): o is string => !!text(o)) : undefined, isRequired: (e as CatalogExtra).isRequired === true }];
  });
}

export function addonCatalogs(addons: readonly InstalledAddon[]): AddonCatalog[] {
  const seen = new Set<string>();
  const out: AddonCatalog[] = [];
  for (const { manifest } of addons) {
    if (!Array.isArray(manifest.catalogs)) continue;
    for (const raw of manifest.catalogs) {
      const id = text(raw?.id);
      if (!id || !TYPES.includes(raw?.type)) continue;
      const extra = extras(raw.extra);
      const find = (name: string) => extra.find((e) => e.name === name);
      const catalog: AddonCatalog = {
        addon: manifest.id, addonName: manifest.name, type: raw.type as ContentType, id, name: text(raw.name) ?? id,
        genre: !!find("genre"), genres: find("genre")?.options ?? [], genreRequired: !!find("genre")?.isRequired,
        pages: !!find("skip"), search: !!find("search"), searchRequired: !!find("search")?.isRequired,
        unusable: extra.some((e) => e.isRequired && !KNOWN.includes(e.name)) || !!find("skip")?.isRequired,
      };
      const key = catalogKey(catalog);
      if (!seen.has(key)) out.push(catalog);
      seen.add(key);
    }
  }
  return out;
}

export const catalogKey = (c: Pick<AddonCatalog, "addon" | "type" | "id">) => JSON.stringify([c.addon, c.type, c.id]);
export const catalogTitle = (c: AddonCatalog) => `${c.name} · ${c.addonName}`;
export const homeReady = (c: AddonCatalog) => !c.unusable && !c.genreRequired && !c.searchRequired;
export const browsable = (c: AddonCatalog) => !c.unusable && !c.searchRequired && (!c.genreRequired || c.genres.length > 0);
export const searchable = (c: AddonCatalog) => c.search && !c.unusable && !c.genreRequired;

export function catalogExtra(c: AddonCatalog, want: { genre?: string; skip?: number; search?: string }): [string, string][] {
  const out: [string, string][] = [];
  if (want.search && c.search) out.push(["search", want.search]);
  const genre = want.genre ?? (c.genreRequired ? c.genres[0] : undefined);
  if (genre && c.genre) out.push(["genre", genre]);
  if (want.skip && c.pages) out.push(["skip", String(want.skip)]);
  return out;
}

export function readHomeCatalogs(stored: string): HomeCatalogs {
  try {
    const v = JSON.parse(stored) as Partial<HomeCatalogs>;
    return { on: strings(v?.on), order: strings(v?.order) };
  } catch {
    return { on: [], order: [] };
  }
}

export const writeHomeCatalogs = (s: HomeCatalogs) => JSON.stringify(s);

export function addonHomeCatalogs(catalogs: readonly AddonCatalog[], setting: HomeCatalogs, addon: string): AddonCatalog[] {
  const own = catalogs.filter((c) => c.addon === addon && homeReady(c));
  const at = (c: AddonCatalog) => {
    const i = setting.order.indexOf(catalogKey(c));
    return i < 0 ? setting.order.length + own.indexOf(c) : i;
  };
  return [...own].sort((a, b) => at(a) - at(b));
}

export function homeCatalogs(catalogs: readonly AddonCatalog[], setting: HomeCatalogs): AddonCatalog[] {
  return [...new Set(catalogs.map((c) => c.addon))].filter((a) => setting.on.includes(a)).flatMap((a) => addonHomeCatalogs(catalogs, setting, a));
}

export const withAddonOnHome = (setting: HomeCatalogs, addon: string, on: boolean): HomeCatalogs => {
  const rest = setting.on.filter((a) => a !== addon);
  return { ...setting, on: on ? [...rest, addon] : rest };
};

export function withCatalogMoved(catalogs: readonly AddonCatalog[], setting: HomeCatalogs, catalog: AddonCatalog, by: -1 | 1): HomeCatalogs {
  const list = addonHomeCatalogs(catalogs, setting, catalog.addon).map(catalogKey);
  const from = list.indexOf(catalogKey(catalog));
  const to = from + by;
  if (from < 0 || to < 0 || to >= list.length) return setting;
  [list[from], list[to]] = [list[to], list[from]];
  return { ...setting, order: [...setting.order.filter((k) => !list.includes(k)), ...list] };
}
