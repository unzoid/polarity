import { Match, Show, Switch } from "solid-js";
import {
  CommandIcon,
  SmartphoneIcon,
  TabletPhoneIcon,
  TerminalIcon,
  WindowsGlyph,
} from "./Icons";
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

/** Knows the system of the visitor, and links to its installer as soon as the release is known. */
export function DownloadButton(props: { class?: string; isInBar?: boolean }) {
  const installer = primaryInstaller;
  const place = () => (platform ? ` for ${platformCtaName(platform)}` : props.isInBar ? "" : " Polarity");

  return (
    <a
      href={installer()?.url ?? DOWNLOAD_PAGE}
      class={`press inline-flex items-center justify-center whitespace-nowrap bg-button text-on-button select-none hover:bg-button-hover ${
        props.isInBar ? "bar-button reach gap-1.5 px-3" : "h-11 gap-2 rounded-full px-5"
      } ${props.class ?? ""}`}
    >
      <Show when={platform}>{(known) => <PlatformGlyph platform={known()} class={props.isInBar ? "size-3.5" : "size-4"} />}</Show>
      <span>
        Download
        <span class={props.isInBar ? "max-sm:sr-only" : undefined}>{place()}</span>
      </span>
    </a>
  );
}

/** Under a download button: "Version 0.19.0 · Other platforms". */
export function ReleaseNote(props: { class?: string }) {
  const link = "underline-offset-4 hover:underline";
  return (
    <p class={`text-caption text-ink-2 ${props.class ?? ""}`}>
      <Show when={release()?.version}>
        {(version) => (
          <>
            <a href={release()!.notes} class={link}>
              Version {version()}
            </a>
            <span aria-hidden="true"> · </span>
          </>
        )}
      </Show>
      <a href={DOWNLOAD_PAGE} class={link}>
        Other platforms
      </a>
    </p>
  );
}
