import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import { execSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pointScale } from "./scripts/pointScale.ts";

/** The commit this build is made from, shown in Settings → About. "unknown" when git isn't available. */
function gitCommit() {
  try {
    return execSync("git rev-parse --short=7 HEAD", { stdio: ["ignore", "pipe", "ignore"] }).toString().trim();
  } catch {
    return "unknown";
  }
}

/**
 * Preloads the two primary weights of the default UI font (Polarity Sans Regular 400 + SemiBold 600)
 * so first paint never waits for CSS + React mount while avoiding 355 KB of 5-weight preload contention.
 * Medium (500), Bold (700) and ExtraBold (800) remain declared in base.css and load on demand.
 */
function preloadPrimaryFont(): Plugin {
  return {
    name: "polar-preload-font",
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        const files = Object.keys(ctx.bundle ?? {}).filter((f) => /PolaritySans-(Regular|SemiBold).*\.woff2$/.test(f));
        if (!files.length) return html;
        const links = files.map((f) => `  <link rel="preload" as="font" type="font/woff2" href="/${f}" crossorigin>`).join("\n");
        return html.replace("</head>", `${links}\n  </head>`);
      },
    },
  };
}

/**
 * Drops the git-excluded local comparison font (`TestSans-vendor-test.otf`, 240 KB) from production
 * builds so it is never bundled into `dist/`, while keeping `vite dev` local comparison intact.
 */
function stripTestSansFont(): Plugin {
  return {
    name: "polar-strip-testsans",
    apply: "build",
    enforce: "pre",
    transform(code, id) {
      if (!/[\\/]src[\\/]styles[\\/]base\.css(?:\?.*)?$/.test(id)) return null;
      const stripped = code.replace(/@font-face\s*\{[^}]*TestSans-vendor-test\.otf[^}]*\}\s*/g, "");
      return stripped === code ? null : { code: stripped, map: null };
    },
  };
}

const HEROICON_FACTORY_ID = "\0polar-heroicon-factory";
const HEROICON_RE = /[\\/]node_modules[\\/]@heroicons[\\/]react[\\/](16|20|24)[\\/](solid|outline)[\\/]esm[\\/][^\\/]+Icon\.js$/;
const HEROICON_IMPORT_RE =
  /^import\s+([A-Za-z_$][\w$]*)\s+from\s+["']@heroicons\/react\/(16|20|24)\/(solid|outline)\/([A-Za-z0-9_]+)(?:\.js)?["'];?\s*$/gm;

/** Extracts compact `[d, flags]` path tuples from a `@heroicons/react` ESM module, or `null` if non-path elements exist. */
function parseHeroiconPaths(code: string): [string, number][] | null {
  const tags = [...code.matchAll(/React\.createElement\("([^"]+)"/g)].map((t) => t[1]);
  if (!tags.length || !tags.every((t) => t === "svg" || t === "title" || t === "path")) return null;
  const paths: [string, number][] = [];
  for (const pm of code.matchAll(/React\.createElement\("path",\s*\{([\s\S]*?)\}\)/g)) {
    const body = pm[1];
    const dm = /d:\s*"([^"]+)"/.exec(body);
    if (!dm) return null;
    let flags = 0;
    if (/fillRule:\s*"evenodd"/.test(body)) flags |= 1;
    if (/strokeLinecap:\s*"round"/.test(body)) flags |= 2;
    if (/strokeLinejoin:\s*"round"/.test(body)) flags |= 4;
    paths.push([dm[1], flags]);
  }
  return paths.length ? paths : null;
}

const HEROICON_FACTORY_CODE = `import * as React from "react";
const EV = { fillRule: "evenodd", clipRule: "evenodd" };
export function h(s, solid, paths) {
  return /*#__PURE__*/ React.forwardRef(function HeroIcon({ title, titleId, ...props }, ref) {
    const svgProps = solid
      ? { xmlns: "http://www.w3.org/2000/svg", viewBox: "0 0 " + s + " " + s, fill: "currentColor", "aria-hidden": "true", "data-slot": "icon", ref, "aria-labelledby": titleId, ...props }
      : { xmlns: "http://www.w3.org/2000/svg", fill: "none", viewBox: "0 0 " + s + " " + s, strokeWidth: 1.5, stroke: "currentColor", "aria-hidden": "true", "data-slot": "icon", ref, "aria-labelledby": titleId, ...props };
    return React.createElement(
      "svg",
      svgProps,
      title ? React.createElement("title", { id: titleId }, title) : null,
      ...paths.map(([d, f], i) => {
        if (!f) return React.createElement("path", { key: i, d });
        if (f === 1) return React.createElement("path", { key: i, ...EV, d });
        const p = { key: i, d };
        if (f & 1) { p.fillRule = "evenodd"; p.clipRule = "evenodd"; }
        if (f & 2) p.strokeLinecap = "round";
        if (f & 4) p.strokeLinejoin = "round";
        return React.createElement("path", p);
      })
    );
  });
}
`;

/**
 * Compiles `@heroicons/react` icon modules into compact calls to a single shared factory:
 * - In `build`: transforms each imported Heroicon ESM file into a 1-line factory call (~50% smaller bundle).
 * - In `serve`: inlines subpath imports inside `src/` directly against the shared factory so Vite dev mode
 *   never fires 230+ separate HTTP/1.1 requests for individual icon modules on cold boot.
 * Keeps identical DOM output (`viewBox`, `fill`, `stroke`, `aria-hidden`, `data-slot`, `<title>`, `<path>`).
 */
