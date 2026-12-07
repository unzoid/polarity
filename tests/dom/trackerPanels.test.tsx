import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { SimklPanel } from "../../src/components/title/SimklPanel";
import { TraktNotSent, TraktRating } from "../../src/components/title/TraktRating";
import { api } from "../../src/lib/api";
import { setLimiterClockForTests } from "../../src/lib/net/limiter";
import { simklReads, simklWrites } from "../../src/lib/simkl/api";
import { setSimklLinkStorage, simklLinkName, type SimklLink } from "../../src/lib/simkl/link";
import { simklItems, simklItemsKey } from "../../src/lib/simkl/pull";
import { simklRatings } from "../../src/lib/simkl/ratings";
import { traktReads, traktWrites } from "../../src/lib/trakt/api";
import { setTraktLinkStorage, traktLinkName, type TraktLink } from "../../src/lib/trakt/link";
import { traktRatings } from "../../src/lib/trakt/ratings";
import type { MetaPreview } from "../../src/lib/types";
import { byText, click, instantClock, jsonRes, memoryKeychain, render, settle, stubFetch } from "./render";

const DAY = 86_400_000;
const simklLink: SimklLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * DAY, account: 42, name: "Someone" };
const traktLink: TraktLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * DAY, slug: "someone", name: "Someone" };
const film = { id: "tt0000001", type: "movie", name: "Night Train" } as MetaPreview;

let kc: ReturnType<typeof memoryKeychain>;
let asked: { path: string; body: unknown }[] = [];
let restoreFetch: () => void;
let restoreLimiters: (() => void)[] = [];

const mount = async (node: React.ReactNode) => {
  const view = await render(node);
  await settle();
  return view;
};
const menuTexts = () => [...document.querySelectorAll("[role=menuitem]")].map((i) => i.textContent);

beforeEach(() => {
  restoreLimiters = [simklReads, simklWrites, traktReads, traktWrites].map((l) => setLimiterClockForTests(l, instantClock()));
  kc = memoryKeychain([
    [simklLinkName(null), JSON.stringify(simklLink)],
    [traktLinkName(null), JSON.stringify(traktLink)],
  ]);
  setSimklLinkStorage(kc.storage);
  setTraktLinkStorage(kc.storage);
  asked = [];
  restoreFetch = stubFetch(async (url, init) => {
    asked.push({ path: new URL(url).pathname, body: JSON.parse(String(init.body ?? "{}")) });
    return jsonRes({}, 201);
  });
});

afterEach(() => {
  restoreFetch();
  while (restoreLimiters.length) restoreLimiters.pop()!();
  setSimklLinkStorage(undefined);
  setTraktLinkStorage(undefined);
});

