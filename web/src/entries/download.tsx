import { render } from "solid-js/web";
import { For, Match, Show, Switch } from "solid-js";
import "../styles.css";
import { PlatformGlyph } from "../components/Download";
import { ArrowDownIcon, ArrowUpRightIcon } from "../components/Icons";
import { Layout } from "../components/Layout";
import { Rays } from "../components/Rays";
import { Sky } from "../components/Sky";
import { reveal } from "../lib/reveal";
import {
  formatSize,
  isMobilePlatform,
  platform,
  PLATFORM_NAMES,
  release,
  released,
  RELEASES_PAGE,
  type Platform,
} from "../lib/release";

const REQUIREMENTS: Record<Platform, string> = {
  macos: "macOS 26 or later, on Apple Silicon",
  windows: "Windows 10 or later, 64-bit",
  linux: "64-bit, with glibc 2.35 or newer (Ubuntu 22.04 has it)",
  ios: "An unsigned preview. You sign it yourself to install it.",
  android: "A preview for 64-bit phones. It doesn’t update itself yet.",
};

const GUIDE_ANCHORS: Partial<Record<Platform, string>> = {
  ios: "#note-ios",
  android: "#note-android",
};

const NOTES = [
  {
    id: "note-windows",
    term: "Windows",
    body: "The installer includes the player. It isn’t code-signed yet, so SmartScreen may warn before it runs.",
  },
  {
    id: "note-macos",
    term: "macOS",
    body: "The app isn’t notarized. If macOS won’t open it, choose Open Anyway in System Settings → Privacy & Security.",
  },
  {
    id: "note-linux",
    term: "Linux",
    body: "The .deb and .rpm install libmpv for playback. For the AppImage, install libmpv with your package manager. Polarity shows the package name if it’s missing.",
  },
  {
    id: "note-ios",
    term: "iPhone & iPad",
    body: "The iOS preview is an unsigned IPA. Sign and install it yourself, with AltStore, SideStore or Xcode for example.",
  },
  {
    id: "note-android",
    term: "Android",
    body: "The Android preview is a 64-bit debug APK. Allow installs from your browser or file manager first. It doesn’t update itself yet, so look here for newer versions.",
  },
  {
    id: "note-updates",
    term: "Updates",
    body: "On Windows, macOS and the Linux AppImage, Polarity offers to install new versions. For a .deb or .rpm, install the new package over the old one.",
  },
  {
    id: "note-releases",
    term: "Releases",
    body: "Not every release carries every platform yet. The releases page lists what each one has.",
  },
];

const DESKTOP_PLATFORMS: Platform[] = ["macos", "windows", "linux"];
const MOBILE_PLATFORMS: Platform[] = ["ios", "android"];

