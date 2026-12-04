export const LIMIT_STEPS = [6, 9, 12, 14, 16] as const;

const AGES: Record<string, number> = {
  G: 0, PG: 8, "PG-13": 13, R: 17, "NC-17": 18,
  "TV-Y": 0, "TV-Y7": 7, "TV-Y7-FV": 7, "TV-G": 0, "TV-PG": 10, "TV-14": 14, "TV-MA": 17,
  U: 0, UC: 0, "12A": 12, R18: 18, AL: 0, TP: 0,
};
const UNRATED = new Set(["NR", "UNRATED", "NOT RATED", "N/A", "-"]);
const FILM_ORDER: Record<string, string[]> = {
  US: ["G", "PG", "PG-13", "R", "NC-17"],
  GB: ["U", "PG", "12A", "12", "15", "18"],
  DE: ["0", "6", "12", "16", "18"],
  NL: ["AL", "6", "9", "12", "14", "16", "18"],
  FR: ["U", "10", "12", "16", "18"],
};

export function minAge(certification: string | null | undefined): number | null {
  const c = (certification ?? "").trim().toUpperCase();
  if (!c || UNRATED.has(c)) return null;
  if (c in AGES) return AGES[c];
  const n = /^(?:FSK[\s-]*)?-?(\d{1,2})\+?$/.exec(c);
  return n ? Number(n[1]) : null;
}

export function allowed(certification: string | null | undefined, limit: number | null, hideUnrated: boolean): boolean {
  if (limit === null) return true;
  const age = minAge(certification);
  return age === null ? !hideUnrated : age <= limit;
}

export function regionOf(language: string | null | undefined): string {
  const region = (language ?? "").split("-")[1]?.trim().toUpperCase();
  return region && /^[A-Z]{2}$/.test(region) ? region : "US";
}

export function discoverBound(limit: number | null, region: string): { country: string; max: string } | null {
  if (limit === null) return null;
  const country = region in FILM_ORDER ? region : "US";
  const within = FILM_ORDER[country].filter((c) => (minAge(c) ?? Infinity) <= limit);
  const max = within[within.length - 1];
  return max ? { country, max } : null;
}
