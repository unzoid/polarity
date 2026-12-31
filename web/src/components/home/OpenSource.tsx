import { createResource, createSignal, For, Match, onCleanup, onMount, Switch } from "solid-js";
import { parseClosedIssues, type ClosedIssue } from "../../../server/app";
import { ArrowUpRightIcon, CircleCheckIcon } from "../Icons";
import { GitHubButton, REPO_URL } from "../GitHub";
import { OpticalRibbon } from "../OpticalRibbon";
import { reveal } from "../../lib/reveal";

const ISSUES_CACHE_KEY = "polarity:issues:v1";
const ISSUES_CACHE_TTL_MS = 5 * 60 * 1000;
const GITHUB_ISSUES_FALLBACK_URL =
  "https://api.github.com/repos/unzoid/polarity/issues?state=closed&sort=updated&per_page=50";

function readCachedIssues(): ClosedIssue[] | null {
  try {
    const raw = sessionStorage.getItem(ISSUES_CACHE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as { at: number; data: ClosedIssue[] };
    if (Date.now() - parsed.at < ISSUES_CACHE_TTL_MS && Array.isArray(parsed.data) && parsed.data.length > 0) {
      return parsed.data;
    }
  } catch {
    // Ignore storage errors (private mode / quota).
  }
  return null;
}

function writeCachedIssues(data: ClosedIssue[]) {
  if (data.length === 0) return;
  try {
    sessionStorage.setItem(ISSUES_CACHE_KEY, JSON.stringify({ at: Date.now(), data }));
  } catch {
    // Ignore storage errors.
  }
}

function fetchWithTimeout(url: string, timeoutMs: number, init?: RequestInit): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  return fetch(url, { ...init, signal: controller.signal }).finally(() => clearTimeout(timer));
}

async function fetchIssues(): Promise<ClosedIssue[] | null> {
  const cached = readCachedIssues();
  if (cached) return cached;

  try {
    const res = await fetchWithTimeout("/api/issues", 5000);
    if (res.ok) {
      const data = (await res.json()) as ClosedIssue[];
      if (Array.isArray(data) && data.length > 0) {
        writeCachedIssues(data);
        return data;
      }
    }
  } catch {
    // Fall through to direct GitHub fallback.
  }

  // Fallback directly to GitHub from the visitor's browser when Cloudflare egress hits rate limits.
  try {
    const res = await fetchWithTimeout(GITHUB_ISSUES_FALLBACK_URL, 6000, {
      headers: {
        accept: "application/vnd.github+json",
        "x-github-api-version": "2022-11-28",
      },
    });
    if (!res.ok) return null;
    const parsed = parseClosedIssues(await res.json());
    if (parsed.length > 0) {
      writeCachedIssues(parsed);
      return parsed;
    }
  } catch {
    // Both API and direct GitHub unavailable.
  }

  return null;
}

const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto", style: "narrow" });

function ago(iso: string) {
  const minutes = Math.round((Date.parse(iso) - Date.now()) / 60_000);
  if (minutes > -60) return relative.format(Math.min(minutes, -1), "minute");
  const hours = Math.round(minutes / 60);
  if (hours > -24) return relative.format(hours, "hour");
  return relative.format(Math.round(hours / 24), "day");
}

