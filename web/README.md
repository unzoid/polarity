# Polarity website

The site is ultramarine (`#2926DB`), ice (`#ABD7FF`), cream (`#FBF8EC`) and near-black (`#0A0A18`), with a light
and a dark theme that follow the system or the switch in the footer (`src/lib/theme.ts`). Headings and text
are set in Polarity Sans and notes in JetBrains Mono, both under SIL OFL 1.1 (`src/fonts/`).

- `src/components/Stage.tsx` tilts a picture of the app in a frame, and draws on the four edges of its window.
  `src/components/Framed.tsx` shows a close view of the app straight and whole.
- `src/components/Tube.tsx` draws the pictures of both, with a lit rim, a shadow, the light they throw on the clouds,
  and a corner that goes over in them.
- `src/components/Sky.tsx` draws the clouds, recoloured by `tone` and slowly rolling. Give it the text in front as
  `words`, and they stay clear of it.
- `src/components/Rays.tsx` draws the rays that leave room for the text on `/download/`, `/party/` and `/watch/`.
- `src/components/OpticalRibbon.tsx` is the halftone behind Open source and Roadmap.
- Without WebGL 2 the plain pictures and grounds stay. All drawing goes through the one context of `src/gl/engine.ts`.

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
