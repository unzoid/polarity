import type { JSX } from "solid-js";
import type { Shot } from "../data/shots";

/** A picture of the app. `sizes` says how wide it gets on the page. */
export function Picture(props: { of: Shot; sizes: string; class?: string; isFirst?: boolean }) {
  return (
    <img
      src={`/shots/${props.of.name}.avif`}
      srcset={props.of.isOne ? undefined : `/shots/${props.of.name}-half.avif ${props.of.width / 2}w, /shots/${props.of.name}.avif ${props.of.width}w`}
      sizes={props.of.isOne ? undefined : props.sizes}
      width={props.of.width}
      height={props.of.height}
      alt={props.of.alt}
      loading={props.isFirst ? "eager" : "lazy"}
      fetchpriority={props.isFirst ? "high" : undefined}
      decoding="async"
      class={`block h-auto w-full ${props.class ?? ""}`}
    />
  );
}

/** Pictures on top of each other, of which one shows. */
export function Pictures(props: { of: Shot[]; shown: number; sizes: string }) {
  return (
    <div class="layers layers-of-pictures isolate">
      {props.of.map((shot, i) => (
        <div data-on={props.shown === i ? "" : undefined} aria-hidden={props.shown !== i}>
          <Picture of={shot} sizes={props.sizes} />
        </div>
      ))}
    </div>
  );
}

interface Device {
  class?: string;
  /** Is as large as the screen. */
  children: JSX.Element;
}

export function IPad(props: Device & { isTall?: boolean }) {
  return (
    <div class={`ipad ${props.class ?? ""}`} data-tall={props.isTall ? "" : undefined}>
      <div class="ipad-screen">{props.children}</div>
    </div>
  );
}

export function MacBook(props: Device) {
  return (
    <div class={`mac ${props.class ?? ""}`}>
      <div class="mac-screen">{props.children}</div>
    </div>
  );
}

export function Television(props: Device) {
  return (
    <div class={`tv ${props.class ?? ""}`}>
      <div class="tv-screen">{props.children}</div>
    </div>
  );
}
