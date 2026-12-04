import type { JSX } from "solid-js";
import { DownloadButton, ReleaseNote } from "./Download";
import { GitHubButton } from "./GitHub";
import { Flutes } from "./Flutes";
import { Smooth } from "./Smooth";

/** Inline vars for the `.enter` keyframe: delay, duration, rise distance, start scale. */
const beat = (delay: number, dur: number, rise: number, extra: JSX.CSSProperties = {}): JSX.CSSProperties => ({
  "--delay": `${delay}ms`,
  "--dur": `${dur}ms`,
  "--rise": `${rise}px`,
  ...extra,
});

/**
 * One large glass card under the (transparent) navbar: star-shaped flutes radiate from the top right,
 * the copy sits left, and the app rises out of the card's bottom edge.
 */
export function Hero() {
  return (
    <section class="px-2 pt-2 sm:px-3 sm:pt-3">
      <Smooth radius={28} class="mx-auto max-w-[1600px]">
        <Flutes shape="star" count={6} origin={[0.86, 0.14]} drift={0.05} class="absolute inset-0" />
        <div class="relative mx-auto max-w-[1200px] px-6 pt-32 sm:px-8 sm:pt-40">
          <h1 class="enter text-display" style={beat(0, 700, 14)}>
            Polarity
          </h1>
          <p class="enter text-lede mt-5 max-w-[30rem] text-balance text-mute" style={beat(80, 650, 10)}>
            A desktop player and library for your shows, movies and anime.
          </p>
          <div class="enter mt-9 flex flex-col items-start gap-4" style={beat(140, 650, 8)}>
            <div class="flex flex-wrap gap-3">
              <DownloadButton />
              <GitHubButton />
            </div>
            <ReleaseNote />
          </div>

          {/* No entrance delay on the LCP screenshot so it paints immediately on first frame. */}
          <div
            class="enter relative mt-16 -mb-[14%] sm:mt-20"
            style={beat(0, 650, 20, { "--from-scale": "0.99" })}
          >
            {/* Static box-shadow underlay avoids a 60px filter: drop-shadow() pass during entrance. */}
            <div
              aria-hidden="true"
              class="pointer-events-none absolute inset-0 rounded-[18px] shadow-[0_30px_60px_var(--shadow)]"
            />
            <Smooth radius={18} edge="var(--edge)">
              <img
                src="/profiles.webp"
                alt="Polarity's profile picker: who's watching?"
                width="1426"
                height="886"
                class="block w-full"
                fetchpriority="high"
                decoding="async"
              />
            </Smooth>
          </div>
        </div>
      </Smooth>
    </section>
  );
}
