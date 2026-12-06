import { For, onCleanup, onMount } from "solid-js";
import { ChevronRightIcon } from "../Icons";

/**
 * Where the app's data comes from (see docs/data-sources.md), as numbered
 * footnotes. `<Ref n={1} />` marks a claim; `<Footnotes />` lists them.
 */
const NOTES = [
  "Intro, recap and credits times come from IntroDB, and from AniSkip for anime. Filler episodes come from animefillerlist.com.",
  "Anime details, seasons, schedules, characters and rankings come from AniList. Ids and per-episode data come from ani.zip.",
  "Search by description uses an index built from Wikidata (CC0) and Fribb’s anime-lists, with word vectors from static-retrieval-mrl-en-v1 (Apache-2.0). Polarity downloads it from the project’s GitHub releases and refreshes it weekly.",
];

const CC_BY_3 = "https://creativecommons.org/licenses/by/3.0/";

export function Ref(props: { n: 1 | 2 | 3 }) {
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
    <section aria-label="Notes" class="cv-auto mx-auto mt-[var(--space-section)] max-w-[1200px] px-6 sm:px-8">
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
        <summary class="inline-flex cursor-pointer list-none items-center gap-1.5 rounded-[4px] py-0.5 font-medium text-[var(--ink-2)] transition-colors duration-150 select-none hover:text-[var(--ink)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)] [&::-webkit-details-marker]:hidden">
          <ChevronRightIcon
            class="size-3 shrink-0 transition-transform duration-150 ease-[var(--ease-out-strong)] group-open:rotate-90 motion-reduce:transition-none"
            stroke-width={2}
          />
          <span>Image credits</span>
        </summary>
        <ul class="mt-3 max-w-[52rem] space-y-1.5 pl-[18px] text-caption text-[var(--ink-3)]">
          <li>
            <em>Big Buck Bunny</em> frames: (c) copyright 2008, Blender Foundation / www.bigbuckbunny.org, under{" "}
            <a
              href={CC_BY_3}
              class="underline underline-offset-4 transition-colors duration-150 hover:text-[var(--ink-2)]"
            >
              CC BY 3.0
            </a>
            .
          </li>
          <li>Film posters and woodblock prints shown are in the public domain.</li>
        </ul>
      </details>
    </section>
  );
}
