import { SHOTS } from "../../data/shots";
import { reveal } from "../../lib/reveal";
import { Heading } from "../Heading";
import { IPad, MacBook, Picture, Television } from "../Picture";
import { Service } from "../Service";
import { Ref } from "./Footnotes";

/** Two screens with the same film come together while the page scrolls. */
export function Party() {
  return (
    <section id="watch-together" class="section page overflow-clip bg-canvas-2">
      <div ref={reveal} class="reveal text-center">
        <Heading title="Watch parties" isCentred>
          Start a party from the player and share the <span class="whitespace-nowrap">six-character</span> code. Everyone sees the
          same moment, and when one person pauses, it pauses for everyone. The host can keep the controls to themselves.
        </Heading>
        <p class="text-caption mt-5 text-ink-2">Everyone needs a free account.</p>
      </div>
      <div class="come-together mt-12 lg:mt-16">
        <MacBook class="w-[86%] max-sm:-ml-[14%] max-sm:w-[112%]">
          <Picture of={SHOTS.party} sizes="(min-width: 78rem) 56rem, 95vw" />
        </MacBook>
        <IPad class="ml-auto w-[48%] max-sm:-mr-[4%] max-sm:w-[62%]">
          <Picture of={SHOTS.film} sizes="(min-width: 78rem) 35rem, 58vw" />
        </IPad>
      </div>
    </section>
  );
}

/** The picture fills the window, and turns out to be on a television. */
export function Tv() {
  return (
    <section id="tv" class="on-dark bg-canvas text-ink">
      <div class="room">
        <div class="stage gap-10">
          <div class="shrinks">
            <div>
              <img src={`/shots/${SHOTS.tv.name}-half.avif`} alt="" loading="lazy" decoding="async" class="glow" />
              <Television>
                <Picture of={SHOTS.tv} sizes="100vw" />
              </Television>
            </div>
          </div>
          <div class="arrives flex-none">
            <Heading title="TV mode and casting" isCentred>
              Cast a film to your TV with Chromecast or AirPlay. If your computer is connected to the TV, press <kbd>F10</kbd> for
              a larger layout that works with a game controller, a remote or the arrow keys.
            </Heading>
            <p class="text-caption mt-4 text-center text-ink-2">
              Apps for Android TV and Apple TV are on the{" "}
              <a href="/roadmap/" class="text-accent underline-offset-4 hover:underline">
                roadmap
              </a>
              .
            </p>
          </div>
        </div>
      </div>
    </section>
  );
}

export function Anime() {
  return (
    <section id="anime" class="section page overflow-clip bg-canvas-2">
      <div class="grid items-center gap-x-16 gap-y-12 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)]">
        <div ref={reveal} class="reveal">
          <Heading title="Anime">
            The Anime page shows what’s airing this season.
            <Ref n={2} /> Filler episodes are marked, and you can have them skipped.
            <Ref n={1} /> <Service of="anilist" /> and <Service of="myanimelist" /> are updated as you watch.
          </Heading>
        </div>
        <IPad class="slides-in max-lg:-mx-2 lg:w-[54rem]">
          <Picture of={SHOTS.anime} sizes="(min-width: 64rem) 50rem, 90vw" />
        </IPad>
      </div>
    </section>
  );
}
