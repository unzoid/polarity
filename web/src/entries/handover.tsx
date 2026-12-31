import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { Layout } from "../components/Layout";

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
      <section class="page grid min-h-[min(48rem,calc(100svh-7rem))] place-items-center bg-canvas-2 pt-28 pb-16">
        <div class="enter max-w-[38rem] text-center">
          <img src="/icon.png" width="256" height="256" alt="" class="mx-auto size-20" />
          <h1 class="text-section mt-6">{props.link ? props.title : "This link isn’t complete"}</h1>
          <p class="text-lede mt-5">{props.link ? props.lede : "Ask whoever shared it for a new one, or get Polarity below."}</p>
          <Show when={props.link}>
            <button type="button" onClick={open} class="press mt-9 h-11 rounded-full bg-button px-6 text-on-button hover:bg-button-hover">
              Open in Polarity
            </button>
          </Show>
          <Show when={missed()}>
            <p class="mt-6 text-ink-2">
              Don’t have Polarity yet?{" "}
              <a href="/download/" class="text-accent underline-offset-4 hover:underline">
                Download it
              </a>
              <Show when={props.link}>{`, then ${props.afterInstall}`}</Show>.
            </p>
          </Show>
        </div>
      </section>
    </Layout>
  );
}
