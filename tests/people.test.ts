import { describe, expect, test } from "bun:test";
import { bioPreview, creditLines, extraKind, extraStill, filmography, knownForLines, lifeFacts, personFacts, personIds, professions, yearsBetween } from "../src/lib/catalog/people";
import type { MetaPreview } from "../src/lib/types";

const film = (n: number): MetaPreview => ({ id: `tt000000${n}`, type: "movie", name: `Film ${n}` });
const show = (n: number, year: string): MetaPreview => ({ id: `tt100000${n}`, type: "series", name: `Show ${n}`, releaseInfo: year });

describe("people & extras", () => {
  test("personIds, bioPreview, lifeFacts, filmography, and extras", () => {
    expect([...personIds({ people: [{ name: "Ada Brennan", tmdbId: 1 }, { name: "Tomas Okafor" }], crew: [{ name: "Ines Marchetti", character: "Director", tmdbId: 2 }] })])
      .toEqual([["Ada Brennan", 1], ["Ines Marchetti", 2]]);
    expect([personIds({ people: [{ name: "Ada Brennan" }] }).size, personIds(undefined).size]).toEqual([0, 0]);
    const dup = personIds({ people: [{ name: "Sam Lee", tmdbId: 1 }], crew: [{ name: "Sam Lee", tmdbId: 2 }, { name: "Jo", tmdbId: 3 }] });
    expect([dup.has("Sam Lee"), dup.get("Jo")]).toEqual([false, 3]);
    expect(personIds({ people: [{ name: "Jo", tmdbId: 3 }], crew: [{ name: "Jo", tmdbId: 3 }] }).get("Jo")).toBe(3);

    expect(bioPreview("Born somewhere. Acts.")).toEqual({ text: "Born somewhere. Acts.", more: false });
    expect(bioPreview(undefined)).toEqual({ text: "", more: false });
    expect(bioPreview("First sentence here. Second one is a bit longer. Third goes on and on and on.", 50))
      .toEqual({ text: "First sentence here. Second one is a bit longer.", more: true });
    const cut = bioPreview("word ".repeat(40).trim(), 30);
    expect([cut.more, cut.text.endsWith("word…"), cut.text.length <= 31]).toEqual([true, true, true]);

    expect(lifeFacts({ knownFor: "Acting", born: "1970-01-14", birthplace: "Example Town" })).toEqual(["Acting", expect.stringMatching(/^Born .*1970/), "Example Town"]);
    expect(lifeFacts({ born: "1920-01-14", died: "1990-06-02" })[0]).toMatch(/1920.* – .*1990/);
    expect(lifeFacts({})).toEqual([]);

    const p = { acting: [film(1)], directing: [film(2)] };
    expect(filmography(p).map((r) => r.key)).toEqual(["acting", "directing"]);
    expect(filmography({ ...p, knownFor: "Directing" }).map((r) => r.key)).toEqual(["directing", "acting"]);
    expect(filmography({ acting: [], directing: [film(2)] }).map((r) => r.title)).toEqual(["Directing"]);
    expect(filmography({})).toEqual([]);

    expect([extraKind("Behind the Scenes"), extraKind(" "), extraStill({ key: "xxx" })]).toEqual(["Behind the Scenes", "Video", "https://i.ytimg.com/vi/xxx/mqdefault.jpg"]);
  });

  test("ages, personFacts, professions, creditLines, and knownForLines", () => {
    const now = new Date(2026, 10, 25);
    expect([yearsBetween("1969-08-11", undefined, now), yearsBetween("1969-11-26", undefined, now), yearsBetween("1920-01-14", "1990-01-13"), yearsBetween(undefined), yearsBetween("unknown")])
      .toEqual([57, 56, 69, undefined, undefined]);

    const living = personFacts({ born: "1969-08-11", birthplace: "Example Town", knownFor: "Acting" }, now);
    expect(living.map(([k]) => k)).toEqual(["Born", "Birthplace", "Known for"]);
    expect(living[0][1]).toMatch(/1969 \(age 57\)$/);
    const gone = personFacts({ born: "1920-01-14", died: "1990-06-02" }, now);
    expect(gone[0][1]).not.toMatch(/age/);
    expect(gone[1]).toEqual(["Died", expect.stringMatching(/1990 \(aged 70\)$/)]);
    expect(personFacts({}, now)).toEqual([]);

    expect(professions({ acting: [film(1)], directing: [film(2)] })).toEqual(["Actor", "Director"]);
    expect(professions({ acting: [film(1)], directing: [film(2)], knownFor: "Creator" })).toEqual(["Creator", "Actor"]);

    const cp = {
      acting: [film(1), show(2, "2013–2023"), { ...film(3), releaseInfo: "2011" }],
      roles: [
        { id: "tt1000002", list: "acting" as const, name: "Nora", episodes: 24 },
        { id: "tt0000003", list: "acting" as const, name: "Bryony (voice)" },
        { id: "tt0000003", list: "directing" as const, name: "Director" },
      ],
    };
    expect(creditLines(cp, filmography(cp)[0]).map((l) => [l.item.name, l.year, l.role, l.episodes]))
      .toEqual([["Show 2", 2013, "Nora", 24], ["Film 3", 2011, "Bryony (voice)", undefined], ["Film 1", undefined, undefined, undefined]]);

    const kp = {
      acting: [show(1, "2005"), film(2), show(3, "2014"), film(4)],
      roles: [{ id: "tt1000001", list: "acting" as const, episodes: 1 }, { id: "tt1000003", list: "acting" as const, episodes: 40 }],
    };
    expect(knownForLines(kp, 3).map((l) => l.item.name)).toEqual(["Film 2", "Show 3", "Film 4"]);
    expect(knownForLines(kp).map((l) => l.item.name)).toEqual(["Film 2", "Show 3", "Film 4", "Show 1"]);
    expect(knownForLines({})).toEqual([]);
  });
});
