# Screenshots and recordings

README images show only openly licensed works or made-up titles, never frames or art of copyrighted films or TV shows (`AGENTS.md`, [licensing.md](licensing.md)). Image presence and credits in `README.md` are checked by `tests/readmeImages.test.ts` and `tests/repoPolicy.test.ts`.

## Open films and required credits

All three Blender Foundation open movies are licensed under [Creative Commons Attribution 3.0](https://creativecommons.org/licenses/by/3.0/):

| Film | IMDb | Required credit under the image |
|---|---|---|
| Sintel (2010) | `tt1727587` | `© copyright Blender Foundation \| durian.blender.org` |
| Tears of Steel (2012) | `tt0000107` | `(CC) Blender Foundation \| mango.blender.org` |
| Big Buck Bunny (2008) | `tt1254207` | `(c) copyright 2008, Blender Foundation / www.bigbuckbunny.org` |

### Exclusions
- **Logos and trademarks:** Blender, Durian, Mango, Creative Commons, and sponsor logos are excluded from CC BY 3.0—use film frames only.
- **Tears of Steel audio:** The soundtrack is separately licensed under CC BY-ND 3.0 (`(C) Joram Letwory - www.tearsofsteel.org`). Silent screenshots do not use it; for recordings with audio, use Sintel or Big Buck Bunny, or add that credit.
- **Full redistribution:** Redistributing the full Sintel film requires its credits scroll; screenshots and short clips need only the credit line above.
- **TMDB posters:** User-uploaded TMDB posters may not carry the Blender Foundation's licence; extract frames directly from the film files.

## Regenerating README screenshots

- **Home & TV mode (`home.webp`, `tvmode.webp`):** download the three films from [download.blender.org/durian/movies](https://download.blender.org/durian/movies/), [/demo/movies/ToS](https://download.blender.org/demo/movies/ToS/), and [/peach/bigbuckbunny_movies](https://download.blender.org/peach/bigbuckbunny_movies/), then run with an H.264-capable Chrome/Chromium (`POLAR_E2E_CHROMIUM` if needed):
  ```sh
  bun scripts/readme-shots.ts --sintel Sintel.2010.1080p.mkv \
    --tears-of-steel tears_of_steel_720p.mov --big-buck-bunny big_buck_bunny_720p_h264.mov
  ```
- **Feature table (`show.webp`, `library.webp`, `party.webp`, `settings.webp`):** uses only drawn placeholder art and made-up titles (no film files needed):
  ```sh
  bun scripts/readme-shots.ts --only show,library,party,settings
  ```
- **Live player captures:** run `bun scripts/open-films-addon.ts` (add `http://127.0.0.1:7878/manifest.json` in Settings → Add-ons, pass `--file tt1254207=/path/to/big_buck_bunny.mov` for local playback), capture without desktop chrome, and remove the local add-on afterwards.

## Pre-commit check

- No account email, profile name, avatar photo, local path, or third-party add-on visible.
- Every open-film screenshot carries the exact credit line from the table above.
