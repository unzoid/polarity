import { Match, Switch, type JSX } from "solid-js";
import { DownloadButton, ReleaseNote } from "../Download";
import { GitHubButton } from "../GitHub";
import { Sky, type SkyProps } from "../Sky";
import { Stage } from "../Stage";
import { SHOTS } from "../../data/shots";
import { release, released } from "../../lib/release";

const beat = (delay: number): JSX.CSSProperties => ({ "--delay": `${delay}ms` });

export function Hero() {
  let words!: HTMLDivElement;
  const sky: SkyProps = { tone: "blue", x: 0.62, y: 0.3, zoom: 0.92, soft: 0.4, light: 0.5, detail: 0.7, words: () => words };
  return (
    <section class="px-2 pt-2 sm:px-3 sm:pt-3">
      <div class="on-blue relative mx-auto max-w-[1600px] overflow-hidden rounded-[6px] lg:h-[clamp(720px,calc(100svh-24px),960px)]">
        <Sky {...sky} />
        <div class="relative z-10 mx-auto max-w-[1200px] px-6 pt-[120px] sm:px-8 lg:pt-[128px] xl:pt-[136px] 2xl:pt-[160px]">
          <div ref={words} class="w-fit">
            <p class="text-mono min-h-4 text-ink-2 tabular-nums">
              <Switch>
                <Match when={release()?.version}>
                  {(version) => (
                    <a href={release()!.notes} class="underline-offset-4 hover:underline">
                      Version {version()}
                      {released() && ` · ${released()}`}
                    </a>
                  )}
                </Match>
                <Match when={release() === null}>Windows · macOS · Linux</Match>
              </Switch>
            </p>

            <h1 class="enter text-display mt-5 max-w-[13ch] text-head" style={beat(0)}>
              A player for your movies, shows and anime
            </h1>

            <p class="enter text-lede mt-6 max-w-[27rem] text-ink-2" style={beat(80)}>
              Polarity plays the files on your computer and streams from the add-ons you install. It keeps your list and
              remembers where you stopped.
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

        <Stage
          shot={SHOTS.home}
          pose={{ left: "max(47%, 600px)", top: 27, width: "max(66%, 820px)", turn: "rotateX(16deg) rotateY(-20deg) rotateZ(5deg)" }}
          small={{ left: 7, top: 12, width: 150, turn: "rotateX(14deg) rotateY(-16deg) rotateZ(4deg)" }}
          sizes="(min-width: 1024px) 1600px, 150vw"
          sky={sky}
          isOnSky
          fade={[0.15, 1, 0.72]}
          isFirst
          class="relative mt-10 text-ice aspect-square sm:aspect-[4/3] lg:absolute lg:inset-0 lg:mt-0 lg:aspect-auto"
        />
      </div>
    </section>
  );
}
