import { For, type JSX } from "solid-js";
import { reveal } from "../../lib/reveal";

type Question = {
  q: string;
  a: () => JSX.Element;
};

const QUESTIONS: Question[] = [
  {
    q: "Does Polarity come with anything to watch?",
    a: () => "No. It plays files on your computer and what the add-ons you install return.",
  },
  {
    q: "Which add-ons work with it?",
    a: () =>
      "Add-ons that use the Stremio add-on protocol. You add one by its URL in Settings → Add-ons. Polarity isn’t made or endorsed by Stremio.",
  },
  {
    q: "Does it cost anything?",
    a: () => "No. Polarity is MIT-licensed and every feature is in the free app.",
  },
  {
    q: "Do I need an account?",
    a: () =>
      "No. Polarity works fully signed out. An account adds sync between your devices, profiles and watch parties.",
  },
  {
    q: "Does it work on a Mac or on Linux?",
    a: () => (
      <>
        Yes. There’s a macOS app for Apple Silicon, and Linux builds as an AppImage, .deb and .rpm, all on the{" "}
        <a href="/download/" class="text-[var(--accent)] underline-offset-4 hover:underline">
          download page
        </a>
        .
      </>
    ),
  },
  {
    q: "Is there a phone app?",
    a: () =>
      "Android and iOS builds are in preview. The Android APK doesn’t update itself yet, and the iOS build is unsigned, so you sign it yourself to install it.",
  },
  {
    q: "Something doesn’t work. Where do I report it?",
    a: () => (
      <>
        <a
          href="https://github.com/unzoid/polarity/issues/new/choose"
          class="text-[var(--accent)] underline-offset-4 hover:underline"
        >
          Open an issue
        </a>{" "}
        with the form that fits. Security problems go privately, as{" "}
        <a
          href="https://github.com/unzoid/polarity/blob/master/SECURITY.md"
          class="text-[var(--accent)] underline-offset-4 hover:underline"
        >
          SECURITY.md
        </a>{" "}
        says, never in a public issue.
      </>
    ),
  },
];

export function Faq() {
  return (
    <section id="faq" class="cv-auto mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
      <div ref={reveal} class="reveal">
        <h2 class="text-headline text-[var(--ink)]">Questions</h2>

        <div class="mt-8 border-t border-[var(--hair)]">
          <For each={QUESTIONS}>
            {(item) => (
              <details class="faq-item group border-b border-[var(--hair)]">
                <summary class="text-title flex cursor-pointer list-none items-center justify-between gap-6 py-5 text-[var(--ink)] [&::-webkit-details-marker]:hidden">
                  {item.q}
                  <svg
                    viewBox="0 0 16 16"
                    aria-hidden="true"
                    class="size-4 shrink-0 text-[var(--ink-3)] transition-transform duration-200 ease-[var(--ease-out)] group-open:rotate-45 motion-reduce:transition-none"
                  >
                    <path d="M8 2v12M2 8h12" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
                  </svg>
                </summary>
                <p class="max-w-[44rem] pb-6 text-[var(--ink-2)]">{item.a()}</p>
              </details>
            )}
          </For>
        </div>
      </div>
    </section>
  );
}