describe("SimklPanel (#86)", () => {
  test("linked: a film's list and rating from their menus, kept at once and sent; taking it off Simkl takes the rating too", async () => {
    const { container } = await mount(<SimklPanel item={film} />);
    await click(byText(container, "button", "Add on Simkl"));
    await settle();
    expect(menuTexts()).toEqual(["Plan to Watch", "Completed", "Dropped"]);
    await click(byText(document.body, "[role=menuitem]", "Completed"));
    await settle(() => asked.length >= 1);
    expect(simklItems(null).tt0000001).toEqual({ kind: "movies", status: "completed" });
    expect(byText(container, "button", "Simkl: Completed")).toBeTruthy();
    expect(asked[0]).toMatchObject({ path: "/sync/add-to-list", body: { movies: [{ ids: { imdb: "tt0000001" }, to: "completed" }] } });

    await click(container.querySelector('[aria-label="Rate on Simkl"]'));
    await settle();
    await click(byText(document.body, "[role=menuitem]", "8"));
    await settle(() => asked.length >= 2);
    expect(simklRatings(null)).toEqual({ tt0000001: 8 });
    expect(container.querySelector('[aria-label="Your Simkl rating: 8 of 10"]')?.textContent).toBe("8");
    expect(asked[1]).toMatchObject({ path: "/sync/ratings", body: { movies: [{ ids: { imdb: "tt0000001" }, rating: 8 }] } });

    await click(byText(container, "button", "Simkl: Completed"));
    await settle();
    await click(byText(document.body, "[role=menuitem]", "Remove from Simkl"));
    await settle(() => asked.length >= 4);
    expect(simklItems(null)).toEqual({});
    expect(simklRatings(null)).toEqual({});
    expect(asked.slice(2).map((a) => a.path)).toEqual(["/sync/history/remove", "/sync/ratings/remove"]);
  });

  test("a show offers every list; View on Simkl opens its page by Simkl's number", async () => {
    localStorage.setItem(simklItemsKey(null), JSON.stringify({ tt0000002: { kind: "shows", status: "watching", simkl: 7 } }));
    const opened: string[] = [];
    const external = spyOn(api, "openExternal").mockImplementation(async (url) => void opened.push(url));
    try {
      const { container } = await mount(<SimklPanel item={{ id: "tt0000002", type: "series" }} />);
      await click(byText(container, "button", "Simkl: Watching"));
      await settle();
      expect(menuTexts()).toEqual(["Watching", "Plan to Watch", "On Hold", "Completed", "Dropped", "Remove from Simkl"]);
      await click(byText(container, "button", "View on Simkl"));
      await settle(() => opened.length > 0);
      expect(opened).toEqual(["https://simkl.com/tv/7"]);
    } finally {
      external.mockRestore();
    }
  });

  test("not linked, or an episode or a file: nothing", async () => {
    kc.map.clear();
    expect((await mount(<SimklPanel item={film} />)).container.innerHTML).toBe("");
    kc.map.set(simklLinkName(null), JSON.stringify(simklLink));
    expect((await mount(<SimklPanel item={{ id: "tt0000002:1:2", type: "series" }} />)).container.innerHTML).toBe("");
  });
});

describe("TraktRating (#85)", () => {
  test("linked: rate from the menu, kept at once and sent; the rating can be taken off again", async () => {
    const { container } = await mount(<TraktRating item={film} />);
    await click(container.querySelector('[aria-label="Rate on Trakt"]'));
    await settle();
    expect(menuTexts()).toEqual(["10", "9", "8", "7", "6", "5", "4", "3", "2", "1"]);
    await click(byText(document.body, "[role=menuitem]", "8"));
    await settle(() => asked.length >= 1);
    expect(traktRatings(null)).toEqual({ tt0000001: 8 });
    expect(container.querySelector('[aria-label="Your Trakt rating: 8 of 10"]')?.textContent).toBe("8");
    expect(asked[0]).toMatchObject({ path: "/sync/ratings", body: { movies: [{ ids: { imdb: "tt0000001" }, rating: 8 }] } });
    await click(container.querySelector('[aria-label="Your Trakt rating: 8 of 10"]'));
    await settle();
    await click(byText(document.body, "[role=menuitem]", "Remove Rating"));
    await settle(() => asked.length >= 2);
    expect(traktRatings(null)).toEqual({});
    expect(asked[1].path).toBe("/sync/ratings/remove");
  });

  test("not linked, or a title Trakt can't be told about: no rating control", async () => {
    kc.map.clear();
    expect((await mount(<TraktRating item={film} />)).container.innerHTML).toBe("");
    kc.map.set(traktLinkName(null), JSON.stringify(traktLink));
    expect((await mount(<TraktRating item={{ ...film, id: "kitsu:5", type: "series" } as MetaPreview} />)).container.innerHTML).toBe("");
  });

  test("an anime played from Kitsu says it isn't sent to Trakt, only while Trakt is linked", async () => {
    expect((await mount(<TraktNotSent id="kitsu:5" />)).container.textContent).toContain("Not sent to Trakt");
    expect((await mount(<TraktNotSent id="tt0000002" />)).container.innerHTML).toBe("");
    kc.map.clear();
    expect((await mount(<TraktNotSent id="kitsu:5" />)).container.innerHTML).toBe("");
  });
});
