import { createResource, createSignal, For, Match, onCleanup, onMount, Switch } from "solid-js";
import { parseClosedIssues, type ClosedIssue } from "../../../server/app";
import { Pixels } from "../Pixels";
import { GitHubMark, REPO_URL } from "../GitHub";
import { Heading } from "../Heading";
import { ChevronRightIcon } from "../Icons";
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
    <section ref={section} id="open-source" class="section page bg-canvas-2">
      <div class="grid gap-x-16 gap-y-14 lg:grid-cols-2 lg:items-center">
        <div ref={reveal} class="reveal">
          <Heading title="Open source">
            Polarity is MIT-licensed, and the code and the list of bugs are on GitHub. Donations are welcome and don’t unlock
            anything.
          </Heading>
          <div class="mt-8 flex flex-wrap items-center gap-x-7 gap-y-3">
            <a href={REPO_URL} class="press inline-flex h-11 items-center gap-2 rounded-full bg-ink px-5 whitespace-nowrap text-canvas hover:opacity-85">
              <GitHubMark class="size-[1.125rem]" />
              Source on GitHub
            </a>
            <a href={`${REPO_URL}/issues`} class="inline-flex min-h-11 items-center gap-0.5 text-accent underline-offset-4 hover:underline">
              Bugs and requests
              <ChevronRightIcon class="size-4" stroke-width={2.2} />
            </a>
          </div>
        </div>

        <div class="relative isolate overflow-hidden rounded-card bg-canvas p-5 sm:p-10">
          <Pixels shape="folds" />
          <div class="floats min-h-[26rem] overflow-hidden rounded-[1.125rem] bg-canvas">
            <h3 class="text-title px-7 pt-7 pb-5">Recently fixed</h3>
            <Switch>
              <Match when={issues()?.length}>
                <ol class="pb-3">
                  <For each={issues()!}>
                    {(issue) => (
                      <li>
                        <a href={issue.url} class="block border-t border-hair px-7 py-4 transition-colors duration-160 hover:bg-control">
                          <span class="block truncate font-semibold">{issue.title}</span>
                          <span class="text-caption mt-0.5 block truncate text-ink-2 tabular-nums">
                            {[`#${issue.number}`, ...issue.labels.slice(0, 3), `closed ${ago(issue.closedAt)}`].join(" · ")}
                          </span>
                        </a>
                      </li>
                    )}
                  </For>
                </ol>
              </Match>
              <Match when={!shouldFetch() || issues.loading}>
                <div class="border-t border-hair" aria-hidden="true" />
              </Match>
              <Match when={true}>
                <div class="border-t border-hair px-7 py-6">
                  <p class="text-ink-2">The list couldn’t be loaded right now.</p>
                  <a
                    href={`${REPO_URL}/issues?q=is%3Aissue+is%3Aclosed`}
                    class="mt-3 inline-flex items-center gap-0.5 text-accent underline-offset-4 hover:underline"
                  >
                    See it on GitHub
                    <ChevronRightIcon class="size-4" stroke-width={2.2} />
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
