import { render } from "solid-js/web";
import { For, Show } from "solid-js";
import "../styles.css";
import { Layout } from "../components/Layout";
import { OpticalRibbon } from "../components/OpticalRibbon";
import { Smooth } from "../components/Smooth";
import { GROUPS, ITEMS, type Status } from "../data/roadmap";
import { reveal } from "../lib/reveal";
import { resolvedTheme } from "../lib/theme";

const ISSUES = "https://github.com/unzoid/polarity/issues";

function Badge(props: { status: Status; children: string }) {
  return (
    <span
      class="inline-flex h-[22px] w-fit items-center rounded-[6px] px-2 text-[12px] font-medium"
      style={{ background: `var(--${props.status}-bg)`, color: `var(--${props.status}-ink)` }}
    >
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
        <Smooth radius={28} class="mx-auto min-h-[540px] max-w-[1600px] sm:h-[480px] sm:min-h-0">
          <OpticalRibbon variant="vortex" tone="theme" calm={[0.24, 0.6, 0.3]} class="absolute inset-0" />
          <div class="relative mx-auto max-w-[1200px] px-6 pt-[128px] sm:px-8 sm:pt-[160px]">
            <h1 class="enter text-display text-[var(--ink)]" style={{ "--rise": "12px", "--dur": "700ms" }}>
              Roadmap
            </h1>
            <p
              class="enter text-lede mt-5 max-w-[34rem] text-[var(--ink-2)]"
              style={{ "--rise": "12px", "--delay": "80ms", "--dur": "700ms" }}
            >
              What’s being worked on, and what’s planned.
            </p>
            <div class="enter mt-8" style={{ "--rise": "12px", "--delay": "140ms", "--dur": "700ms" }}>
              <a
                href={`${ISSUES}/new`}
                class={`press inline-flex h-11 items-center rounded-full px-6 text-[0.9375rem] font-medium transition-colors duration-150 ${
                  resolvedTheme() === "dark"
                    ? "bg-[var(--ink)] text-[var(--on-ink)] hover:opacity-90"
                    : "border border-[var(--edge)] bg-[var(--surface)]/80 text-[var(--ink)] hover:bg-[var(--ink)]/5"
                }`}
              >
                Suggest a feature
              </a>
            </div>
          </div>
        </Smooth>
      </section>

      <div class="mt-[var(--space-section)] space-y-24">
        <For each={nonEmptyGroups}>
          {(group) => (
            <section class="mx-auto max-w-[1200px] px-6 sm:px-8">
              <header ref={reveal} class="reveal mb-8">
                <h2 class="text-headline text-[var(--ink)]">{group.title}</h2>
                <p class="text-lede mt-3 text-[var(--ink-2)]">{group.body}</p>
              </header>

              <ul ref={reveal} class="reveal">
                <For each={group.items}>
                  {(item) => {
                    const row = (
                      <div class="grid grid-cols-1 gap-x-6 gap-y-2 sm:grid-cols-[8rem_1fr_auto] sm:items-baseline">
                        <Badge status={item.status}>{group.badge}</Badge>
                        <div>
                          <h3 class="text-title text-[var(--ink)]">{item.title}</h3>
                          <p class="text-small mt-1.5 text-[var(--ink-2)]">{item.body}</p>
                        </div>
                        <Show when={item.issue}>
                          {(num) => (
                            <span class="text-mono text-[var(--ink-3)] tabular-nums">#{num()} ↗</span>
                          )}
                        </Show>
                      </div>
                    );

                    return (
                      <li class="border-t border-[var(--hair)] last:border-b">
                        <Show
                          when={item.issue}
                          fallback={<div class="-mx-4 px-4 py-6">{row}</div>}
                        >
                          {(num) => (
                            <a
                              href={`${ISSUES}/${num()}`}
                              class="-mx-4 block rounded-[12px] px-4 py-6 transition-colors duration-[160ms] hover:bg-[var(--surface-2)]"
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

      <p class="text-small mx-auto mt-24 max-w-[1200px] px-6 text-[var(--ink-2)] sm:px-8">
        Something missing?{" "}
        <a
          href={`${ISSUES}/new/choose`}
          class="text-[var(--accent)] underline-offset-4 hover:underline"
        >
          Open a feature request
        </a>{" "}
        on GitHub.
      </p>
    </Layout>
  );
}

render(() => <Roadmap />, document.getElementById("root")!);
