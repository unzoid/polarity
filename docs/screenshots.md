# Screenshots and recordings

README images show only openly licensed works or made-up titles, never frames or art of copyrighted films or TV shows (`AGENTS.md`, [licensing.md](licensing.md)). Image presence and credits in `README.md` are checked by `tests/readmeImages.test.ts`.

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

The desktop app draws its own pages, without a window. `scripts/readme-shots.ts` fills a temporary data folder with made-up titles, whose art it draws itself (`scripts/drawnArt.ts`), and with frames of the three films, which it takes from [media.xiph.org](https://media.xiph.org/). No other service is asked. `mpv` has to be on the `PATH`.

```sh
cd desktop && cargo build -p polarity -p polarity-film --features polarity/picture && cd ..
bun scripts/readme-shots.ts               # or only some of them: show,library
```

- **With films (`home.webp`, `player.webp`, `tvmode.webp`):** the credits stand below each of them in the README.
- **Only made-up titles (`show.webp`, `library.webp`, `settings.webp`):** no credit is needed.
- **Live player captures:** run `bun scripts/open-films-addon.ts` (add `http://127.0.0.1:7878/manifest.json` in Settings → Add-ons, pass `--file tt1254207=/path/to/big_buck_bunny.mov` for local playback), capture without desktop chrome, and remove the local add-on afterwards.

## Pre-commit check

- No account email, profile name, avatar photo, local path, or third-party add-on visible.
- Every open-film screenshot carries the exact credit line from the table above.
