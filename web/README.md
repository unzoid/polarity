# Polarity website

The site is white, black and grey, with one colour: the blue `#0071E3` for buttons and `#0066CC` (`#2997FF` on dark) for
links. The light and dark themes follow the system or the switch in the footer (`src/lib/theme.ts`). The text is set in Inter
and code in JetBrains Mono, both under SIL OFL 1.1.

- `src/styles.css` holds the colours, the sizes of the text and the bar at the top. The ground of the sections takes turns
  between `canvas` and `canvas-2`, and a card has the other one.
- `src/components/Nav.tsx` is that bar. Once the page scrolls it becomes narrower, with the page blurred behind it, and over
  a section with the class `on-dark` it takes the dark colours.
- `src/components/Pixels.tsx` draws a shape of light in blue pixels (WebGL, `src/lib/pixels.ts`, which has the shapes). One is
  behind the iPad at the top, the list of fixed bugs, the card with the download, and the titles of Download and Roadmap. It
  keeps clear of the text that it is given, is brighter near the pointer, and stands still with reduced motion.
- `src/components/Picture.tsx` shows a picture of the app on its own, on an iPad (lying or upright), a MacBook or a
  television. The frames are in `public/devices/`: silver for the light theme and dark for the dark theme.
- `src/components/Heading.tsx` is the title and text above a section. A title is the name of the feature, and the text says
  what it does.
- `src/components/home/` has one file for each section of the home page, in the order of `src/entries/home.tsx`.
- Search, Library and Player follow the page: an iPad stays in view while somebody scrolls, and shows what the words are
  about. Search and Player read how far the page is with `src/lib/follow.ts`. Nothing on the page has to be pressed to be seen.
- The rest of the motion is CSS with `animation-timeline`, at the end of `src/styles.css`. A browser without it, and a visitor
  with reduced motion, sees everything where it ends.
- The languages stand on three circles (`.wheel` in `src/styles.css`) that turn while the page scrolls. The weight of the
  letters goes in steps of 20, because a new weight on every frame makes the page stutter.
- A phone held sideways has the words next to the iPad (`beside` and `stacked` in `src/styles.css`).

The three `src/fonts/Inter-Names*.woff2` have the letters of the language names that aren't in Inter's latin file: Cyrillic,
Č and š, and ế and ệ. A language with other letters needs them there too. They are made from the `cyrillic`, `latin-ext` and
`vietnamese` files (`opsz`) of `@fontsource-variable/inter` with fontTools: `varLib.instancer` with `opsz=32 wght=300:800`,
then `subset`. The `unicode-range` in `src/styles.css` lists the same letters. Every `@font-face` of Inter has to name the
same weights, or a browser uses one of the files and shows the other letters in another font.

SolidJS + Tailwind v4 pages, with two Fetch Worker routes that read GitHub: `/api/release` (the latest release)
and `/api/issues` (recently fixed issues, shown in the Open source section).
Hosted on Cloudflare Workers: Cloudflare serves the built pages in `dist/`, and the Worker answers `/api/*`.

```sh
bun install
bun run dev       # Vite dev server, /api mounted in it
bun run preview   # build, then run it in the real Workers runtime
bun run deploy    # build and deploy to Cloudflare
```

- Pages: `index.html`, `download/index.html`, `roadmap/index.html`, `party/index.html`, `passkey/index.html`, `watch/index.html` (entries in `src/entries/`).
- Roadmap items: `src/data/roadmap.ts`.
- Pictures of the app: `public/shots/`, AVIF, made by `scripts/web-shots.ts` (`docs/screenshots.md`) and listed in `src/data/shots.ts`. Their credits are in `src/components/home/Footnotes.tsx`.
- Data-source footnotes: `src/components/home/Footnotes.tsx`, kept in line with `docs/data-sources.md`.
