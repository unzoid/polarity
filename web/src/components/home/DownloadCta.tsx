import { DownloadButton, ReleaseNote } from "../Download";
import { HorizonField } from "../HorizonField";
import { Smooth } from "../Smooth";
import { reveal } from "../../lib/reveal";
import { resolvedTheme } from "../../lib/theme";

export function DownloadCta() {
  let content!: HTMLDivElement;

  return (
    <section class="mt-[var(--space-section)] px-2 sm:px-3">
      <Smooth
        radius={28}
        class="mx-auto flex h-[440px] max-w-[1600px] flex-col items-center justify-start bg-[var(--hz-ground,var(--canvas-2))] pt-[72px] sm:h-[500px] sm:pt-[88px]"
      >
        <HorizonField variant="cta" calm={() => (content ? [content] : [])} class="absolute inset-0" />
        <div ref={(el) => { content = el; reveal(el); }} data-calm="" class="reveal relative flex flex-col items-center px-6 text-center">
          <img
            src="/brand/app-icon-192.webp"
            srcset="/brand/app-icon-192.webp 1x, /brand/app-icon-384.webp 2x"
            alt=""
            width="96"
            height="96"
            loading="lazy"
            decoding="async"
            class="size-24 rounded-[22px]"
            style={{
              filter: "none",
              "box-shadow":
                resolvedTheme() === "dark"
                  ? "0 24px 48px -16px rgb(0 0 0 / 0.35)"
                  : "0 24px 48px -16px rgb(20 19 24 / 0.22)",
            }}
          />
          <h2 class="text-headline mt-7 text-[var(--ink)]">Download Polarity</h2>
          <div class="mt-8">
            <DownloadButton />
          </div>
          <ReleaseNote class="mt-4" />
        </div>
      </Smooth>
    </section>
  );
}
