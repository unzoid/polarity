# Polarity website

Polarity Sans (display, UI and body, Regular/Medium/SemiBold subsets bundled in `src/fonts/` under SIL OFL 1.1) and
JetBrains Mono Variable (annotations), paired with paper light (`#F8F8F7`) and graphite dark (`#0C0C0F`)
appearances plus a manual System / Light / Dark switch (`src/lib/theme.ts`). Rounded frames combine blurred
photographic backdrops (`HorizonField`, assets in `public/fields/`), pre-rendered Dolly optical stage WebPs
(`OpticalStage`, assets in `public/shots/`), and WebGL2 surfaces (`HeliumCard` for feature cards and
`OpticalRibbon` for the Open source & Roadmap panels) rendered through a single shared offscreen context
(`src/gl/`), with CSS fallbacks when WebGL is unavailable.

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
- Screenshots: `public/shots/` (real app captures following `AGENTS.md` and `docs/screenshots.md`, indexed in `src/data/shots.ts`).
- Data-source footnotes: `src/components/home/Footnotes.tsx`, kept in line with `docs/data-sources.md`.
