import { createSignal, onMount, type JSX } from "solid-js";
import { SHOTS, type Shot } from "../../data/shots";
import { follow } from "../../lib/follow";
import { Heading } from "../Heading";
import { SearchIcon } from "../Icons";
import { IPad, Pictures } from "../Picture";

const first = (name: string) => () => (
  <>
    The first result is <strong class="text-ink">{name}</strong>.
  </>
);
const SEARCHES: { words: string; finds: () => JSX.Element; shot: Shot }[] = [
  { words: "slow burn mystery movie", finds: () => "Mysteries with a slow pace come first.", shot: SHOTS.mystery },
  { words: "rabbit takes on three bullies", finds: first("Big Buck Bunny"), shot: SHOTS.rabbit },
  { words: "first people to walk on the moon", finds: first("Apollo"), shot: SHOTS.moon },
];
/** Home shows until something is found. */
const PICTURES = [SHOTS.home, ...SEARCHES.map(({ shot }) => shot)];
/** Of the way through one search, when its last letter is there, and when the first one goes again. */
const TYPED = 0.42;
const GOES = 0.94;

/** The searches are typed while the page scrolls. */
export function Search() {
  let section!: HTMLDivElement;
  const [at, setAt] = createSignal(0);
  onMount(() => follow(section, setAt));

  const step = () => Math.min(SEARCHES.length - 1, Math.floor(at() * SEARCHES.length));
  const typed = () => {
    const part = at() * SEARCHES.length - step();
    const { words } = SEARCHES[step()];
    const isLast = step() === SEARCHES.length - 1;
    const letters = part > GOES && !isLast ? (1 - part) / (1 - GOES) : part / TYPED;
    return words.slice(0, Math.round(Math.min(1, letters) * words.length));
  };
  const isTyping = () => at() > 0 && at() < 1 && found() === step();
  /** 0 until the first one is found. */
  const found = () => (at() * SEARCHES.length - step() >= TYPED ? step() + 1 : step());

  return (
    <section id="search" class="bg-canvas-2">
      <div class="page pt-[var(--space-section)]">
        <Heading title="Smart search" isCentred>
          Search for a genre, a mood or a decade, or describe what happens in a film. You can also ask for films like one you
          already know. Descriptions work best in English.
        </Heading>
        <ul class="sr-only">
          {SEARCHES.map(({ words, finds }) => (
            <li>
              “{words}”: {finds()}
            </li>
          ))}
        </ul>
      </div>
      <div ref={section} class="h-[calc(100svh+165vh)]" aria-hidden="true">
        <div class="stage stage-search gap-5 sm:gap-7">
          <div
            class="glows flex h-13 w-full max-w-[33rem] flex-none items-center gap-3 rounded-full bg-canvas px-5 sm:h-15 sm:px-6"
            data-lit={isTyping() ? "" : undefined}
            style={{ "--turned": `${at() * 540}deg` }}
          >
            <SearchIcon class="size-5 flex-none text-ink-2" stroke-width={2.2} />
            <p class="min-w-0 truncate text-[1.0625rem] whitespace-pre sm:text-[1.3125rem]">
              {typed()}
              <span class="caret" />
              <span class="text-ink-2">{typed() ? "" : "Search"}</span>
            </p>
          </div>
          <IPad class="stage-ipad">
            <Pictures of={PICTURES} shown={found()} sizes="(min-width: 40rem) 48rem, 86vw" />
          </IPad>
          <div class="layers flex-none text-center text-ink-2">
            {[undefined, ...SEARCHES.map(({ finds }) => finds)].map((finds, i) => (
              <p data-on={found() === i ? "" : undefined}>{finds?.()}&nbsp;</p>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
