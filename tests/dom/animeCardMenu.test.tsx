import { expect, test } from "bun:test";
import { act } from "react";
import { CardMenuHost } from "../../src/components/CardMenu";
import { AnimeCard, useAnimeHandlers } from "../../src/components/anime/AnimeCard";
import { aniZipQuery, type AnimeCard as Media } from "../../src/lib/anime";
import { keys } from "../../src/lib/net";
import { setPrefs } from "../../src/lib/settings/prefs";
import { animeEntry, makeQueryClient, renderWithQuery } from "./helpers";
import { tick } from "./render";

const upcoming = animeEntry(900001, "The Lantern Keepers", { coverImage: { extraLarge: null, large: null, color: null } });
const season = (id: number, name: string) => animeEntry(id, name, { coverImage: { extraLarge: `https://art.example/${id}.jpg`, large: null, color: null } });
const Card = ({ item }: { item: Media }) => <button {...useAnimeHandlers()(item)}>{item.title.english}</button>;
const poster = "https://images.metahub.space/poster/medium/tt0000001/img";
const srcs = (c: HTMLElement) => [...c.querySelectorAll("img")].map((i) => i.getAttribute("src"));

test("AnimeCard: right-click opens the menu for an anime with no IMDb or Kitsu link, with only what needs no link (#39)", async () => {
  const { container } = await renderWithQuery(<><Card item={upcoming} /><CardMenuHost /></>, {
    seed: [[aniZipQuery(upcoming.id).queryKey, { mappings: { anilist_id: upcoming.id }, episodes: {} }]],
    router: true,
  });
  await act(async () => void container.querySelector("button")!.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 40 })));
  await tick(20);
  const menu = document.querySelector("[role=menu]")!;
  expect(menu).not.toBeNull();
  expect(menu.getAttribute("aria-label")).toBe("The Lantern Keepers options");
  expect([...menu.querySelectorAll("[role^=menuitem]")].map((i) => i.textContent)).toEqual(["Go to Show"]);
});

test("AnimeCard: grouped seasons share IMDb poster; separate seasons keep own cover (#27, #194)", async () => {
  const qc = makeQueryClient([
    [keys.animeLinks, [{ canonical: "tt0000001", anilist: 900002, updatedAt: 1 }]],
    [keys.anime.listedImdb(900002), null],
    [keys.anime.listedImdb(900003), "tt0000001"],
    [keys.anime.listedImdb(900004), null],
  ]);
  const cards = (
    <>
      <AnimeCard item={season(900002, "The Lantern Keepers")} />
      <AnimeCard item={season(900003, "The Lantern Keepers Season 2")} />
      <AnimeCard item={season(900004, "Unlinked")} />
    </>
  );
  try {
    const grouped = await renderWithQuery(cards, { qc, router: true });
    await tick(20);
    expect(srcs(grouped.container)).toEqual([poster, poster, "https://art.example/900004.jpg"]);
    await grouped.unmount();

    setPrefs({ animeSeparateEntries: true }, { quiet: true });
    const separate = await renderWithQuery(cards, { qc, router: true });
    await tick(20);
    expect(srcs(separate.container)).toEqual(["https://art.example/900002.jpg", "https://art.example/900003.jpg", "https://art.example/900004.jpg"]);
  } finally {
    setPrefs({ animeSeparateEntries: false }, { quiet: true });
  }
});
