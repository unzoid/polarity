import "./storageStub";
import { describe, expect, test } from "bun:test";
import type { Anime, ChainLink, MediaFormat, RelationType } from "../src/lib/anime/anilist";
import { comesOut } from "../src/lib/anime/format";
import { relatedRows, type FranchiseTabs, type RelatedRows } from "../src/lib/anime/relatedRows";
import { walkSeasons } from "../src/lib/anime/seasons";

type Made = { id: number; format: MediaFormat; episodes: number | null; type?: "ANIME" | "MANGA"; year: number };
const S1: Made = { id: 1, format: "TV", episodes: 12, year: 2001 };
const OVA: Made = { id: 2, format: "OVA", episodes: 1, year: 2002 };
const S2: Made = { id: 3, format: "TV", episodes: 12, year: 2003 };
const FILM: Made = { id: 4, format: "MOVIE", episodes: 1, year: 2004 };
const S3: Made = { id: 5, format: "TV", episodes: 12, year: 2005 };
const SIDE_FILM: Made = { id: 6, format: "MOVIE", episodes: 1, year: 2004 };
const SPIN_OFF: Made = { id: 7, format: "ONA", episodes: 10, year: 2006 };
const MANGA: Made = { id: 8, format: "MANGA", episodes: null, type: "MANGA", year: 2000 };
const CHAIN = [S1, OVA, S2, FILM, S3];

const card = (m: Made) => ({ id: m.id, type: m.type ?? "ANIME", format: m.format, episodes: m.episodes, seasonYear: m.year, title: { romaji: `Lantern Coast ${m.id}`, english: null, native: null }, coverImage: {} });
const link = (m: Made): ChainLink => {
  const i = CHAIN.indexOf(m);
  const edges = [
    ...(i > 0 ? [{ relationType: "PREQUEL", node: { id: CHAIN[i - 1].id, type: "ANIME", format: CHAIN[i - 1].format } }] : []),
    ...(i >= 0 && i < CHAIN.length - 1 ? [{ relationType: "SEQUEL", node: { id: CHAIN[i + 1].id, type: "ANIME", format: CHAIN[i + 1].format } }] : []),
  ];
  return { ...card(m), relations: { edges } } as unknown as ChainLink;
};
const page = (m: Made): Anime => {
  const i = CHAIN.indexOf(m), rel = (relationType: RelationType, n: Made) => ({ relationType, node: card(n) });
  return {
    ...card(m),
    relations: {
      edges: [
        ...(i > 0 ? [rel("PREQUEL", CHAIN[i - 1])] : []),
        ...(i >= 0 && i < CHAIN.length - 1 ? [rel("SEQUEL", CHAIN[i + 1])] : []),
        ...CHAIN.filter((c) => c !== m && Math.abs(CHAIN.indexOf(c) - i) > 1).map((c) => rel("OTHER", c)),
        rel("SIDE_STORY", SIDE_FILM), rel("SPIN_OFF", SPIN_OFF), rel("SOURCE", MANGA),
      ],
    },
    recommendations: { nodes: [] },
  } as unknown as Anime;
};
const ids = (cards: RelatedRows["also"]) => cards.map((c) => c.card.id);
const noCardLeadsBack = (rows: RelatedRows, f: FranchiseTabs) => {
  const tabs = new Set(f.seasons.map((s) => s.card.id));
  for (const c of [...rows.watchOrder, ...rows.also]) expect(tabs.has(c.card.id)).toBe(false);
};

describe("Watch Order, Also in This Franchise & comesOut (#193, #351)", () => {
  test("grouped franchise omits own tabs from Watch Order and Also rows from every active tab", async () => {
    for (const at of [S1, S2, FILM, S3]) {
      const walk = await walkSeasons(link(at), async (id) => link(CHAIN.find((c) => c.id === id)!));
      const f: FranchiseTabs = { seasons: walk.seasons, order: walk.order, active: at.id };
      expect(f.seasons.map((s) => s.card.id)).toEqual([1, 3, 4, 5]);
      const rows = relatedRows(page(at), f);
      expect(rows.watchOrder.map((c) => [c.card.id, c.label])).toEqual([[2, "OVA · 2002"]]);
      expect(ids(rows.also)).toEqual([SIDE_FILM.id, SPIN_OFF.id, MANGA.id]);
      noCardLeadsBack(rows, f);
    }
  });

  test("handles empty rows, loading chain, separate shows (#22), and comesOut formatting", () => {
    const only: Anime = { ...page(S1), relations: { edges: page(S1).relations.edges.filter((e) => e.node.id !== OVA.id && [1, 3].includes(e.node.id)) } };
    expect(relatedRows(only, { seasons: [{ card: card(S1) as never, label: "Season 1" }, { card: card(S2) as never, label: "Season 2" }], order: [card(S1) as never, card(S2) as never], active: S1.id }))
      .toEqual({ watchOrder: [], also: [] });

    const loadingF: FranchiseTabs = { seasons: [{ card: card(S2) as never, label: "Lantern Coast 3" }], active: S2.id, loading: true };
    const loadingRows = relatedRows(page(S2), loadingF);
    expect(loadingRows.watchOrder).toEqual([]);
    expect(ids(loadingRows.also)).not.toContain(OVA.id);
    expect(ids(loadingRows.also)).not.toContain(FILM.id);
    noCardLeadsBack(loadingRows, loadingF);

    const sep = relatedRows(page(S2));
    expect(ids(sep.watchOrder)).toEqual([OVA.id, FILM.id]);
    expect(sep.watchOrder.map((c) => c.label)).toEqual(["Prequel · OVA · 2002", "Sequel · Movie · 2004"]);
    expect(ids(sep.also)).toEqual([SIDE_FILM.id, SPIN_OFF.id, S1.id, S3.id, MANGA.id]);
    expect([...sep.watchOrder, ...sep.also].some((c) => c.card.id === S2.id)).toBe(false);

    const coming = { status: "NOT_YET_RELEASED" as const };
    expect(comesOut({ status: "FINISHED", startDate: { year: 2001 } })).toBeUndefined();
    expect(comesOut({ ...coming, season: "FALL", seasonYear: 2027, startDate: { year: 2027 } })).toBe("Comes out Fall 2027");
    expect(comesOut({ ...coming, startDate: { year: 2027 } })).toBe("Comes out 2027");
    expect(comesOut({ ...coming, startDate: { year: 2027, month: 1, day: 9 } })).toMatch(/^Comes out .*2027/);
    expect(comesOut({ ...coming, nextAiringEpisode: { episode: 1, airingAt: Date.UTC(2027, 0, 9, 12) / 1000, timeUntilAiring: 0 } })).toMatch(/^Comes out .*9.*2027/);
    expect(comesOut(coming)).toBe("Not out yet");
  });
});
