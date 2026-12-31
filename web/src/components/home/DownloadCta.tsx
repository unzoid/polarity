import { reveal } from "../../lib/reveal";
import { DownloadButton, ReleaseNote } from "../Download";
import { Pixels } from "../Pixels";

export function DownloadCta() {
  let words!: HTMLDivElement;
  return (
    <section class="page pb-[var(--space-section)]">
      <div ref={reveal} class="reveal on-dark night relative isolate grid place-items-center overflow-hidden rounded-card px-6 py-32 text-center sm:py-20 text-ink lg:py-28">
        <Pixels shape="ball" words={() => words} />
        <div ref={words} class="flex flex-col items-center">
          <img src="/icon.png" width="256" height="256" alt="" loading="lazy" class="size-20" />
          <h2 class="text-headline mt-6">Download Polarity</h2>
          <p class="text-lede mt-4">Free, for Windows, macOS and Linux.</p>
          <DownloadButton class="mt-8" />
          <ReleaseNote class="mt-4" />
        </div>
      </div>
    </section>
  );
}
