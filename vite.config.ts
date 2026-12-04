import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { execSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pointScale } from "./scripts/pointScale";

/** The commit this build is made from, shown in Settings → About. "unknown" when git isn't available. */
function gitCommit() {
  try {
    return execSync("git rev-parse --short=7 HEAD", { stdio: ["ignore", "pipe", "ignore"] }).toString().trim();
  } catch {
    return "unknown";
  }
}

/** Preloads the default UI font (Polarity Sans, lib/settings/fonts.ts) so first paint never waits for CSS + React mount to discover it. */
function preloadPrimaryFont(): Plugin {
  return {
    name: "polar-preload-font",
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        const files = Object.keys(ctx.bundle ?? {}).filter((f) => /PolaritySans-(Regular|Medium|SemiBold|Bold|ExtraBold).*\.woff2$/.test(f));
        if (!files.length) return html;
        const links = files.map((f) => `  <link rel="preload" as="font" type="font/woff2" href="/${f}" crossorigin>`).join("\n");
        return html.replace("</head>", `${links}\n  </head>`);
      },
    },
  };
}

/** Build a normalized path matcher for Rolldown's codeSplitting groups without giant one-line regexes. */
function matchSrc(patterns: readonly string[]): RegExp {
  return new RegExp(`(?:^|[\\\\/])src[\\\\/](?:${patterns.join("|").replaceAll("/", "[\\\\/]")})$`);
}

const APP_LIB_PATTERNS = [
  "lib/(api|contract|errors|feedback|format|lru|navTabs|parse|router|types|updateFeed|updater)\\.tsx?",
  "lib/(net|theme|ui|localFiles|deepLink|notifications)/.+",
  "lib/platform/[^/]+\\.ts",
  "lib/settings/(index|prefs|overlay|keybinds|fonts|episodeLayout|cropMode|pages|changes)\\.ts",
  "lib/account/(index|AccountProvider|avatars|backend|accountFull|keyedLink|localSecrets|pin|pinTries|profileGuard|profileLock|profileRules|secrets|secretsNotice|settingsDoc|settingsSync|spacePush|sync|titleDisplay|tvSignIn|tvSignInLink|twoStep|unlock)\\.tsx?",
  "lib/catalog/(index|shelves|browseFilter|listable|viewingLimit|ageRating|addonCatalogs|addonRows|genres|searchQuery)\\.ts",
  "lib/library/(index|hiddenTitles|watched|identity|libraryEvents|playlists|playlistCodec|playlistChecklist|downloads|autoDownloads|keepDownloaded|episodes|episodeState)\\.ts",
];

const APP_UI_PATTERNS = [
  "components/ui/(Button|Chip|EmptyState|ErrorBoundary|Menu|Popover|Skeleton|Switch|TextField|Toast)\\.tsx",
  "components/profileLock/(PinHost\\.tsx|useGuard\\.ts)",
  "components/(AccountFullToast|Avatar|BusyLabel|ConfirmDeleteButton|DeepLinks|HiddenTitleToast|ImdbBadge|Img|LockedKeysToast|NativeBack|PlayerLayer|SecretsSyncToast|SignOutDialog|Spinner|StoreProblemToast|SwapIcon|TitleLogo|ViewStack|icons|profileSheetHost)\\.tsx?",
  "tv/(tvMode|gamepad)\\.tsx?",
  "screens/(lazyScreens\\.ts|homeFeed\\.ts|account/profileHandoff\\.ts)",
];

/** Serves `web/passkey/index.html` at `/passkey.html` in dev so root doesn't duplicate it. */
function serveDevPasskey(): Plugin {
  const file = resolve(import.meta.dirname, "web/passkey/index.html");
  return {
    name: "polar-dev-passkey",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (req.url?.split("?")[0] !== "/passkey.html") return next();
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(readFileSync(file));
      });
    },
  };
}

// Tauri expects a fixed dev port and must see Rust compile errors in the terminal.
export default defineConfig({
  plugins: [react(), preloadPrimaryFont(), serveDevPasskey()],
  // px in our stylesheets is drawn in the desktop shell's points, so every rule scales with the window (scripts/pointScale.ts).
  css: { postcss: { plugins: [pointScale()] } },
  define: { __GIT_COMMIT__: JSON.stringify(gitCommit()) },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"] },
  },
  build: {
    target: "es2022",
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: "vendor",
              test: /[\\/]node_modules[\\/](react|react-dom|scheduler|@tanstack)[\\/]/,
            },
            {
              name: "vendor-ui",
              test: /[\\/]node_modules[\\/](motion|framer-motion|@base-ui|lucide-react|@tauri-apps|country-flag-emoji-polyfill)[\\/]/,
            },
            { name: "app-lib", test: matchSrc(APP_LIB_PATTERNS) },
            { name: "app-ui", test: matchSrc(APP_UI_PATTERNS) },
          ],
        },
      },
    },
  },
});
