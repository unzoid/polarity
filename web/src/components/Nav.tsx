import { createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { ArrowDownToLine, MenuIcon, XIcon } from "./Icons";
import { GitHubMark, REPO_URL } from "./GitHub";

const links = [
  { href: "/#highlights", label: "Highlights" },
  { href: "/#features", label: "Features" },
  { href: "/roadmap/", label: "Roadmap" },
  { href: "/#faq", label: "FAQ" },
];

/** Inline Polarity wordmark: eliminates above-the-fold SVG fetches and adapts to light/dark via CSS tokens. */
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
      class={`text-ink ${props.class ?? ""}`}
    >
      <path
        d="M13.9 85.1V39.3H22v4.4c1.2-1.7 2.8-3 4.6-3.8 1.9-.9 3.9-1.4 6.1-1.4 3.1 0 5.7.7 7.9 2.2 2.2 1.5 3.9 3.5 5 6 1.2 2.5 1.8 5.2 1.8 8.3s-.6 5.8-1.8 8.4c-1.2 2.5-2.9 4.6-5.1 6.1-2.2 1.5-4.8 2.3-7.8 2.3-2.7 0-4.9-.6-6.7-1.7-1.8-1.1-3.1-2.2-3.9-3.4v18.4h-8.2ZM30.5 64.6c1.7 0 3.2-.4 4.5-1.3 1.3-.9 2.3-2.1 3-3.5.7-1.5 1.1-3.1 1.1-4.8 0-2-.4-3.7-1.2-5.1-.8-1.4-1.8-2.4-3.2-3.2-1.2-.7-2.7-1.1-4.2-1.1-1.6 0-3.1.4-4.3 1.2-1.3.8-2.3 2-3.1 3.4-.7 1.4-1.1 3-1.1 4.9 0 1.7.4 3.3 1.1 4.8.7 1.4 1.7 2.6 3 3.4 1.3.8 2.8 1.3 4.4 1.3ZM94.7 71V26.2h8.2V71h-8.2Zm25.7.8c-1.9 0-3.6-.4-5.2-1.2-1.6-.7-3-1.8-4-3.2-1-1.5-1.5-3.2-1.5-5.1 0-2.4.6-4.3 1.7-5.8 1.2-1.5 2.8-2.6 4.8-3.3 2-.7 4.3-1.1 6.8-1.1h7.6c0-1.5-.2-2.7-.7-3.7-.4-1-1.1-1.7-2-2.2-.8-.6-1.9-.8-3.2-.8-1.5 0-2.8.3-4 1-1.2.6-1.9 1.7-2.1 3.2h-8.2c.2-2.3 1-4.3 2.4-6 1.3-1.6 3.1-2.9 5.2-3.8 2.1-.9 4.4-1.4 6.8-1.4 3 0 5.5.6 7.6 1.7 2.1 1.1 3.7 2.7 4.8 4.7 1.1 2 1.7 4.4 1.7 7.2v9.7c.1.9.4 1.5 1 1.9.6.3 1.4.5 2.4.5V71c-2 0-3.7-.2-5.1-.6-1.3-.4-2.4-.9-3.2-1.6-.9-.8-1.6-1.8-2.2-2.9-1 1.7-2.5 3.1-4.6 4.2-2 1.1-4.3 1.7-6.8 1.7Zm2.4-6.6c1.4 0 2.7-.3 3.8-1 1.2-.6 2.2-1.5 2.9-2.7.7-1.1 1.1-2.4 1.1-3.9v-.3h-7c-1 0-1.9.2-2.7.5-.9.2-1.6.7-2.1 1.2-.5.6-.7 1.4-.7 2.3 0 1.4.4 2.3 1.3 3 .9.6 2.1.9 3.4.9Zm25.4 5.8V39.3h8.1V44c1.1-1.8 2.5-3.2 4.2-4.1 1.7-.9 3.6-1.4 5.7-1.4v8.6h-2.1c-2.6 0-4.6.6-5.9 1.8-1.2 1.3-1.9 3.3-1.9 6.2V71h-8.1Zm28.3-35.8c-1.5 0-2.7-.5-3.8-1.6-1-1-1.5-2.3-1.5-3.8 0-1.4.5-2.7 1.5-3.7 1.1-1 2.3-1.6 3.8-1.6 1.5 0 2.7.5 3.8 1.6 1 1 1.5 2.3 1.5 3.7 0 1.5-.5 2.8-1.5 3.8-1.1 1.1-2.3 1.6-3.8 1.6Zm-4.1 35.8V39.3h8.2V71h-8.2Zm28.7 0c-3.5 0-6-.8-7.8-2.5-1.7-1.7-2.5-4.2-2.5-7.5V46.1h-4.1v-6.8h4.1v-7.8h8.2v7.8h7.2v6.8h-7.2v15c0 1.2.3 2 1 2.4.6.4 1.4.6 2.5.6h3.7V71h-5.1Zm14.9 14.1 7-15.6-12.9-30.2h9.2l8.2 21.6 8.3-21.6h8.7L224.6 85.1H216Z"
        fill="currentColor"
      />
      <path
        d="M58.3 26.2H86.2V33.1H70.08L82.49 44.15A16.7 15.95 0 1 1 66.56 40.46L58.3 33.1ZM62.5 55.82a8.6 8.95 0 1 0 17.2 0a8.6 8.95 0 1 0 -17.2 0Z"
        fill-rule="evenodd"
        fill="currentColor"
      />
    </svg>
  );
}