function PlatformCard(props: { p: Platform; kind: "desktop" | "mobile" }) {
  const isCurrent = () => props.p === platform;
  const isMobile = () => props.kind === "mobile";
  const installers = () => release()?.platforms[props.p] ?? [];
  const isLoaded = () => release() !== undefined && release() !== null;
  const isMissing = () => isLoaded() && installers().length === 0;
  const guideHref = () => GUIDE_ANCHORS[props.p];

  return (
    <li
      class={`flex flex-col rounded-[6px] border bg-surface p-6 sm:p-7 md:p-8 ${isCurrent() ? "border-accent" : "border-hair"} ${
        isMobile() ? "min-h-[176px]" : "min-h-[220px]"
      }`}
    >
        <div class="flex flex-wrap items-center gap-x-2 gap-y-1.5">
          <PlatformGlyph platform={props.p} class={`size-5 shrink-0 ${isMissing() ? "text-ink-3" : "text-head"}`} />
          <h2 class="text-title font-semibold text-ink">{PLATFORM_NAMES[props.p]}</h2>
          <Show when={isCurrent()}>
            <span class="inline-flex h-5 items-center rounded-[3px] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap bg-accent-soft text-accent">
              Your device
            </span>
          </Show>
          <Show when={isMissing()}>
            <span class="inline-flex h-5 items-center rounded-[3px] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap bg-surface-2 text-ink-2">
              Not in this release
            </span>
          </Show>
          <Show when={isMobile() && !isMissing()}>
            <span class="inline-flex h-5 items-center rounded-[3px] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap bg-surface-2 text-ink-2">
              Preview
            </span>
          </Show>
        </div>

        <p class="text-small mt-1.5 text-ink-3">{REQUIREMENTS[props.p]}</p>

        <div class="flex-1" />

        <div class="pt-7">
          <Switch>
            <Match when={release.loading && !release()}>
              <p class="text-[0.875rem] text-ink-3">Checking latest release…</p>
            </Match>
            <Match when={release() === null}>
              <a
                href={RELEASES_PAGE}
                class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-ink underline-offset-4 hover:underline"
              >
                <span>GitHub releases</span>
                <ArrowUpRightIcon
                  class="size-3.5 text-ink-2 transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-x-[2px] group-hover:-translate-y-[2px] motion-reduce:transform-none"
                  stroke-width={2}
                />
              </a>
            </Match>
            <Match when={isMissing()}>
              <a
                href={RELEASES_PAGE}
                class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-ink-2 underline-offset-4 hover:text-ink hover:underline"
              >
                <span>Releases</span>
                <ArrowUpRightIcon
                  class="size-3.5 transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-x-[2px] group-hover:-translate-y-[2px] motion-reduce:transform-none"
                  stroke-width={2}
                />
              </a>
            </Match>
            <Match when={installers().length > 0}>
              <div class="flex flex-wrap items-center gap-x-5 gap-y-2">
                <For each={installers()}>
                  {(item, i) => (
                    <a
                      href={item.url}
                      title={`${item.label}, ${formatSize(item.size)}`}
                      aria-label={`${item.label}, ${formatSize(item.size)}`}
                      class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-ink underline-offset-4 hover:underline"
                    >
                      <span>{item.label}</span>
                      <ArrowDownIcon
                        class="size-3.5 text-ink-2 transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-y-[2px] motion-reduce:transform-none"
                        stroke-width={2}
                      />
                      <Show when={i() === 0}>
                        <span class="text-mono ml-0.5 text-ink-3 tabular-nums">{formatSize(item.size)}</span>
                      </Show>
                    </a>
                  )}
                </For>
                <Show when={guideHref()}>
                  {(href) => (
                    <a
                      href={href()}
                      class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-ink-2 underline-offset-4 hover:text-ink hover:underline"
                    >
                      <span>Guide</span>
                      <ArrowUpRightIcon
                        class="size-3.5 transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-x-[2px] group-hover:-translate-y-[2px] motion-reduce:transform-none"
                        stroke-width={2}
                      />
                    </a>
                  )}
                </Show>
              </div>
            </Match>
          </Switch>
        </div>
    </li>
  );
}

