import { For } from "solid-js";

const WORDS =
  "Polarity plays the files on your computer and streams from the add-ons you install. It keeps your list, and remembers where you stopped.".split(" ");

/** The words light up one after the other while the page scrolls. */
export function Overview() {
  return (
    <section id="features" class="page py-[var(--space-section)]">
      <p class="lights-up text-headline mx-auto max-w-[60rem] !leading-[1.16] [text-wrap:pretty]" style={{ "--words": WORDS.length }}>
        <For each={WORDS}>{(word, i) => <><span class="whitespace-nowrap" style={{ "--word": i() }}>{word}</span> </>}</For>
      </p>
    </section>
  );
}