/**
 * Transparent over the top of the page; once you scroll it becomes a floating,
 * frosted bar. Uses an IntersectionObserver sentinel (0 JS work while scrolling)
 * and fades a static frosted underlay via composite-only `opacity`.
 */
export function Nav() {
  let header!: HTMLElement;
  const [scrolled, setScrolled] = createSignal(false);
  // Phones: the section links live in a menu that drops down inside the bar.
  const [open, setOpen] = createSignal(false);
  const solid = () => scrolled() || open();

  onMount(() => {
    const sentinel = document.getElementById("nav-sentinel");
    let io: IntersectionObserver | undefined;
    if (sentinel) {
      io = new IntersectionObserver(([entry]) => setScrolled(!entry.isIntersecting));
      io.observe(sentinel);
    }
    // Widening past the phone breakpoint shows the inline links, so the menu has no reason to stay open.
    const wide = matchMedia("(min-width: 40rem)");
    const onWide = () => wide.matches && setOpen(false);
    wide.addEventListener("change", onWide);
    onCleanup(() => {
      io?.disconnect();
      wide.removeEventListener("change", onWide);
    });
  });

  // Attach global dismiss listeners only while the mobile menu is actually open.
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
    <header ref={header} class="fixed inset-x-0 top-0 z-50 px-3 pt-4 sm:px-4 sm:pt-6">
      <div class="relative mx-auto max-w-[1168px] overflow-hidden rounded-2xl">
        {/* Static frosted layer animated solely via GPU-composited opacity (no backdrop-filter transition). */}
        <div
          aria-hidden="true"
          class="material pointer-events-none absolute inset-0 rounded-2xl border border-hair backdrop-blur-xl backdrop-saturate-180 transition-opacity duration-300 ease-[var(--ease-out-strong)]"
          style={{
            "background-color": "color-mix(in srgb, var(--tile) 82%, transparent)",
            opacity: solid() ? 1 : 0,
          }}
        />
        <div class="relative flex h-13 items-center pr-2.5 pl-4">
          <a href="/" aria-label="Polarity home" class="-ml-1.5">
            <Logo />
          </a>
          <nav class="ml-auto hidden items-center gap-7 text-sm font-medium text-ink/70 sm:flex" aria-label="Main">
            {links.map((l) => (
              <a href={l.href} class="transition-colors duration-150 hover:text-ink">
                {l.label}
              </a>
            ))}
          </nav>
          <div class="ml-auto flex items-center gap-3 sm:ml-7">
            <a
              href={REPO_URL}
              aria-label="Polarity on GitHub"
              class="press grid size-8 place-items-center rounded-full text-ink/70 hover:text-ink"
            >
              <GitHubMark class="size-[18px]" />
            </a>
            <a
              href="/download/"
              class="press inline-flex h-8 items-center justify-center gap-2 rounded-full bg-accent px-3.5 text-sm font-medium whitespace-nowrap text-accent-ink select-none hover:bg-accent-hover"
            >
              <ArrowDownToLine class="size-3.5" stroke-width={2.2} />
              Download
            </a>
            <button
              type="button"
              aria-label={open() ? "Close menu" : "Open menu"}
              aria-expanded={open()}
              aria-controls="nav-menu"
              onClick={() => setOpen(!open())}
              class="press -mr-0.5 grid size-8 place-items-center rounded-full text-ink/80 hover:text-ink sm:hidden"
            >
              <span class="grid">
                <MenuIcon class="nav-icon size-5" stroke-width={2} data-hidden={open() ? "" : undefined} />
                <XIcon class="nav-icon size-5" stroke-width={2} data-hidden={open() ? undefined : ""} />
              </span>
            </button>
          </div>
        </div>
        {/* Always mounted so it can animate shut; inert while closed keeps its links out of tab order. */}
        <div class="nav-menu relative sm:hidden" data-open={open() ? "" : undefined} inert={!open()}>
          <nav id="nav-menu" aria-label="Main">
            <div class="flex flex-col px-2 pb-2">
              {links.map((l) => (
                <a
                  href={l.href}
                  onClick={() => setOpen(false)}
                  class="rounded-[10px] px-3 py-3 text-[1.0625rem] font-medium text-ink/80 hover:bg-ink/5 hover:text-ink"
                >
                  {l.label}
                </a>
              ))}
            </div>
          </nav>
        </div>
      </div>
    </header>
  );
}
