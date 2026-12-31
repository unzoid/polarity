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

## Pictures of the website

`scripts/web-shots.ts` makes `web/public/shots/` the same way, with real pictures (`scripts/openLibrary.ts` has the address of each). The large ones come from the source: the frames of Sintel and Tears of Steel in 4K without compression, and NASA's own files. It needs `ffmpeg` on the `PATH`, and downloads the pictures once to `desktop/target/open-library`. That includes the 4K version of Big Buck Bunny from [download.blender.org](https://download.blender.org/demo/movies/BBB/) (630 MB, and as much again unpacked).

For the pictures of search, sources and the player, that script stands in for what the app would find elsewhere: a search
list of the same titles with their moods (`scripts/searchIndex.ts`), an add-on on this computer with invented files of an open film, and
Big Buck Bunny as an episode with an opening and credits. The subtitle in the picture of Say again is what the crew of
Apollo 11 said on the radio, written on the picture where mpv would write it.

```sh
cd desktop && cargo build -p polarity -p polarity-film --features polarity/picture && cd ..
bun scripts/web-shots.ts                  # or only some of them: home,skip
```

The app draws a window at two times its size or more, so no picture is made larger. Each is 2240 to 2880 pixels wide (1620 for an upright iPad), with a second file of half that, `<name>-half.avif`, for other screens. The one that only appears small has one file. They are saved as AVIF without thinning out the colours, with 8 bits for each, for browsers take several times as long to unpack 10. `POLARITY_BARE=1` leaves out the buttons of the window, which only a build with the `picture` feature listens to. A grey card in a picture means that the app hadn't loaded its picture yet: take that one again.

The frames in `web/public/devices/` are renders of three 3D models under CC BY 4.0 ([licensing.md](licensing.md)), taken from
the front with a black screen and nothing behind it. The rectangle of the screen is in `.ipad-screen`, `.mac-screen` and
`.tv-screen` in `web/src/styles.css`. A picture for the iPad is 4:3 or 3:4, one for the MacBook 16:10 and one for the
television 16:9. They all show the desktop app, and the credits on the page say so.

| Pictures of | Licence | Credit in `web/src/components/home/Footnotes.tsx` |
|---|---|---|
| Big Buck Bunny, Sintel, Tears of Steel | CC BY 3.0 | As in the table above |
| Elephants Dream | CC BY 2.5 | `(c) copyright 2006, Blender Foundation / Netherlands Media Art Institute / www.elephantsdream.org` |
| Caminandes: Llama Drama | CC BY 3.0 | Pablo Vazquez, Beorn Leonard, Francesco Siddi |
| Spring | CC BY 4.0 | `© Blender Foundation \| cloud.blender.org/spring` |
| Coffee Run, Sprite Fright, Wing It! | CC BY 4.0 | Blender Foundation (Coffee Run), Blender Studio (the others) |
| Spacecraft, planets and the Moon | Public domain (NASA). Pictures that others processed can have a licence of their own, so look at the credit on NASA's page | NASA, which doesn't endorse Polarity |
| Prints by Hiroshige and Hokusai | CC0 (Cleveland Museum of Art, open access) | Named, though it isn't required |
| Paintings by Church, Harnett, Heade, Homer, Inness, Martin and Ryder | CC0 (Cleveland Museum of Art, open access) | Named, though it isn't required |

The films and shows made of the photographs, prints and paintings are invented, and so are their ratings. The four people of the watch party are too (`scripts/standInAccounts.ts`).

## Pre-commit check

- No account email, profile name, avatar photo, local path, or third-party add-on visible.
- Every open-film screenshot carries the exact credit line from the table above.
