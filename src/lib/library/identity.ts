import { IMDB_RE, uniqueBy } from "./_shared";

export type IdKind = "imdb" | "kitsu" | "anilist" | "mal";
export interface TitleId { kind: IdKind; value: string; }
export interface VideoRef { title: TitleId; season?: number; episode?: number; }
export interface AnimeLink { canonical: string; anilist: number; mal?: number; kitsu?: number; updatedAt: number; removed?: boolean; }

export function parseTitleId(id: string): TitleId | null {
  if (IMDB_RE.test(id)) return { kind: "imdb", value: id };
  const m = /^(kitsu|anilist|mal):(\d+)$/.exec(id);
  return m ? { kind: m[1] as IdKind, value: m[2] } : null;
}

export const formatTitleId = (t: TitleId) => (t.kind === "imdb" ? t.value : `${t.kind}:${t.value}`);

export function parseVideoId(id: string): VideoRef | null {
  const imdb = /^(tt\d+)(?::(\d+):(\d+))?$/.exec(id);
  if (imdb) {
    const title: TitleId = { kind: "imdb", value: imdb[1] };
    return imdb[2] !== undefined ? { title, season: Number(imdb[2]), episode: Number(imdb[3]) } : { title };
  }
  const kitsu = /^kitsu:(\d+)(?::(\d+))?$/.exec(id);
  if (!kitsu) return null;
  const title: TitleId = { kind: "kitsu", value: kitsu[1] };
  return kitsu[2] !== undefined ? { title, episode: Number(kitsu[2]) } : { title };
}

export function formatVideoId(v: VideoRef): string {
  const t = formatTitleId(v.title);
  if (v.episode === undefined) return t;
  return v.title.kind === "imdb" ? `${t}:${v.season ?? 1}:${v.episode}` : `${t}:${v.episode}`;
}

export const titleOfVideo = (videoId: string) => {
  const v = parseVideoId(videoId);
  return v ? formatTitleId(v.title) : videoId;
};

export function aliasesOf(link: AnimeLink): [string, string][] {
  const out: [string, string][] = [[`anilist:${link.anilist}`, link.canonical]];
  if (link.mal !== undefined) out.push([`mal:${link.mal}`, link.canonical]);
  const kitsu = link.kitsu !== undefined ? `kitsu:${link.kitsu}` : undefined;
  if (kitsu && kitsu !== link.canonical) out.push([kitsu, link.canonical]);
  return out;
}

export function aliasTable(links: Iterable<AnimeLink>): Map<string, string> {
  const table = new Map<string, string>();
  for (const l of [...links].filter((l) => !l.removed).sort((a, b) => a.updatedAt - b.updatedAt)) {
    for (const [from, to] of aliasesOf(l)) if (!IMDB_RE.test(from)) table.set(from, to);
  }
  return table;
}

export function canonicalId(id: string, aliases: ReadonlyMap<string, string>): string {
  let cur = id;
  for (let i = 0; i < 4; i++) {
    if (IMDB_RE.test(cur)) return cur;
    const next = aliases.get(cur);
    if (next === undefined || next === cur) return cur;
    cur = next;
  }
  return id;
}

export const sameTitle = (a: string, b: string, aliases: ReadonlyMap<string, string>) =>
  canonicalId(a, aliases) === canonicalId(b, aliases);

export const dedupeByTitle = <T>(items: T[], idOf: (t: T) => string, aliases: ReadonlyMap<string, string>): T[] =>
  uniqueBy(items, (it) => canonicalId(idOf(it), aliases));
