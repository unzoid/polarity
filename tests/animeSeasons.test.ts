import { describe, expect, test } from "bun:test";
import type { ChainLink, MediaFormat } from "../src/lib/anime/anilist";
import { isSeason, nothingKnownYet, walkSeasons } from "../src/lib/anime/seasons";

function entry(id: number, format: MediaFormat, episodes: number | null, prequel?: number, sequel?: number, prequelFormat?: MediaFormat): ChainLink {
  const edges = [
    ...(prequel ? [{ relationType: "PREQUEL", node: { id: prequel, type: "ANIME", format: prequelFormat ?? "TV" } }] : []),
    ...(sequel ? [{ relationType: "SEQUEL", node: { id: sequel, type: "ANIME", format: "TV" } }] : []),
  ];
  return { id, format, episodes, title: { romaji: `e${id}`, english: null, native: null }, relations: { edges } } as unknown as ChainLink;
}

type Made = Partial<ChainLink> & { id: number; romaji: string; english?: string };
const EMBER: Made[] = [
  { id: 10, format: "MOVIE", episodes: 1, romaji: "Ember Coast 0", english: "EMBER COAST 0" },
  { id: 11, format: "TV", episodes: 12, romaji: "Ember Coast", english: "Ember Coast" },
  { id: 12, format: "OVA", episodes: 1, romaji: "Ember Coast: Umibe", english: "Ember Coast: By the Sea" },
  { id: 13, format: "TV", episodes: 12, romaji: "Ember Coast 2nd Season", english: "Ember Coast Season 2" },
  { id: 14, format: "TV", episodes: 12, romaji: "Ember Coast: Kiri no Shou - Zenpen", english: "Ember Coast Season 3: The Mist Arc Part 1" },
  { id: 15, format: null, episodes: null, status: "NOT_YET_RELEASED", startDate: { year: 2027, month: 1 }, romaji: "Ember Coast: Kiri no Shou - Kouhen" },
  { id: 16, format: "TV", episodes: null, status: "NOT_YET_RELEASED", description: null, romaji: "Ember Coast: Saigo no Shou" },
];
function ember(i: number): ChainLink {
  const { romaji, english, ...m } = EMBER[i];
  const edges = [
    ...(i > 0 ? [{ relationType: "PREQUEL", node: { id: EMBER[i - 1].id, type: "ANIME", format: EMBER[i - 1].format } }] : []),
    ...(i < EMBER.length - 1 ? [{ relationType: "SEQUEL", node: { id: EMBER[i + 1].id, type: "ANIME", format: EMBER[i + 1].format } }] : []),
  ];
  return { status: "FINISHED", ...m, type: "ANIME", title: { romaji, english: english ?? null, native: null }, relations: { edges } } as unknown as ChainLink;
}
const emberWalk = (i: number) => walkSeasons(ember(i), async (id) => ember(EMBER.findIndex((m) => m.id === id)));

describe("season walk (#351)", () => {
  test("isSeason, 1-ep ONA skip, partial failures, preloaded neighbours, and side branches", async () => {
    expect([
      isSeason({ format: "ONA", episodes: 12 }), isSeason({ format: "ONA", episodes: null }),
      isSeason({ format: "TV_SHORT", episodes: 2 }), isSeason({ format: "OVA", episodes: 12 }), isSeason({ format: "MOVIE", episodes: 1 }),
    ]).toEqual([true, true, false, false, true]);

    const onaMap = new Map([[167404, entry(167404, "ONA", 1, undefined, 21)]]);
    const w1 = await walkSeasons(entry(21, "TV", null, 167404, undefined, "ONA"), async (id) => onaMap.get(id)!);
    expect([w1.seasons.map((s) => [s.card.id, s.label]), w1.complete]).toEqual([[[21, "Season 1"]], true]);

    const partial = new Map([[2, entry(2, "TV", 12, 1, 3)]]);
    const w2 = await walkSeasons(entry(1, "TV", 12, undefined, 2), async (id) => { const e = partial.get(id); if (!e) throw new Error("429"); return e; });
    expect([w2.seasons.map((s) => s.label), w2.complete]).toEqual([["Season 1", "Season 2"], false]);

    const second = entry(2, "TV", 12, 1), first = entry(1, "TV", 12, undefined, 2);
    first.relations.edges[0].node.full = second;
    let asked = 0;
    const w3 = await walkSeasons(first, async () => { asked++; throw new Error("not needed"); });
    expect([w3.seasons.map((s) => s.card.id), asked]).toEqual([[1, 2], 0]);

    const side = entry(3, "MOVIE", 1, 1), b1 = entry(1, "TV", 12, undefined, 2), b2 = entry(2, "TV", 12, 1);
    b1.relations.edges.unshift({ relationType: "SEQUEL", node: { id: 3, type: "ANIME", format: "MOVIE" } });
    const branch = new Map([[1, b1], [2, b2], [3, side]]);
    expect((await walkSeasons(b2, async (id) => branch.get(id)!)).seasons.map((s) => s.card.id)).toEqual([1, 2]);
  });

  test("consistent tabs/order from any entry, announced English title inference, OVA & unknown omission", async () => {
    const walks = await Promise.all(EMBER.map((_, i) => emberWalk(i)));
    for (const walk of walks) {
      expect(walk.seasons.map((s) => [s.card.id, s.label])).toEqual([[10, "Movie"], [11, "Season 1"], [13, "Season 2"], [14, "Season 3"], [15, "Season 4"]]);
      expect(walk.order.map((c) => c.id)).toEqual([10, 11, 12, 13, 14, 15]);
      expect(walk.complete).toBe(true);
    }
    expect(walks[1].seasons.at(-1)!.card.title.english).toBe("Ember Coast Season 3: The Mist Arc Part 2");
    expect([walks[6].seasons.some((s) => s.card.id === 16), walks[6].order.some((c) => c.id === 16), walks[2].seasons.some((s) => s.card.id === 12)]).toEqual([false, false, false]);
    expect([
      nothingKnownYet({ status: "NOT_YET_RELEASED", description: null }),
      nothingKnownYet({ status: "NOT_YET_RELEASED" }),
      nothingKnownYet({ status: "NOT_YET_RELEASED", description: null, startDate: { year: 2027 } }),
      nothingKnownYet({ status: "NOT_YET_RELEASED", description: "A story." }),
    ]).toEqual([true, false, false, false]);
  });
});
