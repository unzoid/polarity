import type { JSX } from "solid-js";
import { SHOTS } from "../../data/shots";
import { DOWNLOAD_PAGE } from "../../lib/release";
import { DownloadButton } from "../Download";
import { Pixels } from "../Pixels";
import { ChevronRightIcon } from "../Icons";
import { IPad, Picture } from "../Picture";

const after = (delay: number): JSX.CSSProperties => ({ "--delay": `${delay}ms` });

export function Hero() {
  let words!: HTMLDivElement;
  return (
    <section class="page relative isolate overflow-clip pt-28 pb-[var(--space-section)] text-center lg:pt-32">
      <div ref={words} class="enter mx-auto w-fit">
        <img src="/icon.png" width="256" height="256" alt="Polarity" class="mx-auto size-20 lg:size-24" />
        <h1 class="text-hero mx-auto mt-7 max-w-[20ch]">A player for your movies, shows and anime</h1>
        <p class="text-lede mx-auto mt-5 max-w-[34rem]">
          Free and open source, for Windows, macOS and Linux. There are previews for iPad, iPhone and Android.
        </p>
        <div class="mt-7 flex flex-wrap items-center justify-center gap-x-6 gap-y-2">
          <DownloadButton />
          <a href={DOWNLOAD_PAGE} class="inline-flex min-h-11 items-center gap-0.5 text-accent underline-offset-4 hover:underline">
            Other platforms
            <ChevronRightIcon class="size-4" stroke-width={2.2} />
          </a>
        </div>
      </div>
      <div class="enter relative mt-12 lg:mt-16" style={after(120)}>
        <Pixels shape="ribbon" at={[0.5, 0.62]} fade={[260, 260]} narrow={{ at: [0.5, 0.87], fade: [260, 80] }} class="behind-ipad" words={() => words} />
        <IPad class="stands-up -mx-2 sm:mx-auto sm:max-w-[62rem]">
          <Picture of={SHOTS.home} isFirst sizes="(min-width: 72rem) 57.75rem, 86vw" />
        </IPad>
      </div>
    </section>
  );
}
