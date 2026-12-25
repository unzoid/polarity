import { render } from "solid-js/web";
import { For, Match, Show, Switch } from "solid-js";
import "../styles.css";
import { HorizonField } from "../components/HorizonField";
import { PlatformGlyph } from "../components/Download";
import { ArrowDownIcon, ArrowUpRightIcon } from "../components/Icons";
import { Layout } from "../components/Layout";
import { Smooth } from "../components/Smooth";
import { reveal } from "../lib/reveal";
import {
  formatSize,
  isMobilePlatform,
  platform,
  PLATFORM_NAMES,
  release,
  RELEASES_PAGE,
  type Platform,
} from "../lib/release";

const REQUIREMENTS: Record<Platform, string> = {
  macos: "Requires macOS 11 or later on Apple Silicon",
  windows: "Requires Windows 10 or later, 64-bit",
  linux: "64-bit, glibc 2.35+ (Ubuntu 22.04+)",
  ios: "Preview. Unsigned: you sign it yourself to install it.",
  android: "Preview for 64-bit phones. It doesn’t update itself yet.",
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
    body: "The iOS preview ships as an unsigned IPA. Sign and install it with your own signing tool (such as AltStore, SideStore or Xcode).",
  },
  {
    id: "note-android",
    term: "Android",
    body: "The Android preview is a 64-bit debug APK. Allow installs from your browser or file manager, and check back here for newer versions since it doesn’t update itself yet.",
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
    <li class="rounded-[20px] shadow-[var(--shadow-card)]">
      <Smooth
        radius={20}
        edge={isCurrent() ? "color-mix(in srgb, var(--accent) 35%, transparent)" : "var(--hair)"}
        class={`flex h-full flex-col bg-[var(--surface)] p-6 sm:p-7 md:p-8 ${
          isMobile() ? "min-h-[176px]" : "min-h-[244px]"
        }`}
      >
        <Show when={!isMobile()}>
          <img
            src="/brand/app-icon-192.webp"
            srcset="/brand/app-icon-192.webp 1x, /brand/app-icon-384.webp 2x"
            alt=""
            width="40"
            height="40"
            decoding="async"
            class={`size-10 rounded-[10px] select-none transition-opacity duration-200 ${
              isMissing() ? "opacity-35 grayscale" : ""
            }`}
          />
        </Show>

        <div class={`${isMobile() ? "" : "mt-5"} flex flex-wrap items-center gap-x-2 gap-y-1.5`}>
          <PlatformGlyph platform={props.p} class="size-5 shrink-0 text-[var(--ink)]" />
          <h2 class="text-title font-semibold text-[var(--ink)]">{PLATFORM_NAMES[props.p]}</h2>
          <Show when={isCurrent()}>
            <span class="inline-flex h-5 items-center rounded-full bg-[var(--accent-soft)] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap text-[var(--accent)]">
              Your device
            </span>
          </Show>
          <Show when={isMissing()}>
            <span class="inline-flex h-5 items-center rounded-full border border-[var(--hair)] bg-[var(--surface-2)] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap text-[var(--ink-2)]">
              Not in this release
            </span>
          </Show>
          <Show when={isMobile() && !isMissing()}>
            <span class="inline-flex h-5 items-center rounded-full border border-[var(--hair)] bg-[var(--surface-2)] px-2 text-[11px] font-medium tracking-[0.01em] whitespace-nowrap text-[var(--ink-2)]">
              Preview
            </span>
          </Show>
        </div>

        <p class="text-small mt-1.5 text-[var(--ink-3)]">{REQUIREMENTS[props.p]}</p>

        <div class="flex-1" />

        <div class="pt-7">
          <Switch>
            <Match when={release.loading && !release()}>
              <p class="text-[0.875rem] text-[var(--ink-3)]">Checking latest release…</p>
            </Match>
            <Match when={release() === null}>
              <a
                href={RELEASES_PAGE}
                class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-[var(--ink)] underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
              >
                <span>GitHub releases</span>
                <ArrowUpRightIcon
                  class="size-3.5 text-[var(--ink-2)] transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-x-[2px] group-hover:-translate-y-[2px] motion-reduce:transform-none"
                  stroke-width={2}
                />
              </a>
            </Match>
            <Match when={isMissing()}>
              <a
                href={RELEASES_PAGE}
                class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-[var(--ink-2)] underline-offset-4 hover:text-[var(--ink)] hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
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
                      class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-[var(--ink)] underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
                    >
                      <span>{item.label}</span>
                      <ArrowDownIcon
                        class="size-3.5 text-[var(--ink-2)] transition-transform duration-150 ease-[var(--ease-out-strong)] group-hover:translate-y-[2px] motion-reduce:transform-none"
                        stroke-width={2}
                      />
                      <Show when={i() === 0}>
                        <span class="text-mono ml-0.5 text-[var(--ink-3)] tabular-nums">{formatSize(item.size)}</span>
                      </Show>
                    </a>
                  )}
                </For>
                <Show when={guideHref()}>
                  {(href) => (
                    <a
                      href={href()}
                      class="group inline-flex items-center gap-1 text-[0.9375rem] font-medium text-[var(--ink-2)] underline-offset-4 hover:text-[var(--ink)] hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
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
      </Smooth>
    </li>
  );
}

