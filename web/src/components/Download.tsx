import { Match, Show, Switch } from "solid-js";
import {
  ArrowDownToLine,
  CommandIcon,
  SmartphoneIcon,
  TabletPhoneIcon,
  TerminalIcon,
  WindowsGlyph,
} from "./Icons";
import { REPO_URL } from "./GitHub";
import {
  DOWNLOAD_PAGE,
  platform,
  platformCtaName,
  primaryInstaller,
  release,
  type Platform,
} from "../lib/release";

export { WindowsGlyph };

export function PlatformGlyph(props: { platform: Platform; class?: string }) {
  return (
    <Switch>
      <Match when={props.platform === "windows"}>
        <WindowsGlyph class={props.class} />
      </Match>
      <Match when={props.platform === "macos"}>
        <CommandIcon class={props.class} stroke-width={1.75} />
      </Match>
      <Match when={props.platform === "linux"}>
        <TerminalIcon class={props.class} stroke-width={1.75} />
      </Match>
      <Match when={props.platform === "ios"}>
        <TabletPhoneIcon class={props.class} />
      </Match>
      <Match when={props.platform === "android"}>
        <SmartphoneIcon class={props.class} stroke-width={1.75} />
      </Match>
    </Switch>
  );
}

/**
 * Large buttons recognize the visitor's desktop or mobile platform immediately and
 * upgrade to the direct installer URL as soon as release metadata loads.
 * The compact navbar button (`size="sm"`) links directly to `/download/` so non-download
 * pages (`/roadmap/`, `/watch/`, `/party/`) never trigger an unnecessary `/api/release` fetch.
 */
export function DownloadButton(props: { size?: "sm" | "lg"; class?: string }) {
  if (props.size === "sm") {
    return (
      <a
        href={DOWNLOAD_PAGE}
        class={`press inline-flex h-8 items-center justify-center gap-1.5 rounded-full bg-ink px-3.5 text-sm font-medium whitespace-nowrap text-on-ink select-none hover:opacity-90 ${props.class ?? ""}`}
      >
        <ArrowDownToLine class="size-3.5" stroke-width={2.1} />
        Download
      </a>
    );
  }

  const installer = primaryInstaller;
  const label = () => (platform ? `Download for ${platformCtaName(platform)}` : "Download Polarity");

  return (
    <a
      href={installer()?.url ?? DOWNLOAD_PAGE}
      class={`press inline-flex h-12 items-center justify-center gap-2 rounded-full bg-ink px-6 text-base font-medium whitespace-nowrap text-on-ink select-none hover:opacity-90 ${props.class ?? ""}`}
    >
      <Show
        when={platform}
        fallback={<ArrowDownToLine class="size-4" stroke-width={2.1} />}
      >
        {(detected) => (
          <PlatformGlyph
            platform={detected()}
            class={detected() === "ios" ? "size-[18px]" : "size-4"}
          />
        )}
      </Show>
      {label()}
    </a>
  );
}

/** "Free and open source (MIT) [· Version 0.19.0] · Other platforms" under a download button. */
export function ReleaseNote(props: { class?: string; showVersion?: boolean }) {
  const showVersion = () => props.showVersion ?? true;
  const linkClass =
    "text-ink-2 underline decoration-[color-mix(in_srgb,var(--ink)_28%,transparent)] underline-offset-[3px] transition-colors duration-160 hover:text-ink hover:decoration-current";
  return (
    <p class={`text-sm text-ink-2 ${props.class ?? ""}`}>
      Free and open source (
      <a href={`${REPO_URL}/blob/master/LICENSE`} class={linkClass}>
        MIT
      </a>
      )
      <Show when={showVersion() && release()?.version}>
        {(version) => (
          <>
            <span aria-hidden="true" class="mx-1.5 text-ink-3">
              ·
            </span>
            <a href={release()!.notes} class={linkClass}>
              Version {version()}
            </a>
          </>
        )}
      </Show>
      <span aria-hidden="true" class="mx-1.5 text-ink-3">
        ·
      </span>
      <a href={DOWNLOAD_PAGE} class={linkClass}>
        Other platforms
      </a>
    </p>
  );
}
