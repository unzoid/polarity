import { Match, Switch, type JSX } from "solid-js";
import { DownloadButton, ReleaseNote } from "../Download";
import { GitHubButton } from "../GitHub";
import { HorizonField } from "../HorizonField";
import { OpticalStage } from "../OpticalStage";
import { Smooth } from "../Smooth";
import { STAGE_SHOTS } from "../../data/shots";
import { release } from "../../lib/release";

const beat = (delay: number): JSX.CSSProperties => ({
  "--delay": `${delay}ms`,
  "--dur": "700ms",
  "--rise": "12px",
});

export function Hero() {
  let textBlock!: HTMLDivElement;

  const published = () => {
    const at = release()?.publishedAt;
    return at ? new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" }) : null;
  };

  return (
    <section class="px-2 pt-2 sm:px-3 sm:pt-3">
      <Smooth
        radius={28}
        class="mx-auto max-w-[1600px] bg-[var(--hz-ground,var(--canvas-2))] lg:h-[clamp(720px,calc(100svh-24px),960px)]"
      >
        <HorizonField variant="hero" calm={() => (textBlock ? [textBlock] : [])} class="absolute inset-0" />

        <div class="relative z-10 mx-auto max-w-[1200px] px-6 pt-[128px] sm:px-8 lg:grid lg:grid-cols-12 lg:gap-8 lg:pt-[148px]">
          <div ref={textBlock} data-calm="" class="lg:col-span-7">
            <p class="text-mono min-h-4 text-[var(--ink-2)] tabular-nums">
              <Switch>
                <Match when={release()?.version}>
                  {(version) => (
                    <a
                      href={release()!.notes}
                      class="underline-offset-4 transition-colors duration-150 hover:text-[var(--ink)] hover:underline"
                    >
                      Version {version()}
                      {published() && ` · ${published()}`}
                    </a>
                  )}
                </Match>
                <Match when={release() === null}>Windows · macOS · Linux</Match>
              </Switch>
            </p>

            <h1 class="enter text-display mt-5 max-w-[17ch] text-[var(--ink)]" style={beat(0)}>
              One player for shows, movies and anime
            </h1>

            <p class="enter text-lede mt-5 max-w-[38rem] text-[var(--ink-2)]" style={beat(80)}>
              Polarity plays the files on your computer and streams from the{" "}
              <span class="whitespace-nowrap">add-ons</span> you install. You can search by describing a plot or a mood.
            </p>

            <div class="enter mt-8 flex flex-wrap items-center gap-3" style={beat(140)}>
              <DownloadButton />
              <GitHubButton label="Source on GitHub" />
            </div>

            <div class="enter mt-4" style={beat(200)}>
              <ReleaseNote showVersion={false} />
            </div>
          </div>
        </div>

        <div class="relative mx-auto mt-10 -mb-[10%] max-w-[1200px] px-6 sm:mt-14 sm:-mb-[14%] sm:px-8 lg:absolute lg:top-[42%] lg:right-[-6%] lg:left-[30%] lg:m-0 lg:max-w-none lg:px-0">
          <div
            class="w-full sm:w-[112%] lg:w-full"
            style={{ "aspect-ratio": `${STAGE_SHOTS.show.width} / ${STAGE_SHOTS.show.height}` }}
          >
            <OpticalStage shot={STAGE_SHOTS.show} preset="hero" focus={[0.38, 0.52]} class="size-full" />
          </div>
        </div>
      </Smooth>
    </section>
  );
}
