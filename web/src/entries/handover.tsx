import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { HorizonField } from "../components/HorizonField";
import { Layout } from "../components/Layout";
import { resolvedTheme } from "../lib/theme";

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
  let card!: HTMLElement;
  // How long Polarity has to take over before the page offers the download.
  const WAIT_MS = 1500;
  const [missed, setMissed] = createSignal(false);
  const [showField, setShowField] = createSignal(false);
  const open = () => {
    if (props.link) window.location.href = props.link;
  };
  onMount(() => {
    // Mount the ambient field only once idle so handover navigation is never delayed.
    if (typeof window.requestIdleCallback === "function") {
      const id = window.requestIdleCallback(() => setShowField(true));
      onCleanup(() => window.cancelIdleCallback(id));
    } else {
      const id = window.setTimeout(() => setShowField(true), 120);
      onCleanup(() => window.clearTimeout(id));
    }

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
      <Show when={showField()}>
        <div class="pointer-events-none fixed inset-0 -z-10" aria-hidden="true">
          <HorizonField variant="quiet" calm={() => (card ? [card] : [])} class="absolute inset-0" />
        </div>
      </Show>

      <section ref={card} data-calm="" class="mx-auto max-w-[32rem] px-6 pt-[128px] text-center sm:pt-[168px]">
        <img
          src="/brand/app-icon-192.webp"
          srcset="/brand/app-icon-192.webp 1x, /brand/app-icon-384.webp 2x"
          alt=""
          width="72"
          height="72"
          decoding="async"
          class="mx-auto size-[72px] rounded-[16px]"
          style={{
            filter: "none",
            "box-shadow":
              resolvedTheme() === "dark"
                ? "0 18px 36px -12px rgb(0 0 0 / 0.35)"
                : "0 18px 36px -12px rgb(20 19 24 / 0.22)",
          }}
        />
        <h1 class="enter text-headline mt-7 text-[var(--ink)]" style={{ "--rise": "12px", "--dur": "700ms" }}>
          {props.link ? props.title : "This link isn't complete"}
        </h1>
        <p
          class="enter text-lede mx-auto mt-4 text-[var(--ink-2)]"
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
              class="press flex h-11 items-center justify-center rounded-full bg-[var(--ink)] px-6 text-[0.9375rem] font-medium text-[var(--on-ink)] transition-opacity duration-150 hover:opacity-90"
            >
              Open in Polarity
            </button>
          </Show>
          <Show when={missed()}>
            <p class="text-small text-[var(--ink-2)]">
              Don't have Polarity yet?{" "}
              <a href="/download/" class="text-[var(--accent)] underline-offset-4 hover:underline">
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