function Download() {
  let textBlock!: HTMLDivElement;
  const mobileFirst = isMobilePlatform(platform);

  const DesktopRow = () => (
    <ul class="grid gap-2 md:grid-cols-3">
      <For each={DESKTOP_PLATFORMS}>{(p) => <PlatformCard p={p} kind="desktop" />}</For>
    </ul>
  );

  const MobileRow = () => (
    <ul class="grid gap-2 md:grid-cols-2">
      <For each={MOBILE_PLATFORMS}>{(p) => <PlatformCard p={p} kind="mobile" />}</For>
    </ul>
  );

  return (
    <Layout>
      <section class="px-2 pt-2 sm:px-3 sm:pt-3">
        <div class="on-blue relative mx-auto h-[400px] max-w-[1600px] overflow-hidden rounded-[6px] sm:h-[460px]">
          <Sky tone="blue" x={0.4} y={0.3} zoom={0.8} soft={0.8} detail={0.6} light={0.4} words={() => textBlock} />
          <Rays hole={() => textBlock} class="absolute inset-x-0 top-[68px] h-[calc(100%-68px)] text-ice" />
          <div class="relative mx-auto max-w-[1200px] px-6 pt-[104px] sm:px-8 sm:pt-[136px]">
            <div ref={textBlock} class="-ml-4 w-fit max-w-[36rem] px-4 py-6 sm:-ml-8 sm:px-8">
              <h1 class="enter text-display text-head" style={{ "--rise": "12px", "--dur": "700ms" }}>
                Download Polarity
              </h1>
              <p
                class="enter text-lede mt-5 max-w-[34rem] text-ink-2"
                style={{ "--rise": "12px", "--delay": "80ms", "--dur": "700ms" }}
              >
                Free and open source. The desktop apps update themselves.
              </p>
              <p class="text-mono mt-4 min-h-4 text-ink-2 tabular-nums">
                <Show when={release()?.version}>
                  {(version) => (
                    <a
                      href={release()!.notes}
                      class="underline-offset-4 transition-colors duration-150 hover:text-ink hover:underline"
                    >
                      Version {version()}
                      {released() && ` · ${released()}`}
                    </a>
                  )}
                </Show>
              </p>
            </div>
          </div>
        </div>
      </section>

      <section
        aria-label="Platforms"
        class="enter mx-auto mt-14 max-w-[1200px] space-y-2 px-6 sm:px-8"
        style={{ "--rise": "12px", "--delay": "120ms", "--dur": "700ms" }}
      >
        <Show
          when={mobileFirst}
          fallback={
            <>
              <DesktopRow />
              <MobileRow />
            </>
          }
        >
          <MobileRow />
          <DesktopRow />
        </Show>
      </section>

      <section id="before-you-install" class="mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
        <div ref={reveal} class="reveal grid grid-cols-1 gap-x-6 gap-y-10 lg:grid-cols-12 lg:gap-x-8">
          <div class="lg:col-span-4">
            <h2 class="text-headline text-head">Before you install</h2>
          </div>

          <dl class="lg:col-span-8">
            <For each={NOTES}>
              {(row) => (
                <div
                  id={row.id}
                  class="grid scroll-mt-24 grid-cols-1 gap-x-6 gap-y-1.5 border-t border-hair py-[22px] last:border-b sm:grid-cols-[12rem_1fr]"
                >
                  <dt class="text-small font-medium text-ink">{row.term}</dt>
                  <dd class="text-small max-w-[40rem] text-ink-2">{row.body}</dd>
                </div>
              )}
            </For>
          </dl>
        </div>
      </section>

      <section class="mx-auto mt-24 max-w-[1200px] px-6 sm:px-8">
        <div ref={reveal} class="reveal grid grid-cols-1 gap-x-6 gap-y-6 lg:grid-cols-12 lg:gap-x-8">
          <div class="lg:col-span-4">
            <h2 class="text-title text-ink">Build from source</h2>
          </div>

          <div class="lg:col-span-8">
            <p class="max-w-[38rem] text-ink-2">
              You’ll need Rust and Bun, plus your platform’s build tools.
            </p>
            <pre class="mt-5 overflow-x-auto rounded-[6px] bg-[var(--canvas-2)] px-6 py-5 font-mono text-[13px] leading-[1.6] text-ink">
              <code>{"bun install\nbun run app"}</code>
            </pre>
            <a
              href="https://github.com/unzoid/polarity#building-from-source"
              class="text-small mt-4 inline-block font-medium text-accent underline-offset-4 hover:underline"
            >
              Building from source
            </a>
          </div>
        </div>
      </section>

      <p class="text-small mx-auto mt-16 max-w-[1200px] px-6 text-center text-ink-3 sm:px-8">
        Looking for an older version?{" "}
        <a
          href="https://github.com/unzoid/polarity/releases"
          class="text-ink-2 underline-offset-4 transition-colors duration-150 hover:text-ink hover:underline"
        >
          All releases
        </a>
      </p>
    </Layout>
  );
}

render(() => <Download />, document.getElementById("root")!);
