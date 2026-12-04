const names = new Intl.DisplayNames(undefined, { type: "language" });

/** ISO 639-2 codes addons/mpv use (`eng`, `pob`) → 639-1 where we know them. */
export const ISO3: Record<string, string> = {
  eng: "en", spa: "es", spn: "es", fre: "fr", fra: "fr", ger: "de", deu: "de", ita: "it", por: "pt", pob: "pt-BR",
  dut: "nl", nld: "nl", pol: "pl", rus: "ru", tur: "tr", ara: "ar", heb: "he", jpn: "ja", kor: "ko", chi: "zh",
  zho: "zh", swe: "sv", dan: "da", nor: "no", fin: "fi", gre: "el", ell: "el", hun: "hu", cze: "cs", ces: "cs",
  rum: "ro", ron: "ro", ukr: "uk", vie: "vi", tha: "th", ind: "id", hin: "hi", per: "fa", fas: "fa", bul: "bg",
  hrv: "hr", srp: "sr", slv: "sl", slo: "sk", slk: "sk", may: "ms", msa: "ms",
};

/** Languages offered as preferences, in the order people are most likely to look. */
export const PREFERRED_LANGUAGES = [
  "en", "es", "fr", "de", "it", "pt", "pt-BR", "nl", "sv", "da", "no", "fi", "pl", "cs", "sk", "hu", "ro", "bg",
  "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "th", "vi", "id", "ms", "ja", "ko", "zh",
];

const nameCache = new Map<string, string | undefined>();

export function languageName(code?: string) {
  if (!code || code === "und") return undefined;
  const hit = nameCache.get(code);
  if (hit !== undefined || nameCache.has(code)) return hit;
  const norm = ISO3[code.toLowerCase()] ?? code;
  let out: string;
  try {
    out = names.of(norm) ?? code;
  } catch {
    out = code;
  }
  if (nameCache.size >= 256) nameCache.clear();
  nameCache.set(code, out);
  return out;
}

/** Normalize a language code to lowercase ISO 639-1/BCP-47 for fast matching. */
export function normalizeLangCode(code: string): string {
  const low = code.toLowerCase();
  const mapped = ISO3[low];
  return mapped ? mapped.toLowerCase() : low;
}

/** Primary language subtag before `-` (zero-alloc). */
export function langBase(norm: string): string {
  const dash = norm.indexOf("-");
  return dash < 0 ? norm : norm.slice(0, dash);
}

/** Does a track/addon language code (`eng`, `en`, `pt-BR`) match a preference (`en`)? */
export function langMatches(code: string | undefined, pref: string) {
  if (!code || !pref) return false;
  const norm = normalizeLangCode(code);
  const want = pref.toLowerCase();
  if (norm === want) return true;
  return langBase(norm) === langBase(want);
}

/** Settings → Anime's "Same as other titles": the language under Subtitles & Audio (#235). */
export const SAME_AS_OTHERS = "same";
/** "Original language" (Settings → Anime, #235; Subtitles & Audio, #326): the one the title was made in. */
export const ORIGINAL_LANGUAGE = "original";
