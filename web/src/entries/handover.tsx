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
      <section class="px-6 pt-36 text-center sm:pt-44">
        <h1 class="enter text-display" style={{ "--rise": "16px", "--dur": "800ms" }}>
          {props.link ? props.title : "This link isn't complete"}
        </h1>
        <p class="enter text-lede mx-auto mt-5 max-w-[32rem] text-mute" style={{ "--rise": "10px", "--delay": "100ms" }}>
          {props.link ? props.lede : "Ask whoever shared it for a new one, or get Polarity below."}
        </p>
        <div class="enter mx-auto mt-10 flex max-w-[32rem] flex-col items-center gap-4" style={{ "--rise": "10px", "--delay": "200ms" }}>
          <Show when={props.link}>
            <button
              type="button"
              onClick={open}
              class="press flex h-11 items-center justify-center rounded-full bg-accent px-6 font-medium text-accent-ink hover:bg-accent-hover"
            >
              Open in Polarity
            </button>
          </Show>
          <Show when={missed()}>
            <p class="text-[0.9375rem] text-mute">
              Don't have Polarity yet?{" "}
              <a href="/download/" class="text-icon hover:underline">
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