function compactHeroicons(): Plugin {
  const pathCache = new Map<string, [string, number][] | null>();
  let isServe = false;
  let rootDir = process.cwd();

  function loadPaths(size: string, style: string, name: string): [string, number][] | null {
    const key = `${size}/${style}/${name}`;
    if (pathCache.has(key)) return pathCache.get(key)!;
    try {
      const file = resolve(rootDir, "node_modules/@heroicons/react", size, style, "esm", `${name}.js`);
      const parsed = parseHeroiconPaths(readFileSync(file, "utf8"));
      pathCache.set(key, parsed);
      return parsed;
    } catch {
      pathCache.set(key, null);
      return null;
    }
  }

  return {
    name: "polar-compact-heroicons",
    enforce: "pre",
    configResolved(cfg) {
      isServe = cfg.command === "serve";
      rootDir = cfg.root;
    },
    resolveId(id) {
      if (id === HEROICON_FACTORY_ID) return HEROICON_FACTORY_ID;
      return null;
    },
    load(id) {
      if (id !== HEROICON_FACTORY_ID) return null;
      return HEROICON_FACTORY_CODE;
    },
    transform(code, id) {
      if (isServe) {
        if (!/[\\/]src[\\/].*\.(?:ts|tsx)$/.test(id) || !code.includes("@heroicons/react/")) return null;
        let replaced = 0;
        const next = code.replace(HEROICON_IMPORT_RE, (full, local: string, size: string, style: string, name: string) => {
          const paths = loadPaths(size, style, name);
          if (!paths) return full;
          replaced++;
          return `const ${local} = /*#__PURE__*/ __polarHeroH(${Number(size)}, ${style === "solid" ? 1 : 0}, ${JSON.stringify(paths)});`;
        });
        if (!replaced) return null;
        return {
          code: `import { h as __polarHeroH } from ${JSON.stringify(HEROICON_FACTORY_ID)};\n${next}`,
          map: null,
        };
      }
      const m = HEROICON_RE.exec(id);
      if (!m) return null;
      const paths = parseHeroiconPaths(code);
      if (!paths) return null;
      const size = Number(m[1]);
      const solid = m[2] === "solid" ? 1 : 0;
      return {
        code: `import { h } from ${JSON.stringify(HEROICON_FACTORY_ID)};\nexport default /*#__PURE__*/ h(${size}, ${solid}, ${JSON.stringify(paths)});\n`,
        map: null,
      };
    },
  };
}

/** Build a normalized path matcher for Rolldown's codeSplitting groups. */
function matchSrc(patterns: readonly string[]): RegExp {
  return new RegExp(`(?:^|[\\\\/])src[\\\\/](?:${patterns.join("|").replaceAll("/", "[\\\\/]")})$`);
}

/**
 * Modules statically reachable from `src/main.tsx` + `src/App.tsx` on cold boot.
 * Coalescing them into a single `app-boot` chunk collapses ~25 tiny 0.1–8 KB modulepreload
 * micro-chunks into one well-compressed chunk without pulling any lazy shell, modal, or icon code.
 */
const APP_BOOT_RE = matchSrc([
  "lib/(api|errors|format|lru|router|types)\\.tsx?",
  "lib/(net|theme|ui|platform|notifications)/.+",
  "lib/settings/(index|prefs|overlay|keybinds|fonts|episodeLayout|cropMode)\\.ts",
  "lib/account/(index|AccountProvider|avatars|backend|accountFull|devDatabase|keyedLink|localSecrets|pin|pinTries|profileGuard|profileLock|profileRules|secrets|secretsNotice|settingsDoc|settingsSync|spacePush|sync|titleDisplay|tvSignIn|tvSignInLink|twoStep|unlock)\\.tsx?",
  "lib/library/(downloads|batchDownloads|identity|libraryEvents)\\.ts",
  "components/(Avatar\\.tsx|glassAvatars\\.ts|ui/ErrorBoundary\\.tsx|ui/EmptyState\\.tsx)",
  "desk/(mode\\.ts|ProfileSwitch\\.tsx)",
  "tv/tvMode\\.ts",
  "screens/(lazyScreens\\.ts|account/profileHandoff\\.ts)",
]);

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

const fakeShellBuild = process.env.VITE_POLAR_FAKE_SHELL === "1";

// Tauri expects a fixed dev port and must see Rust compile errors in the terminal.
export default defineConfig({
  plugins: [react(), preloadPrimaryFont(), stripTestSansFont(), compactHeroicons(), serveDevPasskey()],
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
    ...(fakeShellBuild ? { outDir: "e2e/.dist", emptyOutDir: true } : {}),
    rolldownOptions: {
      ...(fakeShellBuild ? { input: resolve(import.meta.dirname, "fake.html") } : {}),
      output: {
        codeSplitting: {
          groups: [
            {
              name: "vendor",
              test: /[\\/]node_modules[\\/](react|react-dom|scheduler|@tanstack)[\\/]|vite\/preload-helper/,
            },
            {
              name: "vendor-tauri",
              test: /[\\/]node_modules[\\/]@tauri-apps[\\/]/,
            },
            {
              name: "app-boot",
              test: (id) => APP_BOOT_RE.test(id) || /(?:MotionConfig|use-constant|resolve-transition)/.test(id),
            },
            {
              name: "app-icons",
              test: (id) =>
                id === HEROICON_FACTORY_ID ||
                /[\\/]src[\\/]components[\\/]icons\.tsx$/.test(id) ||
                /[\\/]node_modules[\\/]@heroicons[\\/]react[\\/](16|20|24)[\\/]solid[\\/]/.test(id),
            },
          ],
        },
      },
    },
  },
});
