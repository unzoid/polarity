import { For, onCleanup, onMount } from "solid-js";
import { ChevronRightIcon } from "../Icons";

/**
 * Where the app's data comes from (see docs/data-sources.md), as numbered
 * footnotes. `<Ref n={1} />` marks a claim; `<Footnotes />` lists them.
 */
const NOTES = [
  "Intro, recap and credits times come from IntroDB, and from AniSkip for anime. Filler episodes come from animefillerlist.com.",
  "Anime details, seasons, schedules, characters and rankings come from AniList. Ids and per-episode data come from ani.zip.",
];

const CC = (version: string) => `https://creativecommons.org/licenses/by/${version}/`;

/** What can be seen in the pictures of the app (docs/screenshots.md). */
const FILMS: { title: string; credit: string; licence: string }[] = [
  { title: "Big Buck Bunny", credit: "(c) copyright 2008, Blender Foundation / www.bigbuckbunny.org", licence: "3.0" },
  { title: "Sintel", credit: "© copyright Blender Foundation | durian.blender.org", licence: "3.0" },
  { title: "Tears of Steel", credit: "(CC) Blender Foundation | mango.blender.org", licence: "3.0" },
  { title: "Elephants Dream", credit: "(c) copyright 2006, Blender Foundation / Netherlands Media Art Institute / www.elephantsdream.org", licence: "2.5" },
  { title: "Caminandes: Llama Drama", credit: "Pablo Vazquez, Beorn Leonard, Francesco Siddi", licence: "3.0" },
  { title: "Spring", credit: "© Blender Foundation | cloud.blender.org/spring", licence: "4.0" },
  { title: "Coffee Run", credit: "Blender Foundation", licence: "4.0" },
  { title: "Sprite Fright", credit: "Blender Studio", licence: "4.0" },
  { title: "Wing It!", credit: "Blender Studio", licence: "4.0" },
];

/** The 3D models that the frames in `public/devices` are renders of (docs/screenshots.md). */
const DEVICES = [
  {
    what: "iPad",
    title: "iPad Pro 4th generation (2020) + Apple Pencil",
    by: "bibelmouse",
    link: "https://sketchfab.com/3d-models/ipad-pro-4th-generation-2020-apple-pencil-a74c80a25b2d42dba0f4cd97981f6e05",
    change: "The pencil is left out, the screen is black, and the metal has new colours.",
  },
  {
    what: "laptop",
    title: "macbook pro M3 16 inch 2024",
    by: "jackbaeten",
    link: "https://sketchfab.com/3d-models/macbook-pro-m3-16-inch-2024-8e34fc2b303144f78490007d91ff57c4",
    change: "The lid is upright, the screen is black, and there’s a darker version.",
  },
  {
    what: "television",
    title: "LG C9 OLED TV | Game Ready Model",
    by: "4DS_Arts",
    link: "https://sketchfab.com/3d-models/lg-c9-oled-tv-game-ready-model-a0f8cb83918e41649bc106a728397e2c",
    change: "The screen is black.",
  },
];

export function Ref(props: { n: 1 | 2 }) {
  return (
    <sup class="ml-0.5 text-[0.65em]">
      <a
        href={`#note-${props.n}`}
        aria-label={`Source note ${props.n}`}
        class="text-ink-2 hover:text-accent"
      >
        {props.n}
      </a>
    </sup>
  );
}

export function Footnotes() {
  let creditsEl!: HTMLDetailsElement;

  onMount(() => {
    const syncHash = () => {
      if (window.location.hash === "#credits" && creditsEl) {
        creditsEl.open = true;
      }
    };
    syncHash();
    window.addEventListener("hashchange", syncHash);
    onCleanup(() => window.removeEventListener("hashchange", syncHash));
  });

  return (
    <section aria-label="Notes" class="page text-note bg-canvas-2 pt-10 text-ink-2">
      <ol class="space-y-2">
        <For each={NOTES}>
          {(text, i) => (
            <li id={`note-${i() + 1}`} class="flex gap-2 scroll-mt-24">
              <span class="tabular-nums">{i() + 1}.</span>
              <span>{text}</span>
            </li>
          )}
        </For>
        <li>Polarity isn’t affiliated with or endorsed by any of these services.</li>
      </ol>

      <details ref={creditsEl} id="credits" class="faq-item group mt-3">
        <summary class="inline-flex cursor-pointer list-none items-center gap-1 py-1 pointer-coarse:py-3.5 text-ink select-none [&::-webkit-details-marker]:hidden">
          Image credits
          <ChevronRightIcon
            class="size-3 shrink-0 transition-transform duration-200 ease-[var(--ease-out)] group-open:rotate-90 motion-reduce:transition-none"
            stroke-width={2.4}
          />
        </summary>
        <ul class="space-y-1.5 pt-2 pb-3">
          <For each={FILMS}>
            {(film) => (
              <li>
                <em>{film.title}</em>, {film.credit},{" "}
                <a href={CC(film.licence)} class="underline underline-offset-2 hover:text-ink">
                  CC BY {film.licence}
                </a>
              </li>
            )}
          </For>
          <li>
            The photographs of space are by NASA, which doesn’t endorse Polarity. The prints by Hiroshige and Hokusai and the
            paintings by Church, Harnett, Heade, Homer, Inness, Martin and Ryder are from the open access collection of the
            Cleveland Museum of Art. The films and shows made of them are invented for these pictures. All of them are cropped.
          </li>
          <For each={DEVICES}>
            {(device) => (
              <li>
                The {device.what} is made from{" "}
                <a href={device.link} class="underline underline-offset-2 hover:text-ink">
                  {device.title}
                </a>{" "}
                by {device.by},{" "}
                <a href={CC("4.0")} class="underline underline-offset-2 hover:text-ink">
                  CC BY 4.0
                </a>
                . {device.change}
              </li>
            )}
          </For>
          <li>
            The pictures on all of them are of the desktop app. MacBook and iPad are trademarks of Apple Inc., which doesn’t endorse
            Polarity.
          </li>
        </ul>
      </details>
    </section>
  );
}
