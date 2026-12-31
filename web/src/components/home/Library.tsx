import { createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { SHOTS, type Shot } from "../../data/shots";
import { reveal } from "../../lib/reveal";
import { Heading } from "../Heading";
import { IPad, Pictures } from "../Picture";
import { Service } from "../Service";

const PARTS: { name: string; shot: Shot; words: () => JSX.Element }[] = [
  {
    name: "My list",
    shot: SHOTS.library,
    words: () => (
      <>
        Sign in to have the same list on your other computers. Polarity can also update <Service of="trakt" /> and{" "}
        <Service of="simkl" />.
      </>
    ),
  },
  { name: "Calendar", shot: SHOTS.calendar, words: () => "New episodes of your shows this week, and when they come out." },
  { name: "Downloads", shot: SHOTS.downloads, words: () => "Download an episode or a whole season to watch offline." },
  {
    name: "Playlists",
    shot: SHOTS.playlists,
    words: () => (
      <>
        Make your own playlists, or import a public list from <Service of="letterboxd" />.
      </>
    ),
  },
  { name: "Profiles", shot: SHOTS.profiles, words: () => "Each person has their own list and history. A profile can have a PIN." },
  { name: "Ratings", shot: SHOTS.ratings, words: () => "The rating of every episode of a show, on one page." },
];

/** The iPad stays where it is while the parts scroll past it, and shows the one in the middle of the window. */
export function Library() {
  const parts: HTMLLIElement[] = [];
  const [shown, setShown] = createSignal(0);
  onMount(() => {
    // `beside` in styles.css: otherwise the parts scroll below the iPad.
    const beside = matchMedia("(min-width: 64rem), (min-width: 40rem) and (max-height: 29.99rem)");
    let middle: IntersectionObserver | undefined;
    const watch = () => {
      middle?.disconnect();
      middle = new IntersectionObserver(
        (entries) => entries.forEach((entry) => entry.isIntersecting && setShown(parts.indexOf(entry.target as HTMLLIElement))),
        { rootMargin: beside.matches ? "-50% 0px" : "-72% 0px -28%" },
      );
      parts.forEach((part) => middle!.observe(part));
    };
    watch();
    beside.addEventListener("change", watch);
    onCleanup(() => {
      middle?.disconnect();
      beside.removeEventListener("change", watch);
    });
  });

  return (
    <section id="library" class="section page">
      <div ref={reveal} class="reveal">
        <Heading title="Library">Your list, your history and the titles you haven’t finished are all in one place.</Heading>
      </div>
      <div class="mt-10 grid gap-x-20 beside:mt-4 beside:grid-cols-[minmax(0,1fr)_auto]">
        <div class="beside-parts">
          <IPad isTall>
            <Pictures of={PARTS.map(({ shot }) => shot)} shown={shown()} sizes="(min-width: 64rem) 33rem, 60vw" />
          </IPad>
        </div>
        <ol class="beside:order-first">
          {PARTS.map(({ name, words }, i) => (
            <li ref={(part) => (parts[i] = part)} class="part" data-on={shown() === i ? "" : undefined}>
              <h3 class="text-headline">{name}</h3>
              <p class="text-lede mt-4 max-w-[27rem]">{words()}</p>
            </li>
          ))}
        </ol>
      </div>
    </section>
  );
}
