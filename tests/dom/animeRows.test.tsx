import { afterEach, expect, test } from "bun:test";
import { genreShelf, useAnimeGenre } from "../../src/lib/anime";
import { anilistLimiter } from "../../src/lib/net";
import { animeEntry, renderWithQuery } from "./helpers";
import { jsonRes, stubFetch, tick } from "./render";

let restoreFetch: (() => void) | undefined;
function fakeAniList() {
  const asked: { genre: string; perPage: number }[] = [];
  restoreFetch = stubFetch(async (_url, init) => {
    const { query, variables } = JSON.parse(String(init.body));
    const perPage = Number(/perPage: (\d+)/.exec(query)?.[1]);
    asked.push({ genre: variables.genre, perPage });
    return jsonRes({ data: { Page: { media: Array.from({ length: perPage }, (_, i) => animeEntry(i + 1, `Lantern ${i + 1}`, { coverImage: {}, relations: { edges: [] } })) } } });
  });
  return asked;
}

const Row = ({ genre, near }: { genre: string; near: boolean }) => {
  const { data } = useAnimeGenre(genre, near);
  return <p>{data ? data.length : "loading"}</p>;
};

afterEach(() => {
  restoreFetch?.();
  anilistLimiter.setLimit(90);
});

test("a cached genre row draws immediately before it is near without asking AniList (#109)", async () => {
  const asked = fakeAniList();
  await genreShelf("Mystery", 24);
  asked.length = 0;
  const { container } = await renderWithQuery(<Row genre="Mystery" near={false} />);
  expect(container.textContent).toBe("24");
  await tick(30);
  expect(asked).toEqual([]);
});

test("degraded AniList fetches in one request; normal limit fetches first cards then the rest (#109)", async () => {
  const asked = fakeAniList();
  anilistLimiter.setLimit(30);
  const a = await renderWithQuery(<Row genre="Drama" near />);
  await tick(30);
  await tick(30);
  expect(a.container.textContent).toBe("24");
  expect(asked).toEqual([{ genre: "Drama", perPage: 24 }]);
  await a.unmount();

  asked.length = 0;
  anilistLimiter.setLimit(90);
  const b = await renderWithQuery(<Row genre="Comedy" near />);
  await tick(30);
  await tick(30);
  expect(b.container.textContent).toBe("24");
  expect(asked.map((x) => x.perPage)).toEqual([8, 24]);
});
