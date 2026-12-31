import { For, Show, type JSX } from "solid-js";
import { Logo, Nav } from "./Nav";
import { REPO_URL } from "./GitHub";
import { ThemeSwitch } from "./ThemeSwitch";
import { RELEASES_PAGE, release } from "../lib/release";

type FooterLink = { label: string; href: () => string };

const COLUMNS: { heading: string; links: FooterLink[] }[] = [
  {
    heading: "Polarity",
    links: [
      { label: "Download", href: () => "/download/" },
      { label: "Roadmap", href: () => "/roadmap/" },
      { label: "Release notes", href: () => release()?.notes ?? RELEASES_PAGE },
    ],
  },
  {
    heading: "Project",
    links: [
      { label: "GitHub", href: () => REPO_URL },
      { label: "Issues", href: () => `${REPO_URL}/issues` },
      { label: "Licence", href: () => `${REPO_URL}/blob/master/LICENSE` },
    ],
  },
  {
    heading: "Support",
    links: [
      { label: "Donate", href: () => "https://ko-fi.com/polarityapp" },
      { label: "Privacy", href: () => `${REPO_URL}/blob/master/PRIVACY.md` },
      { label: "Terms", href: () => `${REPO_URL}/blob/master/TERMS.md` },
    ],
  },
];

export function Layout(props: { children: JSX.Element; minimal?: boolean }) {
  return (
    <>
      <a
        href="#main-content"
        class="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[100] focus:inline-flex focus:h-10 focus:items-center focus:rounded-[4px] focus:bg-button focus:px-4 focus:text-sm focus:font-medium focus:text-on-button"
      >
        Skip to content
      </a>
      {/* 8px top sentinel watched by Nav's IntersectionObserver (0 JS work while scrolling). */}
      <div id="nav-sentinel" aria-hidden="true" class="pointer-events-none absolute top-0 left-0 h-2 w-px" />
      <Nav />
      <main id="main-content" tabindex="-1" class="outline-none">
        {props.children}
      </main>
      <footer class={`mx-auto max-w-[1200px] px-6 sm:px-8 ${props.minimal ? "mt-16" : "mt-24"}`}>
        <div class={`border-t border-hair ${props.minimal ? "py-8" : "pt-14 pb-10"}`}>
          <Show when={!props.minimal}>
            <div class="grid grid-cols-1 gap-10 lg:grid-cols-12 lg:gap-8">
              <div class="lg:col-span-5">
                <Logo width={88} class="-ml-1.5 block text-head" />
                <p class="text-small mt-4 max-w-[30rem] text-ink-2">
                  Polarity is a player for media you’re entitled to watch. It doesn’t host, provide, index or recommend
                  content.
                </p>
              </div>
              <div class="grid grid-cols-2 gap-8 sm:grid-cols-3 lg:col-span-6 lg:col-start-7">
                <For each={COLUMNS}>
                  {(col) => (
                    <nav aria-label={col.heading}>
                      <h2 class="text-mono text-ink-3">{col.heading}</h2>
                      <ul class="mt-4 flex flex-col gap-2.5">
                        <For each={col.links}>
                          {(link) => (
                            <li>
                              <a
                                href={link.href()}
                                class="text-small text-ink-2 transition-colors duration-160 hover:text-ink"
                              >
                                {link.label}
                              </a>
                            </li>
                          )}
                        </For>
                      </ul>
                    </nav>
                  )}
                </For>
              </div>
            </div>
          </Show>

          <div
            class={`flex flex-col items-start justify-between gap-4 sm:flex-row sm:items-center ${
              props.minimal ? "" : "mt-12"
            }`}
          >
            <Show
              when={!props.minimal}
              fallback={<p class="text-caption text-ink-3">Free and open source (MIT).</p>}
            >
              <div class="flex flex-col gap-1">
                <p class="text-caption text-ink-3">
                  Works with add-ons that use the Stremio add-on protocol. Polarity isn’t made or endorsed by Stremio.
                </p>
                <p class="text-caption text-ink-3">
                  This product uses the TMDB API but is not endorsed or certified by TMDB.
                </p>
              </div>
            </Show>
            <ThemeSwitch />
          </div>
        </div>
      </footer>
    </>
  );
}
