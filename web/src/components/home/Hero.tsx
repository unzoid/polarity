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

        <div class="relative z-10 mx-auto max-w-[1200px] px-6 pt-[128px] sm:px-8 lg:grid lg:grid-cols-12 lg:gap-8 lg:pt-[108px] xl:pt-[124px] 2xl:pt-[148px]">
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

            <p
              class="enter text-lede mt-5 max-w-[38rem] text-[var(--ink-2)] lg:max-w-[29rem] xl:max-w-[33rem] 2xl:max-w-[38rem]"
              style={beat(80)}
            >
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

        <div class="relative mx-auto mt-10 -mb-[7%] max-w-[1200px] pr-0 pl-6 sm:mt-14 sm:-mb-[7%] sm:pl-8 lg:absolute lg:top-[54%] lg:right-[-10%] lg:left-[49%] lg:m-0 lg:max-w-none lg:px-0 xl:top-[48%] xl:right-[-6%] xl:left-[48%] 2xl:top-[46%] 2xl:right-[-6%] 2xl:left-[46%]">
          <div
            class="w-[106%] sm:w-[105%] lg:w-full"
            style={{ "aspect-ratio": `${STAGE_SHOTS.show.width} / ${STAGE_SHOTS.show.height}` }}
          >
            <OpticalStage
              shot={STAGE_SHOTS.show}
              priority
              sizes="(min-width: 1024px) min(992px, 62vw), (min-width: 640px) 100vw, 350px"
              class="size-full"
            />
          </div>
        </div>
      </Smooth>
    </section>
  );
}
