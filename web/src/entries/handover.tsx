import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { Layout } from "../components/Layout";
import { Rays } from "../components/Rays";
import { Sky } from "../components/Sky";

type EarlyHandoverState = {
  link: string;
  hidden: boolean;
  blurred: boolean;
  startedAt: number;
  cleanup: () => void;
};

declare global {
  interface Window {
    __polarityHandover?: EarlyHandoverState;
  }
}

/**
 * The /watch and /party pages (#153, #208): the buttons on someone's Discord profile and the browser
 * extension land here. An inline script in `<head>` opens the `polarity://` link synchronously before
 * JS/CSS finish loading; if Polarity doesn't take over within a moment (not installed, or the browser
 * asks first), this page offers the download and a button to try again. Nothing is fetched and nothing
 * is sent anywhere.
 */
export function Handover(props: { title: string; lede: string; link: string | null; afterInstall: string }) {
  let card!: HTMLDivElement;
  // How long Polarity has to take over before the page offers the download.
  const WAIT_MS = 1500;
  const [missed, setMissed] = createSignal(false);
  const open = () => {
    if (props.link) window.location.href = props.link;
  };
  onMount(() => {
    if (!props.link) return setMissed(true);

    const early = window.__polarityHandover;
    const sameEarly = early && early.link === props.link ? early : null;
    early?.cleanup();
    let hidden = sameEarly?.hidden ?? false;
    let blurred = sameEarly?.blurred ?? false;
    let timedOut = false;

    const away = () => {
      if (document.visibilityState === "hidden") hidden = true;
    };
    const blur = () => {
      blurred = true;
    };
    const focus = () => {
      blurred = false;
      if (timedOut && !hidden) setMissed(true);
    };
    document.addEventListener("visibilitychange", away);
    window.addEventListener("blur", blur);
    window.addEventListener("focus", focus);

    // Only trigger open() here if the synchronous inline script did not already launch it.
    let remaining = WAIT_MS;
    if (sameEarly) {
      remaining = Math.max(0, WAIT_MS - (Date.now() - sameEarly.startedAt));
    } else {
      open();
    }

    const t = window.setTimeout(() => {
      timedOut = true;
      if (!hidden && !blurred) setMissed(true);
    }, remaining);

    onCleanup(() => {
      window.clearTimeout(t);
      document.removeEventListener("visibilitychange", away);
      window.removeEventListener("blur", blur);
      window.removeEventListener("focus", focus);
      early?.cleanup();
    });
  });
  return (
    <Layout minimal>
      <section class="px-2 pt-2 sm:px-3 sm:pt-3">
        <div class="on-blue relative mx-auto grid min-h-[min(720px,calc(100svh-120px))] max-w-[1600px] place-items-center overflow-hidden rounded-[6px] pt-[84px] pb-12">
          <Sky tone="blue" x={0.5} y={0.3} zoom={0.9} soft={0.8} detail={0.6} light={0.3} words={() => card} />
          <Rays hole={() => card} class="absolute inset-x-0 top-[68px] h-[calc(100%-68px)] text-ice" />
          <div ref={card} class="relative max-w-[34rem] px-6 py-8 text-center sm:px-10 sm:py-10">
        <h1 class="enter text-headline text-head" style={{ "--rise": "12px", "--dur": "700ms" }}>
          {props.link ? props.title : "This link isn’t complete"}
        </h1>
        <p
          class="enter text-lede mx-auto mt-4 text-ink-2"
          style={{ "--rise": "12px", "--delay": "80ms", "--dur": "700ms" }}
        >
          {props.link ? props.lede : "Ask whoever shared it for a new one, or get Polarity below."}
        </p>
        <div
          class="enter mx-auto mt-8 flex flex-col items-center gap-4"
          style={{ "--rise": "12px", "--delay": "140ms", "--dur": "700ms" }}
        >
          <Show when={props.link}>
            <button
              type="button"
              onClick={open}
              class="press flex h-12 items-center justify-center rounded-[4px] bg-button px-6 text-base font-medium text-on-button hover:opacity-90"
            >
              Open in Polarity
            </button>
          </Show>
          <Show when={missed()}>
            <p class="text-small text-ink-2">
              Don’t have Polarity yet?{" "}
              <a href="/download/" class="underline underline-offset-4">
                Download it
              </a>
              <Show when={props.link}>{`, then ${props.afterInstall}`}</Show>.
            </p>
          </Show>
        </div>
          </div>
        </div>
      </section>
    </Layout>
  );
}
