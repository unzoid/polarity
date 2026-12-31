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
        class="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[100] focus:inline-flex focus:h-11 focus:items-center focus:rounded-full focus:bg-button focus:px-5 focus:text-on-button"
      >
        Skip to content
      </a>
      <Nav />
      <div class="sheet">
        <main id="main-content" tabindex="-1" class="outline-none">
          {props.children}
        </main>
        <footer class="page text-note bg-canvas-2 pt-5 pb-10 text-ink-2">
          <Show when={!props.minimal}>
            <div class="space-y-2 border-t border-hair pt-5">
              <p>
                Polarity is a player for media you’re entitled to watch. It doesn’t host, provide, index or recommend
                content.
              </p>
              <p>Works with add-ons that use the Stremio add-on protocol. Polarity isn’t made or endorsed by Stremio.</p>
              <p>This product uses the TMDB API but is not endorsed or certified by TMDB.</p>
            </div>
            <div class="mt-5 grid grid-cols-2 gap-8 border-t border-hair pt-5 sm:grid-cols-4">
              <a href="/" aria-label="Polarity home" class="reach -mt-2 h-fit w-fit text-ink">
                <Logo width={84} />
              </a>
              <For each={COLUMNS}>
                {(col) => (
                  <nav aria-label={col.heading}>
                    <h2 class="font-semibold text-ink">{col.heading}</h2>
                    <ul class="mt-1.5">
                      <For each={col.links}>
                        {(link) => (
                          <li>
                            <a href={link.href()} class="inline-block min-w-11 py-1 pointer-coarse:py-3.5 underline-offset-2 hover:underline">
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
          </Show>
          <div class="mt-5 flex flex-wrap items-center justify-between gap-4 border-t border-hair pt-5">
            <p>Free and open source, under the MIT licence.</p>
            <ThemeSwitch />
          </div>
        </footer>
      </div>
    </>
  );
}
