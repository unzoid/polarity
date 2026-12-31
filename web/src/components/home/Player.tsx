import { createSignal, onMount, type JSX } from "solid-js";
import { SHOTS, type Shot } from "../../data/shots";
import { follow, goTo } from "../../lib/follow";
import { reveal } from "../../lib/reveal";
import { Heading } from "../Heading";
import { IPad, Picture, Pictures } from "../Picture";
import { Ref } from "./Footnotes";

interface Part {
  title: string;
  words: () => JSX.Element;
  shot: Shot;
  /**
   * Where the timeline is in this part, from 0 to 1, for how far the page is in it. It runs along unless this says that
   * the player jumps, as `[from, to]`.
   */
  jump?: [from: number, to: number];
  /** What the clock says at its start and at its end. In the pictures it says the same. */
  time: [number, number];
}

const PARTS: Part[] = [
  {
    title: "Best match",
    shot: SHOTS.sources,
    time: [0, 60],
    words: () =>
      "When your add-ons have several versions of a film, Polarity picks the one that suits your screen, connection and language. You can change the rules or choose one yourself.",
  },
  {
    title: "Skip intros",
    shot: SHOTS.skip,
    time: [60, 140],
    jump: [0.45, 0.94],
    words: () => (
      <>
        A button skips the intro, the recap or the credits. You can also have them skipped automatically.
        <Ref n={1} />
      </>
    ),
  },
  {
    title: "Say again",
    shot: SHOTS.again,
    time: [140, 215],
    jump: [0.78, 0.36],
    words: () => (
      <>
        Press <kbd>R</kbd> to replay the last line with subtitles and louder voices. Press it again to hear it slower.
      </>
    ),
  },
  {
    title: "Two subtitles",
    shot: SHOTS.two,
    time: [215, 280],
    words: () => "Show a second language together with the first, and shift subtitles that come too early or too late.",
  },
  {
    title: "Picture in picture",
    shot: SHOTS.home,
    time: [280, 500],
    words: () => "Keep the film in a small window on top of your other work.",
  },
  {
    title: "Next episode",
    shot: SHOTS.next,
    time: [500, 603],
    words: () => "The next episode starts loading before this one ends, so there’s no wait in between.",
  },
];
const SMALL = PARTS.findIndex(({ title }) => title === "Picture in picture");
const LENGTH = PARTS[PARTS.length - 1].time[1];

/** Where the timeline is in a part. It runs up to the jump, and goes on after it until the part ends. */
function played({ jump }: Part, done: number) {
  if (!jump) return done;
  const [from, to] = jump;
  return done < 0.5 ? (done / 0.5) * from : to + ((done - 0.5) / 0.5) * (1 - to);
}
const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/** The page is the timeline: it plays while somebody scrolls, with what the player does at that moment. */
export function Player() {
  let section!: HTMLDivElement;
  const [at, setAt] = createSignal(0);
  onMount(() => follow(section, setAt));

  const shown = () => Math.min(PARTS.length - 1, Math.floor(at() * PARTS.length));
  const now = () => played(PARTS[shown()], at() * PARTS.length - shown());
  const time = () => {
    const [from, to] = PARTS[shown()].time;
    return from + now() * (to - from);
  };
  const isOn = (index: number) => (shown() === index ? "" : undefined);

  return (
    <section id="player" class="on-dark bg-canvas text-ink">
      <div class="page pt-[var(--space-section)]">
        <div ref={reveal} class="reveal">
          <Heading title="Player" isCentred>
            Open a file, or drop it on the window. Polarity plays most formats, including HDR and Dolby Vision. Hover over the
            timeline to preview that part of the film.
          </Heading>
        </div>
      </div>
      <div ref={section} style={{ height: `calc(100svh + ${PARTS.length * 52}vh)` }}>
        <div class="stage gap-6 lg:gap-9">
          <div class="flex min-h-0 w-full items-center gap-x-14 gap-y-6 beside:justify-between stacked:flex-col">
            <ol class="layers relative z-1 w-full max-w-[24rem] flex-1 stacked:order-last stacked:max-w-[34rem] stacked:flex-none stacked:text-center">
              {PARTS.map(({ title, words }, i) => (
                <li data-on={isOn(i)} inert={shown() !== i}>
                  <h3 class="text-headline">{title}</h3>
                  <p class="mt-3 text-ink-2 lg:mt-4 lg:text-[1.1875rem]">{words()}</p>
                </li>
              ))}
            </ol>
            <div class="stage-ipad pans" data-part={shown()}>
              <IPad>
                <Pictures of={PARTS.map(({ shot }) => shot)} shown={shown()} sizes="(min-width: 64rem) 45rem, 150vw" />
              </IPad>
              <div class="small-window" data-on={isOn(SMALL)} aria-hidden={shown() !== SMALL}>
                <Picture of={SHOTS.small} sizes="" />
              </div>
            </div>
          </div>
          <div class="timeline">
            <span class="sm:w-9 sm:text-right" aria-hidden="true">
              {clock(time())}
            </span>
            <ol class="flex flex-1 gap-[3px]">
              {PARTS.map(({ title }, i) => (
                <li class="flex-1">
                  <button type="button" aria-current={shown() === i ? "step" : undefined} onClick={() => goTo(section, (i + 0.2) / PARTS.length)}>
                    <span class="track">
                      <span style={{ transform: `scaleX(${shown() > i ? 1 : shown() === i ? now() : 0})` }} />
                    </span>
                    <span class="max-lg:sr-only">{title}</span>
                  </button>
                </li>
              ))}
            </ol>
            <span class="max-sm:text-right sm:w-9" aria-hidden="true">
              −{clock(LENGTH - time())}
            </span>
          </div>
        </div>
      </div>
    </section>
  );
}
