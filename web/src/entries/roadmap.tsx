import { render } from "solid-js/web";
import { For, Show } from "solid-js";
import "../styles.css";
import { Layout } from "../components/Layout";
import { OpticalRibbon } from "../components/OpticalRibbon";
import { GROUPS, ITEMS, type Status } from "../data/roadmap";
import { reveal } from "../lib/reveal";

const ISSUES = "https://github.com/unzoid/polarity/issues";

const BADGES: Record<Status, string> = {
  beta: "bg-accent-soft text-accent",
  progress: "bg-button text-on-button",
  planned: "border border-hair text-ink-2",
};

function Badge(props: { status: Status; children: string }) {
  return (
    <span class={`inline-flex h-[22px] w-fit items-center rounded-[3px] px-2 text-[12px] font-medium ${BADGES[props.status]}`}>
      {props.children}
    </span>
  );
}

function Roadmap() {
  const nonEmptyGroups = GROUPS.map((group) => ({
    ...group,
    items: ITEMS.filter((i) => i.status === group.status),
  })).filter((g) => g.items.length > 0);

  return (
    <Layout>
      <section class="px-2 pt-2 sm:px-3 sm:pt-3">
        <div class="on-blue relative mx-auto min-h-[540px] max-w-[1600px] overflow-hidden rounded-[6px] sm:h-[480px] sm:min-h-0">
          <OpticalRibbon variant="vortex" tone="blue" calm={[0.24, 0.6, 0.3]} class="absolute inset-0" />
          <div class="relative mx-auto max-w-[1200px] px-6 pt-[128px] sm:px-8 sm:pt-[160px]">
            <h1 class="enter text-display text-head" style={{ "--rise": "12px", "--dur": "700ms" }}>
              Roadmap
            </h1>
            <p
              class="enter text-lede mt-5 max-w-[34rem] text-ink-2"
              style={{ "--rise": "12px", "--delay": "80ms", "--dur": "700ms" }}
            >
              What’s being worked on, and what’s planned.
            </p>
            <div class="enter mt-8" style={{ "--rise": "12px", "--delay": "140ms", "--dur": "700ms" }}>
              <a
                href={`${ISSUES}/new`}
                class="press inline-flex h-12 items-center rounded-[4px] bg-button px-6 text-base font-medium text-on-button hover:opacity-90"
              >
                Suggest a feature
              </a>
            </div>
          </div>
        </div>
      </section>

      <div class="mt-[var(--space-section)] space-y-24">
        <For each={nonEmptyGroups}>
          {(group) => (
            <section class="mx-auto max-w-[1200px] px-6 sm:px-8">
              <header ref={reveal} class="reveal mb-8">
                <h2 class="text-headline text-head">{group.title}</h2>
                <p class="text-lede mt-3 text-ink-2">{group.body}</p>
              </header>

              <ul ref={reveal} class="reveal">
                <For each={group.items}>
                  {(item) => {
                    const row = (
                      <div class="grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-[8rem_1fr_auto] sm:items-baseline">
                        <Badge status={item.status}>{group.badge}</Badge>
                        <div>
                          <h3 class="text-title text-ink">{item.title}</h3>
                          <p class="text-small mt-1.5 text-ink-2">{item.body}</p>
                        </div>
                        <Show when={item.issue}>
                          {(num) => (
                            <span class="text-mono text-ink-3 tabular-nums">#{num()} ↗</span>
                          )}
                        </Show>
                      </div>
                    );

                    return (
                      <li class="border-t border-hair last:border-b">
                        <Show
                          when={item.issue}
                          fallback={<div class="-mx-4 px-4 py-6">{row}</div>}
                        >
                          {(num) => (
                            <a
                              href={`${ISSUES}/${num()}`}
                              class="-mx-4 block rounded-[4px] px-4 py-6 transition-colors duration-[160ms] hover:bg-surface-2"
                            >
                              {row}
                            </a>
                          )}
                        </Show>
                      </li>
                    );
                  }}
                </For>
              </ul>
            </section>
          )}
        </For>
      </div>

      <p class="text-small mx-auto mt-24 max-w-[1200px] px-6 text-ink-2 sm:px-8">
        Something missing?{" "}
        <a
          href={`${ISSUES}/new/choose`}
          class="text-accent underline-offset-4 hover:underline"
        >
          Open a feature request
        </a>{" "}
        on GitHub.
      </p>
    </Layout>
  );
}

render(() => <Roadmap />, document.getElementById("root")!);
