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

export function Ref(props: { n: 1 | 2 }) {
  return (
    <sup class="ml-0.5 text-[0.65em] font-medium">
      <a
        href={`#note-${props.n}`}
        aria-label={`Source note ${props.n}`}
        class="text-[var(--ink-3)] no-underline transition-colors duration-150 hover:text-[var(--accent)]"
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
    <section aria-label="Notes" class="mx-auto mt-[var(--space-section)] max-w-[1200px] px-6 sm:px-8">
      <ol class="text-caption space-y-2 border-t border-[var(--hair)] pt-8 text-[var(--ink-3)]">
        <For each={NOTES}>
          {(text, i) => (
            <li id={`note-${i() + 1}`} class="flex max-w-[52rem] scroll-mt-24 gap-2">
              <span class="tabular-nums">{i() + 1}.</span>
              <span>{text}</span>
            </li>
          )}
        </For>
        <li class="pt-2">Polarity isn’t affiliated with or endorsed by any of these services.</li>
      </ol>

      <details
        ref={creditsEl}
        id="credits"
        class="faq-item group mt-6 scroll-mt-24 border-t border-[var(--hair)] pt-5 text-caption text-[var(--ink-3)]"
      >
        <summary class="inline-flex cursor-pointer list-none items-center gap-1.5 py-0.5 font-medium text-[var(--ink-2)] transition-colors duration-150 select-none hover:text-[var(--ink)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)] [&::-webkit-details-marker]:hidden">
          <ChevronRightIcon
            class="size-3 shrink-0 transition-transform duration-150 ease-[var(--ease-out-strong)] group-open:rotate-90 motion-reduce:transition-none"
            stroke-width={2}
          />
          <span>Image credits</span>
        </summary>
        <ul class="mt-3 max-w-[52rem] space-y-1.5 pl-[18px] text-caption text-[var(--ink-3)]">
          <For each={FILMS}>
            {(film) => (
              <li>
                <em>{film.title}</em>, {film.credit},{" "}
                <a href={CC(film.licence)} class="underline underline-offset-4 hover:text-ink">
                  CC BY {film.licence}
                </a>
              </li>
            )}
          </For>
          <li>
            The photographs of space are by NASA, which doesn’t endorse Polarity. The prints are by Hiroshige and Hokusai,
            from the open access collection of the Cleveland Museum of Art. The shows made of them are invented for these
            pictures. All of them are cropped. The clouds on this site are a photograph by desilia (CC0), recoloured.
          </li>
        </ul>
      </details>
    </section>
  );
}
