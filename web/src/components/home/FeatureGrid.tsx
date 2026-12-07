import { For, type JSX } from "solid-js";
import { HeliumCard, type HeliumColorway, type HeliumVeilSide } from "../HeliumCard";
import { Smooth } from "../Smooth";
import { Ref } from "./Footnotes";
import { CARD_SHOTS, type CardShot } from "../../data/shots";
import { reveal } from "../../lib/reveal";

type FeatureCard = {
  title: string;
  colorway: HeliumColorway;
  veilSide: HeliumVeilSide;
  veilStart?: number;
  shot: CardShot;
  body: () => JSX.Element;
};

const CARDS: FeatureCard[] = [
  {
    title: "Profiles",
    colorway: "lagoon",
    veilSide: "bottom-left",
    veilStart: 0.90,
    shot: CARD_SHOTS.profiles,
    body: () => "Separate libraries, watch history and lockable kids profiles on the same device or account.",
  },
  {
    title: "Playlists and Letterboxd import",
    colorway: "sunset",
    veilSide: "bottom-right",
    veilStart: 0.90,
    shot: CARD_SHOTS.playlists,
    body: () => "Build custom playlists, share them, or import lists straight from Letterboxd.",
  },
  {
    title: "Timeline previews",
    colorway: "daybreak",
    veilSide: "top-right",
    veilStart: 0.99,
    shot: CARD_SHOTS.timeline,
    body: () => "Hover the seek bar to preview video frames before you jump.",
  },
  {
    title: "Trakt and Simkl",
    colorway: "iris",
    veilSide: "bottom-right",
    veilStart: 0.84,
    shot: CARD_SHOTS.traktSimkl,
    body: () => "Scrobble what you watch automatically and keep watch history and ratings in sync.",
  },
  {
    title: "AniList and MyAnimeList",
    colorway: "aurora",
    veilSide: "bottom-left",
    veilStart: 0.84,
    shot: CARD_SHOTS.anilistMal,
    body: () => "Sync your anime list, episode progress and scores as you watch.",
  },
  {
    title: "Skip intros and recaps",
    colorway: "ember",
    veilSide: "bottom-right",
    veilStart: 0.84,
    shot: CARD_SHOTS.skip,
    body: () => (
      <>
        Skip automatically or press <kbd class="text-kbd">S</kbd>, wherever timestamps exist.
        <Ref n={1} />
      </>
    ),
  },
  {
    title: "Episode orders",
    colorway: "twilight",
    veilSide: "bottom-right",
    veilStart: 0.84,
    shot: CARD_SHOTS.order,
    body: () => "Watch a show in DVD, absolute or story-arc order where TMDB lists one, and Up Next follows it.",
  },
  {
    title: "Command palette",
    colorway: "prism",
    veilSide: "bottom-left",
    veilStart: 0.84,
    shot: CARD_SHOTS.palette,
    body: () => (
      <>
        Jump to any title, page, setting or action from <kbd class="text-kbd">Ctrl</kbd>{" "}
        <kbd class="text-kbd">P</kbd>, and rebind any shortcut.
      </>
    ),
  },
];

export function FeatureGrid() {
  return (
    <section id="more" class="cv-auto mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
      <div ref={reveal} class="reveal">
        <h2 class="text-headline text-[var(--ink)]">Also in Polarity</h2>
      </div>

      <ul class="mt-10 grid grid-cols-1 gap-x-6 gap-y-12 sm:grid-cols-2 lg:gap-x-8 lg:gap-y-14">
        <For each={CARDS}>
          {(card) => (
            <li ref={reveal} class="reveal">
              <Smooth
                radius={20}
                class="group relative aspect-[16/10] w-full overflow-hidden transition-transform duration-300 ease-[var(--ease-out)] motion-reduce:transition-none [@media(hover:hover)_and_(pointer:fine)]:hover:-translate-y-1 motion-reduce:[@media(hover:hover)_and_(pointer:fine)]:hover:translate-y-0"
              >
                <HeliumCard
                  shot={card.shot}
                  colorway={card.colorway}
                  veilSide={card.veilSide}
                  veilStart={card.veilStart}
                  class="size-full"
                />
              </Smooth>
              <div class="mt-4 px-0.5">
                <h3 class="text-title font-semibold text-[var(--ink)]" style={{ "font-weight": "600" }}>
                  {card.title}
                </h3>
                <p class="text-small mt-1.5 max-w-[44ch] text-pretty text-[var(--ink-2)]">{card.body()}</p>
              </div>
            </li>
          )}
        </For>
      </ul>
    </section>
  );
}
