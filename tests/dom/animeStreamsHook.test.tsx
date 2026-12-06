import { expect, test } from "bun:test";
import { isAnimeQuery, keys, useStreams } from "../../src/lib/net";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { tick } from "./render";

test("useStreams keeps stable hook order when an anime resolves from uncached to cached", async () => {
  const imdb = "tt0000999";
  const videoId = `${imdb}:1:1`;
  const qc = makeQueryClient([
    [
      keys.streams("series", videoId),
      {
        streams: [{ addon: "Test", url: "https://media.example/ep1.mp4", quality: { resolution: 1080 } }],
        hidden: 0,
        sources: [],
      },
    ],
  ]);

  let languages: string[] | undefined;
  function Probe() {
    const { data } = useStreams("series", videoId);
    languages = data?.streams[0]?.quality.languages;
    return <span data-langs={languages?.join(",") ?? ""} />;
  }

  const { unmount } = await renderWithQuery(<Probe />, { qc });
  await tick(10);
  // Before local is_anime resolves, the title is not yet classified as anime.
  expect(languages).toBeUndefined();

  // Once local is_anime resolves true for this IMDb ID, useIsAnime flips false -> true on the next render.
  qc.setQueryData(isAnimeQuery(imdb).queryKey, true);
  await tick(20);
  expect(languages).toEqual(["ja"]);

  await unmount();
});
