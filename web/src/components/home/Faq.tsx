import { For, type JSX } from "solid-js";
import { reveal } from "../../lib/reveal";

type Question = {
  q: string;
  a: () => JSX.Element;
};

const Link = (props: { href: string; children: JSX.Element }) => (
  <a href={props.href} class="text-accent underline underline-offset-4">
    {props.children}
  </a>
);

const QUESTIONS: Question[] = [
  {
    q: "Does it come with anything to watch?",
    a: () => "No. It plays the files on your computer and what your add-ons return, and it doesn’t come with add-ons for movies or shows.",
  },
  {
    q: "Which add-ons work with it?",
    a: () =>
      "The ones that use the Stremio add-on protocol. You add one with its URL in Settings → Add-ons. Polarity isn’t made or endorsed by Stremio.",
  },
  {
    q: "What does it cost?",
    a: () => "Nothing. There’s no paid version, and all of it is in the free app.",
  },
  {
    q: "Do I need an account?",
    a: () => "Only for watch parties, profiles, and keeping your devices in sync. The rest works without one.",
  },
  {
    q: "Does it run on a Mac or on Linux?",
    a: () => (
      <>
        Yes, on Macs with Apple Silicon, and on Linux as an AppImage, a .deb or an .rpm. They’re all on the{" "}
        <Link href="/download/">download page</Link>.
      </>
    ),
  },
  {
    q: "Is there a phone app?",
    a: () =>
      "There are previews for Android and iOS. The Android one doesn’t update itself yet. The iOS one is unsigned, so you have to sign it yourself before you can install it.",
  },
  {
    q: "Where do I report a bug?",
    a: () => (
      <>
        <Link href="https://github.com/unzoid/polarity/issues/new/choose">Open an issue on GitHub</Link>. If it’s a security
        problem, please don’t post it there. <Link href="https://github.com/unzoid/polarity/blob/master/SECURITY.md">SECURITY.md</Link>{" "}
        says how to report it privately.
      </>
    ),
  },
];

export function Faq() {
  return (
    <section id="faq" class="mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
      <div ref={reveal} class="reveal">
        <h2 class="text-headline text-head">Questions</h2>

        <div class="mt-8 border-t border-[var(--hair)]">
          <For each={QUESTIONS}>
            {(item) => (
              <details class="faq-item group border-b border-[var(--hair)]">
                <summary class="text-title flex cursor-pointer list-none items-center justify-between gap-6 py-5 text-[var(--ink)] [&::-webkit-details-marker]:hidden">
                  {item.q}
                  <svg
                    viewBox="0 0 16 16"
                    aria-hidden="true"
                    class="size-4 shrink-0 text-accent transition-transform duration-200 ease-[var(--ease-out)] group-open:rotate-45 motion-reduce:transition-none"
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
