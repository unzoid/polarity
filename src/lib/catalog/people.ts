import { t, type TranslateFn } from "../i18n";
import { formatDate } from "../i18n/format";
import type { Extra, Meta, MetaPreview, PersonPage } from "../types";

export function personIds(meta: Pick<Meta, "people" | "crew"> | undefined): ReadonlyMap<string, number> {
  const ids = new Map<string, number>();
  const clash = new Set<string>();
  for (const p of [...(meta?.people ?? []), ...(meta?.crew ?? [])]) {
    if (p.tmdbId == null) continue;
    const had = ids.get(p.name);
    if (had != null && had !== p.tmdbId) clash.add(p.name);
    else ids.set(p.name, p.tmdbId);
  }
  for (const name of clash) ids.delete(name);
  return ids;
}

export const BIO_PREVIEW = 420;

const SENTENCE_RE = /[^.!?\n]+[.!?]*["”’)]*\s*|\n+/g;
const DAY_RE = /^(\d{4})-(\d{2})-(\d{2})/;
const CREDIT_YEAR_RE = /\d{4}/;
export function bioPreview(text: string | undefined, max = BIO_PREVIEW): { text: string; more: boolean } {
  const bio = (text ?? "").trim();
  if (bio.length <= max) return { text: bio, more: false };
  const sentences = bio.match(SENTENCE_RE) ?? [bio];
  let out = "";
  for (const s of sentences) {
    if ((out + s).trimEnd().length > max) break;
    out += s;
  }
  out = out.trim();
  if (!out) {
    const cut = bio.slice(0, max);
    out = `${cut.slice(0, Math.max(cut.lastIndexOf(" "), max / 2)).trimEnd()}…`;
  }
  return { text: out, more: true };
}

export function lifeFacts(p: Pick<PersonPage, "born" | "died" | "birthplace" | "knownFor">, translate: TranslateFn = t): string[] {
  const facts: string[] = [];
  if (p.knownFor) facts.push(p.knownFor);
  const born = formatDate(p.born);
  const died = formatDate(p.died);
  if (born && died) facts.push(`${born} – ${died}`);
  else if (born) facts.push(translate("detail.person.bornDate", { date: born }));
  else if (died) facts.push(translate("detail.person.diedDate", { date: died }));
  if (p.birthplace) facts.push(p.birthplace);
  return facts;
}

export interface Filmography { key: "acting" | "directing" | "writing"; title: string; items: MetaPreview[] }

export function filmography(p: Pick<PersonPage, "acting" | "directing" | "writing" | "knownFor">, translate: TranslateFn = t): Filmography[] {
  const rows: Filmography[] = [
    { key: "acting", title: translate("detail.person.acting"), items: p.acting ?? [] },
    { key: "directing", title: translate("detail.person.directing"), items: p.directing ?? [] },
    { key: "writing", title: translate("detail.person.writing"), items: p.writing ?? [] },
  ];
  const lead = p.knownFor === "Directing" || p.knownFor === "Creator" ? "directing" : p.knownFor === "Writing" ? "writing" : "acting";
  return rows.sort((a, b) => Number(b.key === lead) - Number(a.key === lead)).filter((r) => r.items.length > 0);
}

const parseDay = (iso?: string) => {
  const m = iso ? DAY_RE.exec(iso) : null;
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : undefined;
};

export function yearsBetween(from: string | undefined, to?: string, now = new Date()): number | undefined {
  const a = parseDay(from);
  const b = to ? parseDay(to) : [now.getFullYear(), now.getMonth() + 1, now.getDate()];
  if (!a || !b) return undefined;
  const years = b[0] - a[0] - (b[1] < a[1] || (b[1] === a[1] && b[2] < a[2]) ? 1 : 0);
  return years >= 0 && years < 130 ? years : undefined;
}

export function personFacts(p: Pick<PersonPage, "born" | "died" | "birthplace" | "knownFor">, now = new Date(), translate: TranslateFn = t): [string, string][] {
  const rows: [string, string][] = [];
  const born = formatDate(p.born);
  const died = formatDate(p.died);
  const age = yearsBetween(p.born, p.died, now);
  if (born) rows.push([translate("detail.person.born"), p.died || age == null ? born : translate("detail.person.bornAge", { date: born, age })]);
  if (died) rows.push([translate("detail.person.died"), age == null ? died : translate("detail.person.diedAged", { date: died, age })]);
  if (p.birthplace) rows.push([translate("detail.person.birthplace"), p.birthplace]);
  if (p.knownFor) rows.push([translate("detail.person.knownFor"), p.knownFor]);
  return rows;
}

export function professions(p: Pick<PersonPage, "acting" | "directing" | "writing" | "knownFor">, translate: TranslateFn = t): string[] {
  const noun = {
    acting: translate("detail.person.actor"),
    directing: p.knownFor === "Creator" ? translate("detail.creator") : translate("detail.director"),
    writing: translate("detail.person.writer"),
  };
  return filmography(p, translate).map((r) => noun[r.key]);
}

export interface CreditLine { item: MetaPreview; role?: string; episodes?: number; year?: number }

function linesOf(p: Pick<PersonPage, "roles">, row: Filmography): CreditLine[] {
  const roles = new Map((p.roles ?? []).filter((r) => r.list === row.key).map((r) => [r.id, r]));
  return row.items.map((item) => {
    const r = roles.get(item.id);
    const year = Number(item.releaseInfo ? CREDIT_YEAR_RE.exec(item.releaseInfo)?.[0] : undefined) || undefined;
    return { item, role: r?.name, episodes: r?.episodes, year };
  });
}

export const creditLines = (p: Pick<PersonPage, "roles">, row: Filmography): CreditLine[] =>
  linesOf(p, row).sort((a, b) => (b.year ?? -Infinity) - (a.year ?? -Infinity));

export function knownForLines(p: Pick<PersonPage, "acting" | "directing" | "writing" | "knownFor" | "roles">, count = 6): CreditLine[] {
  const lead = filmography(p)[0];
  if (!lead) return [];
  const lines = linesOf(p, lead);
  const guest = (l: CreditLine) => l.item.type === "series" && l.episodes != null && l.episodes <= 2;
  return [...lines.filter((l) => !guest(l)), ...lines.filter(guest)].slice(0, count);
}

export const episodeCount = (n: number, translate: TranslateFn = t) => translate("detail.episode.countLower", { count: n });
export const extraKind = (kind: string, translate: TranslateFn = t) => kind.trim() || translate("detail.extraKindVideo");
export const extraStill = (e: Pick<Extra, "key">) => `https://i.ytimg.com/vi/${encodeURIComponent(e.key)}/mqdefault.jpg`;
export const extraStills = (e: Pick<Extra, "key">): string[] => [
  `https://i.ytimg.com/vi/${encodeURIComponent(e.key)}/hqdefault.jpg`,
  extraStill(e),
];
