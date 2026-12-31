import { DownloadButton, ReleaseNote } from "../Download";
import { Rays } from "../Rays";
import { Sky } from "../Sky";

export function DownloadCta() {
  let words!: HTMLDivElement;
  return (
    <section class="mt-[var(--space-section)] px-2 sm:px-3">
      <div class="on-blue relative mx-auto grid h-[480px] max-w-[1600px] place-items-center overflow-hidden rounded-[6px] sm:h-[560px]">
        <Sky tone="blue" x={0.5} y={0.34} zoom={0.8} soft={0.8} detail={0.6} light={0.3} words={() => words} />
        <Rays hole={() => words} class="absolute inset-0 h-full text-ice" />
        <div ref={words} class="relative flex flex-col items-center px-6 py-8 text-center sm:px-10 sm:py-10">
          <h2 class="text-headline text-head">Download Polarity</h2>
          <div class="mt-7">
            <DownloadButton />
          </div>
          <ReleaseNote class="mt-4" />
        </div>
      </div>
    </section>
  );
}
