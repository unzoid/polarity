import { For, type JSX } from "solid-js";
import { reveal } from "../../lib/reveal";
import { ChevronDownIcon } from "../Icons";

type Question = {
  q: string;
  a: () => JSX.Element;
};

const Link = (props: { href: string; children: JSX.Element }) => (
  <a href={props.href} class="text-accent underline-offset-4 hover:underline">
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
    <section id="faq" class="section page">
      <h2 ref={reveal} class="reveal text-headline">
        Frequently asked questions
      </h2>
      <div class="mt-10 border-t border-hair lg:mt-14">
        <For each={QUESTIONS}>
          {(item) => (
            <details class="faq-item group border-b border-hair">
              <summary class="text-title flex cursor-pointer list-none items-center justify-between gap-6 py-6 lg:py-7 [&::-webkit-details-marker]:hidden">
                {item.q}
                <ChevronDownIcon
                  class="size-6 shrink-0 text-ink-2 transition-transform duration-300 ease-[var(--ease-out)] group-open:rotate-180 motion-reduce:transition-none"
                  stroke-width={2}
                />
              </summary>
              <p class="max-w-[48rem] pb-8 text-ink-2">{item.a()}</p>
            </details>
          )}
        </For>
      </div>
    </section>
  );
}
