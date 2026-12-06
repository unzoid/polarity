import { expect, spyOn, test } from "bun:test";
import { act } from "react";
import { AnimeRelated } from "../../src/components/anime/AnimeRelated";
import { closeTrailer, useTrailerOpen } from "../../src/components/Trailer";
import { api } from "../../src/lib/api";
import { aniZipQuery, type Anime, type AnimeCard as Media } from "../../src/lib/anime";
import { keys } from "../../src/lib/net";
import { useRouter } from "../../src/lib/router";
import { setPrefs } from "../../src/lib/settings/prefs";
import { animeEntry, makeQueryClient, renderWithQuery } from "./helpers";
import { click, tick } from "./render";

const entry = (id: number, format: string, name: string, over: Record<string, unknown> = {}) => animeEntry(id, name, { format, coverImage: {}, ...over });
const s1 = entry(910001, "TV", "Harbour Lights");
const ova = entry(910002, "OVA", "Harbour Lights: Fog Night");
const s2 = entry(910003, "TV", "Harbour Lights Season 2");
const spinOff = entry(910004, "ONA", "Harbour Lights Kitchen");
const anime = {
  ...s2,
  relations: { edges: [{ relationType: "PREQUEL", node: ova }, { relationType: "SPIN_OFF", node: spinOff }, { relationType: "ALTERNATIVE", node: s1 }] },
  recommendations: { nodes: [] },
} as unknown as Anime;

const Where = () => {
  const { current } = useRouter();
  return <output>{current.name === "anime-detail" ? current.id : current.name}</output>;
};
const TrailerProbe = () => <data>{useTrailerOpen()?.ytId ?? ""}</data>;
const seedListed = (items: Media[]) => makeQueryClient([[keys.animeLinks, []], ...items.map((e) => [keys.anime.listedImdb(e.id), null] as const)]);

test("a grouped page's Watch Order leaves out its own season tabs and opens pages for the rest (#193, #351)", async () => {
  const selected: number[] = [];
  const franchise = { seasons: [{ card: s1, label: "Season 1" }, { card: s2, label: "Season 2" }], order: [s1, ova, s2], active: s2.id, select: (id: number) => void selected.push(id) };
  const { container } = await renderWithQuery(<><AnimeRelated anime={anime} franchise={franchise} /><Where /></>, { qc: seedListed([s1, ova, s2, spinOff]), router: true });
  await tick(20);
  const row = (title: string) => [...container.querySelectorAll(".row")].find((r) => r.textContent?.includes(title))!;
  const titles = (r: Element) => [...r.querySelectorAll(".card-title")].map((t) => t.textContent);
  expect(titles(row("Watch Order"))).toEqual(["Harbour Lights: Fog Night"]);
  expect(titles(row("Also in This Franchise"))).toEqual(["Harbour Lights Kitchen"]);

  await click(row("Watch Order").querySelector(".anime-card")!);
  expect(selected).toEqual([]);
  expect(container.querySelector("output")!.textContent).toBe(String(ova.id));
});

test("a grouped page whose order holds only its tabs shows no Watch Order row (#351)", async () => {
  const franchise = { seasons: [{ card: s1, label: "Season 1" }, { card: s2, label: "Season 2" }], order: [s1, s2], active: s2.id, select: () => {} };
  const { container } = await renderWithQuery(<AnimeRelated anime={anime} franchise={franchise} />, { qc: seedListed([s1, s2, spinOff]), router: true });
  await tick(20);
  expect(container.textContent).not.toContain("Watch Order");
});

test("Also in This Franchise: manga/novels open externally, music/YouTube shorts play on YouTube (#192)", async () => {
  const novel = entry(910011, "NOVEL", "Harbour Lights: The Novel", { type: "MANGA", idMal: 4242 });
  const musicVideo = entry(910012, "MUSIC", "Harbour Lights Theme", { externalLinks: [{ site: "YouTube", url: "https://youtu.be/AAAAAAAAAAA" }] });
  const webShort = entry(910013, "ONA", "Harbour Lights Minis", { externalLinks: [{ site: "YouTube", url: "https://www.youtube.com/watch?v=BBBBBBBBBBB" }] });
  const pv = entry(910014, "MUSIC", "Harbour Lights PV", { idMal: 77 });
  const withOthers = { ...s2, relations: { edges: [novel, musicVideo, webShort, pv, spinOff].map((node) => ({ relationType: "SIDE_STORY", node })) }, recommendations: { nodes: [] } } as unknown as Anime;
  const qc = seedListed([novel, musicVideo, webShort, pv, spinOff]);
  qc.setQueryData(aniZipQuery(webShort.id).queryKey, null);
  const opened: string[] = [];
  const external = spyOn(api, "openExternal").mockImplementation(async (url) => void opened.push(url));
  try {
    const { container } = await renderWithQuery(<><AnimeRelated anime={withOthers} /><Where /><TrailerProbe /></>, { qc, router: true });
    await tick(20);
    const row = () => [...container.querySelectorAll(".row")].find((r) => r.textContent?.includes("Also in This Franchise"))!;
    const cardOf = (name: string) => [...row().querySelectorAll(".anime-card")].find((c) => c.textContent?.includes(name))!;
    const badge = (name: string) => cardOf(name).querySelector(".card-kind-badge")?.textContent;
    const caption = (name: string) => cardOf(name).querySelector(".card-caption .t-caption")?.textContent;
    expect([badge("The Novel"), badge("Theme"), badge("Minis"), badge("PV"), badge("Kitchen")]).toEqual(["Light novel", "Music video", "ONA", "Music video", undefined]);
    expect([caption("Theme"), caption("Minis")]).toEqual(["Side Story · Music · YouTube", "Side Story · ONA · YouTube"]);

    await click(cardOf("The Novel"));
    await click(cardOf("PV"));
    expect(opened).toEqual(["https://myanimelist.net/manga/4242", "https://myanimelist.net/anime/77"]);
    await act(async () => setPrefs({ animeReadOn: "anilist" }, { quiet: true }));
    await click(cardOf("The Novel"));
    expect(opened.at(-1)).toBe("https://anilist.co/manga/910011");

    await click(cardOf("Theme"));
    expect(container.querySelector("data")!.textContent).toBe("AAAAAAAAAAA");
    await click(cardOf("Minis"));
    expect(container.querySelector("data")!.textContent).toBe("BBBBBBBBBBB");
    const home = container.querySelector("output")!.textContent;
    await click(cardOf("Kitchen"));
    expect(container.querySelector("output")!.textContent).not.toBe(home);

    await act(async () => setPrefs({ animeHideUnplayable: true }, { quiet: true }));
    expect([...row().querySelectorAll(".card-title")].map((t) => t.textContent)).toEqual(["Harbour Lights Kitchen"]);
  } finally {
    await act(async () => {
      closeTrailer();
      setPrefs({ animeReadOn: "myanimelist", animeHideUnplayable: false }, { quiet: true });
    });
    external.mockRestore();
  }
});
