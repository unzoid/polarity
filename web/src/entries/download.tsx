import { render } from "solid-js/web";
import { For, Match, Show, Switch } from "solid-js";
import "../styles.css";
import { PlatformGlyph } from "../components/Download";
import { Pixels } from "../components/Pixels";
import { ChevronRightIcon } from "../components/Icons";
import { Layout } from "../components/Layout";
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

const Tag = (props: { children: string }) => (
  <span class="text-note rounded-full bg-control px-2.5 py-1 whitespace-nowrap text-ink">{props.children}</span>
);

const More = (props: { href: string; children: string }) => (
  <a href={props.href} class="inline-flex items-center gap-0.5 py-1.5 pointer-coarse:py-2.5 text-accent underline-offset-4 hover:underline">
    {props.children}
    <ChevronRightIcon class="size-4" stroke-width={2.2} />
  </a>
);

function PlatformCard(props: { p: Platform; isPreview?: boolean }) {
  const isCurrent = () => props.p === platform;
  const installers = () => release()?.platforms[props.p] ?? [];
  const isMissing = () => !!release() && installers().length === 0;

  return (
    <li class="flex flex-col rounded-card bg-canvas p-7 lg:p-8">
      <div class="flex h-7 items-center justify-between">
        <PlatformGlyph platform={props.p} class="size-7 text-ink" />
        <Show when={isMissing()} fallback={<Show when={isCurrent()} fallback={props.isPreview && <Tag>Preview</Tag>}><Tag>Your device</Tag></Show>}>
          <Tag>Not in this release</Tag>
        </Show>
      </div>
      <h2 class="text-title mt-5">{PLATFORM_NAMES[props.p]}</h2>
      <p class="mt-1.5 text-ink-2">{REQUIREMENTS[props.p]}</p>

      <div class="mt-auto pt-8">
        <Switch>
          <Match when={release.loading && !release()}>
            <p class="flex min-h-11 items-center text-ink-2">Looking for the latest release…</p>
          </Match>
          <Match when={release() === null}>
            <More href={RELEASES_PAGE}>GitHub releases</More>
          </Match>
          <Match when={isMissing()}>
            <More href={RELEASES_PAGE}>Releases</More>
          </Match>
          <Match when={installers().length > 0}>
            <div class="flex flex-wrap items-center gap-x-5 gap-y-2">
              <For each={installers()}>
                {(item, i) => {
                  const name = `${item.label}, ${formatSize(item.size)}`;
                  return (
                    <Show
                      when={i() === 0}
                      fallback={
                        <a href={item.url} title={name} aria-label={name} class="reach py-2 text-accent underline-offset-4 hover:underline">
                          {item.label}
                        </a>
                      }
                    >
                      <a
                        href={item.url}
                        title={name}
                        aria-label={name}
                        class={`press inline-flex h-11 items-center rounded-full px-5 whitespace-nowrap ${
                          isCurrent() ? "bg-button text-on-button hover:bg-button-hover" : "bg-control text-ink hover:bg-control-hover"
                        }`}
                      >
                        {item.label}
                      </a>
                    </Show>
                  );
                }}
              </For>
              <Show when={GUIDE_ANCHORS[props.p]}>{(href) => <More href={href()}>Guide</More>}</Show>
            </div>
            <p class="text-note mt-3 text-ink-2 tabular-nums">{formatSize(installers()[0].size)}</p>
          </Match>
        </Switch>
      </div>
    </li>
  );
}

function Download() {
  let words!: HTMLElement;
  const Desktop = () => (
    <ul class="grid gap-5 md:grid-cols-3">
      <For each={DESKTOP_PLATFORMS}>{(p) => <PlatformCard p={p} />}</For>
    </ul>
  );
  const Mobile = () => (
    <ul class="grid gap-5 md:grid-cols-2">
      <For each={MOBILE_PLATFORMS}>{(p) => <PlatformCard p={p} isPreview />}</For>
    </ul>
  );

  return (
    <Layout>
      <section class="page relative isolate overflow-clip bg-canvas-2 pt-32 pb-[var(--space-section)] lg:pt-44">
        <Pixels shape="ball" at={[0.5, 0.48]} fade={[140, 240]} class="behind-title max-sm:hidden" words={() => words} />
        <header ref={words} class="enter mx-auto w-fit text-center">
          <h1 class="text-hero">Download Polarity</h1>
          <p class="text-lede mt-5">Free and open source. The desktop apps update themselves.</p>
          <p class="text-caption mt-4 min-h-5 text-ink-2 tabular-nums">
            <Show when={release()?.version}>
              {(version) => (
                <a href={release()!.notes} class="underline-offset-4 hover:underline">
                  Version {version()}
                  {released() && ` · ${released()}`}
                </a>
              )}
            </Show>
          </p>
        </header>
        <div class="enter mt-14 space-y-5 lg:mt-20 [animation-delay:120ms]">
          <Show
            when={isMobilePlatform(platform)}
            fallback={
              <>
                <Desktop />
                <Mobile />
              </>
            }
          >
            <Mobile />
            <Desktop />
          </Show>
        </div>
      </section>

      <section id="before-you-install" class="section page">
        <h2 ref={reveal} class="reveal text-section">
          Before you install
        </h2>
        <dl class="mt-10 lg:mt-14">
          <For each={NOTES}>
            {(row) => (
              <div id={row.id} class="grid gap-x-10 gap-y-1.5 border-t border-hair py-6 last:border-b sm:grid-cols-[14rem_1fr]">
                <dt class="font-semibold">{row.term}</dt>
                <dd class="max-w-[44rem] text-ink-2">{row.body}</dd>
              </div>
            )}
          </For>
        </dl>
      </section>

      <section class="section page bg-canvas-2">
        <div ref={reveal} class="reveal grid items-center gap-x-16 gap-y-10 lg:grid-cols-2">
          <div>
            <h2 class="text-section">Build from source</h2>
            <p class="text-lede mt-5">You need Rust, Bun and your platform’s build tools.</p>
            <p class="mt-5">
              <More href="https://github.com/unzoid/polarity#building-from-source">Instructions on GitHub</More>
            </p>
          </div>
          <pre class="overflow-x-auto rounded-card bg-canvas p-8 font-mono text-[0.9375rem] leading-[1.7] text-ink">
            <code>{"bun install\nbun run app"}</code>
          </pre>
        </div>
        <p class="mt-16 text-ink-2">
          Looking for an older version? <More href="https://github.com/unzoid/polarity/releases">All releases</More>
        </p>
      </section>
    </Layout>
  );
}

render(() => <Download />, document.getElementById("root")!);
