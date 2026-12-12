import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClientProvider } from "@tanstack/react-query";

import { App, preloadActiveShell } from "./App";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { api } from "./lib/api";
import { keys, queryClient } from "./lib/net";
import { AccountProvider, startAccountBackend } from "./lib/account";
import { preloadLocale } from "./lib/i18n";
import type { Settings } from "./lib/types";
import { installKeepFieldInView, installSkeletonSync, mirrorFormFactor, whenIdle } from "./lib/ui";
import { inShell, os } from "./lib/platform";

// Critical first-paint stylesheets only; off-boot modal/overlay/font stylesheets load lazily in App.tsx.
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/ui/button.css";
import "./styles/ui/chip.css";
import "./styles/ui/switch.css";
import "./styles/ui/search-field.css";
import "./styles/ui/text-field.css";
import "./styles/ui/empty-state.css";
import "./styles/ui/skeleton.css";
import "./styles/ui/toast.css";
import "./styles/ui/layer.css";
import "./styles/shell.css";
import "./styles/cards.css";

// Windows has no flag emoji: 🇬🇧 shows as the letters "GB". Where flags don't draw (checked on a
// canvas, so macOS, Linux and Android keep their own), a flags-only font is added, bundled with the
// app; its @font-face covers only the flag characters, so every other glyph keeps the app's font.
// Twemoji's flags, CC-BY 4.0; the polyfill MIT (docs/licensing.md).
// Deferred until after first paint and loaded only on Windows so cold start never stalls on it.
function installWindowsFlagFont() {
  if (os !== "windows") return;
  const FLAG_FONT = "Twemoji Country Flags";
  const key = "polar.flagFont";
  const ua = navigator.userAgent;
  let known: string | null = null;
  try {
    known = localStorage.getItem(key);
  } catch {
    /* storage unavailable: check every time */
  }
  if (known === `1|${ua}`) {
    void import("country-flag-emoji-polyfill/dist/TwemojiCountryFlags.woff2?url").then(({ default: flagFont }) => {
      const style = document.createElement("style");
      // As the polyfill adds it: the flag characters only.
      style.textContent = `@font-face { font-family: "${FLAG_FONT}"; unicode-range: U+1F1E6-1F1FF, U+1F3F4, U+E0062-E0063, U+E0065, U+E0067, U+E006C, U+E006E, U+E0073-E0074, U+E0077, U+E007F; src: url('${flagFont}') format('woff2'); font-display: swap; }`;
      document.head.append(style);
    });
  } else if (known !== `0|${ua}`) {
    void Promise.all([
      import("country-flag-emoji-polyfill"),
      import("country-flag-emoji-polyfill/dist/TwemojiCountryFlags.woff2?url"),
    ]).then(([{ polyfillCountryFlagEmojis }, { default: flagFont }]) => {
      const added = polyfillCountryFlagEmojis(FLAG_FONT, flagFont);
      try {
        localStorage.setItem(key, `${added ? 1 : 0}|${ua}`);
      } catch {
        /* checked again next time */
      }
    });
  }
}

// Font rendering differs by OS; base.css tunes text weight for Windows.
// "mac" also makes room for the traffic lights (shell.css).
document.documentElement.dataset.os = os === "windows" ? "windows" : os === "macos" ? "mac" : os === "android" ? "android" : "other";
// Chromium's web views (WebView2, Android's) skip drawing shelves out of view (cards.css, #134); WebKit's
// scrollIntoView doesn't reach into them, so it keeps drawing them. Only Chromium has userAgentData.
if ("userAgentData" in navigator) document.documentElement.dataset.engine = "chromium";
// Phone, tablet or desktop, and touch: the shell and target sizes follow (lib/platform/formFactor.ts).
mirrorFormFactor(document.documentElement);
// Phones and tablets: the on-screen keyboard never covers the field it types into.
installKeepFieldInView();
installSkeletonSync();

const root = createRoot(document.getElementById("root")!);

if (!inShell) {
  root.render(
    <div className="not-tauri">
      <p className="t-title2">Polarity runs inside its desktop shell.</p>
      <p className="muted t-body">
        Start it with <code>bun run app</code>.
      </p>
    </div>,
  );
} else {
  // Start fetching the active UI shell chunk right away in parallel with boot init so there is no waterfall,
  // without holding back root.render() (so theme application, account state and launch effects start immediately).
  void preloadActiveShell();
  await Promise.all([
    startAccountBackend().catch(() => undefined),
    queryClient
      .prefetchQuery({ queryKey: keys.settings, queryFn: api.settings })
      .then(() => {
        const settings = queryClient.getQueryData<Settings>(keys.settings);
        return preloadLocale(settings?.displayLanguage ?? "");
      })
      .catch(() => preloadLocale("")),
  ]);
  root.render(
    <StrictMode>
      <ErrorBoundary where="app">
        <QueryClientProvider client={queryClient}>
          <AccountProvider>
            <App />
          </AccountProvider>
        </QueryClientProvider>
      </ErrorBoundary>
    </StrictMode>,
  );
  // Defer non-critical boot listeners/fonts off the first-paint critical path.
  whenIdle(() => {
    installWindowsFlagFont();
    void import("./tv/gamepad")
      .then((m) => m.installGamepad())
      .catch(() => {});
  }, 500);
}
