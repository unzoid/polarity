import { createEffect, createSignal, For, onCleanup, onMount } from "solid-js";
import { DownloadButton } from "./Download";
import { GitHubMark, REPO_URL } from "./GitHub";
import { ChevronDownIcon } from "./Icons";

const links = [
  { href: "/#features", label: "Features" },
  { href: "/#open-source", label: "Open source" },
  { href: "/roadmap/", label: "Roadmap" },
  { href: "/#faq", label: "FAQ" },
];

const LETTERS =
  "M13.9 85.1V39.3H22v4.4c1.2-1.7 2.8-3 4.6-3.8 1.9-.9 3.9-1.4 6.1-1.4 3.1 0 5.7.7 7.9 2.2 2.2 1.5 3.9 3.5 5 6 1.2 2.5 1.8 5.2 1.8 8.3s-.6 5.8-1.8 8.4c-1.2 2.5-2.9 4.6-5.1 6.1-2.2 1.5-4.8 2.3-7.8 2.3-2.7 0-4.9-.6-6.7-1.7-1.8-1.1-3.1-2.2-3.9-3.4v18.4h-8.2ZM30.5 64.6c1.7 0 3.2-.4 4.5-1.3 1.3-.9 2.3-2.1 3-3.5.7-1.5 1.1-3.1 1.1-4.8 0-2-.4-3.7-1.2-5.1-.8-1.4-1.8-2.4-3.2-3.2-1.2-.7-2.7-1.1-4.2-1.1-1.6 0-3.1.4-4.3 1.2-1.3.8-2.3 2-3.1 3.4-.7 1.4-1.1 3-1.1 4.9 0 1.7.4 3.3 1.1 4.8.7 1.4 1.7 2.6 3 3.4 1.3.8 2.8 1.3 4.4 1.3ZM94.7 71V26.2h8.2V71h-8.2Zm25.7.8c-1.9 0-3.6-.4-5.2-1.2-1.6-.7-3-1.8-4-3.2-1-1.5-1.5-3.2-1.5-5.1 0-2.4.6-4.3 1.7-5.8 1.2-1.5 2.8-2.6 4.8-3.3 2-.7 4.3-1.1 6.8-1.1h7.6c0-1.5-.2-2.7-.7-3.7-.4-1-1.1-1.7-2-2.2-.8-.6-1.9-.8-3.2-.8-1.5 0-2.8.3-4 1-1.2.6-1.9 1.7-2.1 3.2h-8.2c.2-2.3 1-4.3 2.4-6 1.3-1.6 3.1-2.9 5.2-3.8 2.1-.9 4.4-1.4 6.8-1.4 3 0 5.5.6 7.6 1.7 2.1 1.1 3.7 2.7 4.8 4.7 1.1 2 1.7 4.4 1.7 7.2v9.7c.1.9.4 1.5 1 1.9.6.3 1.4.5 2.4.5V71c-2 0-3.7-.2-5.1-.6-1.3-.4-2.4-.9-3.2-1.6-.9-.8-1.6-1.8-2.2-2.9-1 1.7-2.5 3.1-4.6 4.2-2 1.1-4.3 1.7-6.8 1.7Zm2.4-6.6c1.4 0 2.7-.3 3.8-1 1.2-.6 2.2-1.5 2.9-2.7.7-1.1 1.1-2.4 1.1-3.9v-.3h-7c-1 0-1.9.2-2.7.5-.9.2-1.6.7-2.1 1.2-.5.6-.7 1.4-.7 2.3 0 1.4.4 2.3 1.3 3 .9.6 2.1.9 3.4.9Zm25.4 5.8V39.3h8.1V44c1.1-1.8 2.5-3.2 4.2-4.1 1.7-.9 3.6-1.4 5.7-1.4v8.6h-2.1c-2.6 0-4.6.6-5.9 1.8-1.2 1.3-1.9 3.3-1.9 6.2V71h-8.1Zm28.3-35.8c-1.5 0-2.7-.5-3.8-1.6-1-1-1.5-2.3-1.5-3.8 0-1.4.5-2.7 1.5-3.7 1.1-1 2.3-1.6 3.8-1.6 1.5 0 2.7.5 3.8 1.6 1 1 1.5 2.3 1.5 3.7 0 1.5-.5 2.8-1.5 3.8-1.1 1.1-2.3 1.6-3.8 1.6Zm-4.1 35.8V39.3h8.2V71h-8.2Zm28.7 0c-3.5 0-6-.8-7.8-2.5-1.7-1.7-2.5-4.2-2.5-7.5V46.1h-4.1v-6.8h4.1v-7.8h8.2v7.8h7.2v6.8h-7.2v15c0 1.2.3 2 1 2.4.6.4 1.4.6 2.5.6h3.7V71h-5.1Zm14.9 14.1 7-15.6-12.9-30.2h9.2l8.2 21.6 8.3-21.6h8.7L224.6 85.1H216Z";
