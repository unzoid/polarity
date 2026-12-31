import { For, type JSX } from "solid-js";
import { PARTS, type Part } from "../../data/shots";
import type { Pane } from "../../gl/tube";
import { reveal } from "../../lib/reveal";
import { Framed } from "../Framed";
import { Service } from "../Service";
import type { SkyProps } from "../Sky";
import { Ref } from "./Footnotes";

type Card = {
  title: string;
  body: () => JSX.Element;
  part: Part;
  sky: SkyProps;
  /** Which corner goes over in the clouds. */
  fade: Pane["fade"];
};

const WATCHING: Card[] = [
  {
    title: "Skip intros and credits",
    body: () => (
      <>
        One button skips the intro or the recap. You can also have those and the credits skipped for you.
        <Ref n={1} />
      </>
    ),
    part: PARTS.skip,
    sky: { tone: "blue", x: 0.76, y: 0.36, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [-0.8, 0.9, 1.05],
  },
  {
    title: "Say again",
    body: () => (
      <>
        Didn’t catch that? Press <kbd class="text-kbd">R</kbd> and the line plays again, with subtitles and louder voices.
        Press it once more to hear it slower.
      </>
    ),
    part: PARTS.again,
    sky: { tone: "ice", x: 0.2, y: 0.36, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [0.8, 0.9, 1.05],
  },
  {
    title: "The next episode is ready",
    body: () => "Polarity finds the next episode and starts loading it before this one ends, so you don’t wait in between.",
    part: PARTS.next,
    sky: { tone: "cream", x: 0.46, y: 0.4, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [-0.8, 0.9, 1.05],
  },
  {
    title: "Picture in picture",
    body: () => "Keep the film in a small window on top of your other work. It remembers where you put it.",
    part: PARTS.small,
    sky: { tone: "dusk", x: 0.1, y: 0.34, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [0.8, 0.9, 1.05],
  },
  {
    title: "Two subtitles at once",
    body: () => "Put a second language on screen with the first. If the lines come too early or too late, shift them.",
    part: PARTS.subtitles,
    sky: { tone: "ice", x: 0.2, y: 0.36, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [0.8, 0.9, 1.05],
  },
  {
    title: "Best match",
    body: () => "When your add-ons have several versions of a film, Polarity picks the one that suits your screen, connection and language. You can change the rules, or pick one yourself.",
    part: PARTS.sources,
    sky: { tone: "blue", x: 0.4, y: 0.5, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [0.8, 0.9, 1.05],
  },
];

const MORE: Card[] = [
  {
    title: "25 languages",
    body: () => "The whole app is translated, and Arabic reads from right to left. Choose the languages you want for sound and subtitles too.",
    part: PARTS.languages,
    sky: { tone: "cream", x: 0.6, y: 0.4, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.35 },
    fade: [-0.8, 0.9, 1.05],
  },
  {
    title: "Calendar",
    body: () => "See which of your shows have a new episode this week, and when.",
    part: PARTS.calendar,
    sky: { tone: "blue", x: 0.76, y: 0.36, zoom: 0.72, soft: 1.8, detail: 0.7, light: 0.6 },
    fade: [-0.8, 0.9, 1.05],
  },
  {
    title: "Downloads",
    body: () => "Keep an episode or a whole season on your computer for when you’re offline.",
    part: PARTS.downloads,
    sky: { tone: "cream", x: 0.46, y: 0.4, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.3 },
    fade: [0.8, 0.9, 1.05],
  },
  {
    title: "Profiles",
    body: () => "Everyone at home gets their own list and history. You can lock yours with a PIN.",
    part: PARTS.profiles,
    sky: { tone: "dusk", x: 0.1, y: 0.34, zoom: 0.72, soft: 1.8, detail: 0.7, light: 0.3 },
    fade: [-0.8, 0.9, 1.05],
  },
  {
    title: "Playlists",
    body: () => (
      <>
        Make your own, or import a public list from <Service of="letterboxd" />.
      </>
    ),
    part: PARTS.playlists,
    sky: { tone: "blue", x: 0.4, y: 0.5, zoom: 0.62, soft: 1.8, detail: 0.7, light: 0.45 },
    fade: [0.8, 0.9, 1.05],
  },
  {
    title: "Episode ratings",
    body: () => "The ratings of a whole show on one page, so you can see where it gets good.",
    part: PARTS.ratings,
    sky: { tone: "ice", x: 0.86, y: 0.42, zoom: 0.7, soft: 1.8, detail: 0.7, light: 0.4 },
    fade: [0.9, 0.8, 0.95],
  },
];

function FeatureGrid(props: { id: string; title: string; cards: Card[] }) {
  return (
    <section id={props.id} class="mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
      <h2 ref={reveal} class="reveal text-headline text-head">
        {props.title}
      </h2>

      <ul class="mt-10 grid grid-cols-1 gap-x-6 gap-y-12 sm:grid-cols-2 lg:gap-x-8 lg:gap-y-14">
        <For each={props.cards}>
          {(card) => (
            <li ref={reveal} class="reveal">
              <Framed part={card.part} sky={card.sky} fade={card.fade} />
              <h3 class="text-title mt-4 text-ink">{card.title}</h3>
              <p class="text-small mt-1.5 max-w-[44ch] text-pretty text-ink-2">{card.body()}</p>
            </li>
          )}
        </For>
      </ul>
    </section>
  );
}

export const WhileYouWatch = () => <FeatureGrid id="watching" title="While you watch" cards={WATCHING} />;
export const AlsoInPolarity = () => <FeatureGrid id="more" title="Also in Polarity" cards={MORE} />;