export function OpenSource() {
  let section!: HTMLElement;
  const cached = readCachedIssues();
  const [shouldFetch, setShouldFetch] = createSignal(Boolean(cached));
  const [issues] = createResource(shouldFetch, fetchIssues, cached ? { initialValue: cached } : undefined);

  onMount(() => {
    if (shouldFetch()) return;
    let triggered = false;
    const trigger = () => {
      if (triggered) return;
      triggered = true;
      setShouldFetch(true);
      io.disconnect();
    };

    const io = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) trigger();
      },
      { rootMargin: "1200px 0px" },
    );
    io.observe(section);

    // Ensure issues always load even if IntersectionObserver hasn't fired yet.
    const ric = (window as { requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number })
      .requestIdleCallback;
    const cancelRic = (window as { cancelIdleCallback?: (id: number) => void }).cancelIdleCallback;
    let idleId: number | undefined;
    let timerId: ReturnType<typeof setTimeout> | undefined;
    if (typeof ric === "function") {
      idleId = ric(trigger, { timeout: 1200 });
    } else {
      timerId = setTimeout(trigger, 1200);
    }

    onCleanup(() => {
      io.disconnect();
      if (idleId !== undefined && typeof cancelRic === "function") cancelRic(idleId);
      if (timerId !== undefined) clearTimeout(timerId);
    });
  });

  return (
    <section ref={section} id="open-source" class="mt-[var(--space-section)] scroll-mt-24 px-2 sm:px-3">
      <div class="on-night relative mx-auto min-h-[600px] max-w-[1600px] overflow-hidden rounded-[6px]">
        <OpticalRibbon variant="ribbon" tone="night" calm={[0.25, 0.5, 0.32]} class="absolute inset-0" />

        <div class="relative mx-auto grid max-w-[1200px] grid-cols-1 items-center gap-x-6 gap-y-12 px-6 py-16 sm:px-8 lg:grid-cols-12 lg:gap-x-8 lg:py-24">
          <div ref={reveal} class="reveal relative lg:col-span-5">
            <h2 class="text-headline text-head">Open source</h2>
            <p class="text-lede mt-5 max-w-[34rem] text-ink-2">
              Polarity is free and MIT-licensed. The code is on GitHub, and so is the list of bugs. You can donate if you
              want to, but it doesn’t unlock anything.
            </p>
            <div class="mt-8 flex flex-wrap items-center gap-x-6 gap-y-3">
              <GitHubButton label="Source on GitHub" />
              <a href={`${REPO_URL}/issues`} class="text-base font-medium underline-offset-4 hover:underline">
                Bugs and requests
              </a>
            </div>
          </div>

          <div class="min-h-[420px] rounded-[6px] border border-hair bg-[#0A0A18] lg:col-span-6 lg:col-start-7">
            <h3 class="text-mono px-6 pt-5 pb-3 text-ink-2">Recently fixed</h3>

            <Switch>
              <Match when={issues()?.length}>
                <ol class="pb-2">
                  <For each={issues()!}>
                    {(issue) => (
                      <li class="border-t border-hair">
                        <a href={issue.url} class="flex gap-3 px-6 py-3.5 transition-colors duration-150 hover:bg-white/5">
                          <CircleCheckIcon class="mt-0.5 size-4 shrink-0 text-ice" stroke-width={2} />
                          <span class="min-w-0 flex-1">
                            <span class="block truncate text-[0.9375rem] font-medium">{issue.title}</span>
                            <span class="text-mono mt-1 block truncate text-ink-2 tabular-nums">
                              {[`#${issue.number}`, ...issue.labels.slice(0, 3), `closed ${ago(issue.closedAt)}`].join(" · ")}
                            </span>
                          </span>
                        </a>
                      </li>
                    )}
                  </For>
                </ol>
              </Match>
              <Match when={!shouldFetch() || issues.loading}>
                <div class="px-6 pb-6" aria-hidden="true">
                  <div class="h-[68px] border-t border-hair" />
                  <div class="h-[68px] border-t border-hair" />
                  <div class="h-[68px] border-t border-hair" />
                </div>
              </Match>
              <Match when={true}>
                <div class="flex min-h-[340px] flex-col items-start justify-center border-t border-hair px-6 py-8">
                  <p class="text-small text-ink-2">The list couldn’t be loaded right now.</p>
                  <a
                    href={`${REPO_URL}/issues?q=is%3Aissue+is%3Aclosed`}
                    class="mt-4 inline-flex items-center gap-1.5 text-[0.9375rem] font-medium underline-offset-4 hover:underline"
                  >
                    See it on GitHub
                    <ArrowUpRightIcon class="size-4" stroke-width={2} />
                  </a>
                </div>
              </Match>
            </Switch>
          </div>
        </div>
      </div>
    </section>
  );
}
