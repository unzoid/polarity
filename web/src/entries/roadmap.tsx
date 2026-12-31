import { render } from "solid-js/web";
import { For, Show } from "solid-js";
import "../styles.css";
import { Layout } from "../components/Layout";
import { Pixels } from "../components/Pixels";
import { ChevronRightIcon } from "../components/Icons";
import { GROUPS, ITEMS, type Status } from "../data/roadmap";
import { reveal } from "../lib/reveal";

const ISSUES = "https://github.com/unzoid/polarity/issues";

function Roadmap() {
  const nonEmptyGroups = GROUPS.map((group) => ({
    ...group,
    items: ITEMS.filter((i) => i.status === group.status),
  })).filter((g) => g.items.length > 0);

  let words!: HTMLDivElement;
  return (
    <Layout>
      <section class="page relative isolate overflow-clip pt-32 pb-72 sm:pb-24 lg:pt-52 lg:pb-44">
        <Pixels shape="tunnel" at={[0.7, 0.5]} fade={[140, 240]} narrow={{ at: [0.6, 0.76] }} class="behind-title" words={() => words} />
        <div ref={words} class="enter w-fit">
          <h1 class="text-hero">Roadmap</h1>
          <p class="text-lede mt-5">What’s being worked on, and what’s planned.</p>
          <a
            href={`${ISSUES}/new`}
            class="press mt-9 inline-flex h-11 items-center rounded-full bg-button px-[1.3125rem] text-on-button hover:bg-button-hover"
          >
            Suggest a feature
          </a>
        </div>
      </section>

      <For each={nonEmptyGroups}>
        {(group) => (
          <section class="page pt-[var(--space-section)]">
            <header ref={reveal} class="reveal">
              <h2 class="text-section">{group.title}</h2>
              <p class="text-lede mt-3">{group.body}</p>
            </header>
            <ul ref={reveal} class="reveal mt-10 grid gap-5 md:grid-cols-2 lg:mt-14">
              <For each={group.items}>
                {(item) => (
                  <li class="flex min-h-52 flex-col rounded-card bg-canvas-2 p-7 lg:p-8">
                    <p class="text-caption text-ink-2">{group.badge}</p>
                    <h3 class="text-title mt-2">{item.title}</h3>
                    <p class="mt-2 text-ink-2">{item.body}</p>
                    <Show when={item.issue}>
                      {(num) => (
                        <a href={`${ISSUES}/${num()}`} class="mt-auto inline-flex items-center gap-0.5 pt-5 text-accent underline-offset-4 hover:underline">
                          Issue #{num()}
                          <ChevronRightIcon class="size-4" stroke-width={2.2} />
                        </a>
                      )}
                    </Show>
                  </li>
                )}
              </For>
            </ul>
          </section>
        )}
      </For>

      <p class="section page text-ink-2">
        Something missing?{" "}
        <a href={`${ISSUES}/new/choose`} class="text-accent underline-offset-4 hover:underline">
          Open a feature request
        </a>{" "}
        on GitHub.
      </p>
    </Layout>
  );
}

render(() => <Roadmap />, document.getElementById("root")!);