const O =
  "M58.3 26.2H86.2V33.1H70.08L82.49 44.15A16.7 15.95 0 1 1 66.56 40.46L58.3 33.1ZM62.5 55.82a8.6 8.95 0 1 0 17.2 0a8.6 8.95 0 1 0 -17.2 0Z";

/** The wordmark, in the colour of the text around it. */
export function Logo(props: { class?: string; width?: number }) {
  const w = props.width ?? 88;
  return (
    <svg
      viewBox="0 0 260 100"
      width={w}
      height={Math.round((w * 100) / 260)}
      fill="none"
      role="img"
      aria-label="Polarity"
      class={props.class}
    >
      <path d={LETTERS} fill="currentColor" />
      <path d={O} fill-rule="evenodd" fill="currentColor" />
    </svg>
  );
}

/** Stays at the top, and gets a ground of its own once the page scrolls (`.bar` in styles.css). */
export function Nav() {
  let header!: HTMLElement;
  let top!: HTMLDivElement;
  const [open, setOpen] = createSignal(false);
  const [isAtTop, setIsAtTop] = createSignal(true);
  const [isOnDark, setIsOnDark] = createSignal(false);

  onMount(() => {
    const atTop = new IntersectionObserver(([entry]) => setIsAtTop(entry.isIntersecting));
    atTop.observe(top);
    // It takes the colours of the part of the page below it.
    const under = new Set<Element>();
    const below = new IntersectionObserver(
      (entries) => {
        for (const { target, isIntersecting } of entries) under[isIntersecting ? "add" : "delete"](target);
        setIsOnDark(under.size > 0);
      },
      { rootMargin: "-4% 0px -95%" },
    );
    document.querySelectorAll("section.on-dark").forEach((part) => below.observe(part));
    onCleanup(() => {
      atTop.disconnect();
      below.disconnect();
    });
    const wide = matchMedia("(min-width: 48rem)");
    const onWide = () => wide.matches && setOpen(false);
    wide.addEventListener("change", onWide);
    onCleanup(() => wide.removeEventListener("change", onWide));
  });

  createEffect(() => {
    if (!open()) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    const onDown = (e: PointerEvent) => !header.contains(e.target as Node) && setOpen(false);
    addEventListener("keydown", onKey);
    addEventListener("pointerdown", onDown);
    onCleanup(() => {
      removeEventListener("keydown", onKey);
      removeEventListener("pointerdown", onDown);
    });
  });

  return (
    <>
    <div ref={top} class="absolute top-0 h-6 w-px" />
    <header ref={header} class="bar" classList={{ "on-dark": isOnDark() }} data-floats={isAtTop() && !open() ? undefined : ""}>
      <div class="bar-body">
        <div class="flex h-13 items-center pr-1.5 pl-2.5">
          <a href="/" aria-label="Polarity home" class="reach flex items-center text-ink">
            <Logo width={104} />
          </a>
          <nav class="ml-auto hidden items-center gap-6 md:flex" aria-label="Main">
            <For each={links}>
              {(l) => (
                <a href={l.href} class="py-3 text-sm font-medium text-ink opacity-80 transition-opacity duration-160 hover:opacity-100">
                  {l.label}
                </a>
              )}
            </For>
          </nav>
          <div class="ml-auto flex items-center gap-1 text-sm font-medium md:ml-6 md:gap-2.5">
            <a href={REPO_URL} class="press bar-button hidden items-center gap-1.5 px-3 text-ink shadow-[inset_0_0_0_1px_var(--hair)] hover:bg-control lg:inline-flex">
              <GitHubMark class="size-3.5" />
              GitHub
            </a>
            <button
              type="button"
              aria-label={open() ? "Close menu" : "Open menu"}
              aria-expanded={open()}
              aria-controls="nav-menu"
              onClick={() => setOpen(!open())}
              class="press grid size-11 place-items-center rounded-full text-ink md:hidden"
            >
              <ChevronDownIcon
                class={`size-5 transition-transform duration-300 ease-[var(--ease-out)] motion-reduce:transition-none ${open() ? "rotate-180" : ""}`}
                stroke-width={2}
              />
            </button>
            <DownloadButton isInBar />
          </div>
        </div>
        {/* Always there so that it can close slowly. While it is closed, nothing in it can be reached. */}
        <div class="unfold md:hidden" data-open={open() ? "" : undefined} inert={!open()}>
          <nav id="nav-menu" aria-label="Main">
            <div class="flex flex-col px-3 pb-3">
              <For each={links}>
                {(l) => (
                  <a href={l.href} onClick={() => setOpen(false)} class="border-t border-hair py-3 text-ink">
                    {l.label}
                  </a>
                )}
              </For>
            </div>
          </nav>
        </div>
      </div>
    </header>
    </>
  );
}