function Download() {
  let textBlock!: HTMLDivElement;
  const mobileFirst = isMobilePlatform(platform);

  const published = () => {
    const at = release()?.publishedAt;
    return at ? new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" }) : null;
  };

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
        <Smooth
          radius={28}
          class="mx-auto h-[380px] max-w-[1600px] bg-[var(--hz-ground,var(--canvas-2))] sm:h-[440px]"
        >
          <HorizonField variant="header" calm={() => (textBlock ? [textBlock] : [])} class="absolute inset-0" />
          <div class="relative mx-auto max-w-[1200px] px-6 pt-[120px] sm:px-8 sm:pt-[152px]">
            <div ref={textBlock} data-calm="" class="max-w-[36rem]">
              <h1 class="enter text-display text-[var(--ink)]" style={{ "--rise": "12px", "--dur": "700ms" }}>
                Download Polarity
              </h1>
              <p
                class="enter text-lede mt-5 max-w-[34rem] text-[var(--ink-2)]"
                style={{ "--rise": "12px", "--delay": "80ms", "--dur": "700ms" }}
              >
                Free and open source. The desktop apps update themselves.
              </p>
              <p class="text-mono mt-4 min-h-4 text-[var(--ink-2)] tabular-nums">
                <Show when={release()?.version}>
                  {(version) => (
                    <a
                      href={release()!.notes}
                      class="underline-offset-4 transition-colors duration-150 hover:text-[var(--ink)] hover:underline"
                    >
                      Version {version()}
                      {published() && ` · ${published()}`}
                    </a>
                  )}
                </Show>
              </p>
            </div>
          </div>
        </Smooth>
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

      <section id="before-you-install" class="cv-auto mx-auto mt-[var(--space-section)] max-w-[1200px] scroll-mt-24 px-6 sm:px-8">
        <div ref={reveal} class="reveal grid grid-cols-1 gap-x-6 gap-y-10 lg:grid-cols-12 lg:gap-x-8">
          <div class="lg:col-span-4">
            <h2 class="text-headline text-[var(--ink)]">Before you install</h2>
          </div>

          <dl class="lg:col-span-8">
            <For each={NOTES}>
              {(row) => (
                <div
                  id={row.id}
                  class="grid scroll-mt-24 grid-cols-1 gap-x-6 gap-y-1.5 border-t border-[var(--hair)] py-[22px] last:border-b sm:grid-cols-[12rem_1fr]"
                >
                  <dt class="text-small font-medium text-[var(--ink)]">{row.term}</dt>
                  <dd class="text-small max-w-[40rem] text-[var(--ink-2)]">{row.body}</dd>
                </div>
              )}
            </For>
          </dl>
        </div>
      </section>

      <section class="cv-auto mx-auto mt-24 max-w-[1200px] px-6 sm:px-8">
        <div ref={reveal} class="reveal grid grid-cols-1 gap-x-6 gap-y-6 lg:grid-cols-12 lg:gap-x-8">
          <div class="lg:col-span-4">
            <h2 class="text-title text-[var(--ink)]">Build from source</h2>
          </div>

          <div class="lg:col-span-8">
            <p class="max-w-[38rem] text-[var(--ink-2)]">
              You’ll need Rust and Bun, plus your platform’s build tools.
            </p>
            <pre class="mt-5 overflow-x-auto rounded-[12px] bg-[var(--canvas-2)] px-6 py-5 font-mono text-[13px] leading-[1.6] text-[var(--ink)]">
              <code>{"bun install\nbun run app"}</code>
            </pre>
            <a
              href="https://github.com/unzoid/polarity#building-from-source"
              class="text-small mt-4 inline-block font-medium text-[var(--accent)] underline-offset-4 hover:underline"
            >
              Building from source
            </a>
          </div>
        </div>
      </section>

      <p class="text-small mx-auto mt-16 max-w-[1200px] px-6 text-center text-[var(--ink-3)] sm:px-8">
        Looking for an older version?{" "}
        <a
          href="https://github.com/unzoid/polarity/releases"
          class="text-[var(--ink-2)] underline-offset-4 transition-colors duration-150 hover:text-[var(--ink)] hover:underline"
        >
          All releases
        </a>
      </p>
    </Layout>
  );
}

render(() => <Download />, document.getElementById("root")!);
