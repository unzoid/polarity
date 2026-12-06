import { defineConfig, type Plugin } from "vite";
import solid from "vite-plugin-solid";
import tailwindcss from "@tailwindcss/vite";

/** In dev, hand /api requests to the same Fetch handler production uses. */
function apiDev(): Plugin {
  return {
    name: "api-dev",
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (!req.url?.startsWith("/api/")) return next();
        try {
          const { handleApi } = await server.ssrLoadModule("/server/app.ts");
          const headers = new Headers();
          for (const [k, v] of Object.entries(req.headers)) {
            if (typeof v === "string") headers.set(k, v);
            else if (Array.isArray(v)) headers.set(k, v.join(", "));
          }
          const response: Response = await handleApi(
            new Request(new URL(req.url, "http://localhost"), { method: req.method, headers }),
          );
          res.statusCode = response.status;
          response.headers.forEach((value, key) => res.setHeader(key, value));
          res.end(Buffer.from(await response.arrayBuffer()));
        } catch (error) {
          next(error);
        }
      });
    },
  };
}

/** Preload the emitted Polarity Sans SemiBold and Regular woff2 on pages with the shared stylesheet. */
function preloadLatinFont(): Plugin {
  return {
    name: "preload-latin-font",
    enforce: "post",
    transformIndexHtml(html, ctx) {
      if (!ctx.bundle || !html.includes('rel="stylesheet"')) return html;
      const keys = Object.keys(ctx.bundle);
      const fonts = [
        keys.find((k) => /PolaritySans-SemiBold.*\.woff2$/i.test(k)),
        keys.find((k) => /PolaritySans-Regular.*\.woff2$/i.test(k)),
      ].filter((k): k is string => Boolean(k));
      if (!fonts.length) return html;
      return fonts.map((font) => ({
        tag: "link",
        attrs: {
          rel: "preload",
          as: "font",
          type: "font/woff2",
          href: `/${font.replace(/^\/+/, "")}`,
          crossorigin: "",
        },
        injectTo: "head" as const,
      }));
    },
  };
}

export default defineConfig({
  plugins: [solid(), tailwindcss(), apiDev(), preloadLatinFont()],
  build: {
    target: "es2022",
    modulePreload: { polyfill: false },
    rollupOptions: {
      // One HTML page per route; served as /, /download/ and /roadmap/, and /watch/, /party/ (#153) and /passkey/.
      input: {
        home: "index.html",
        download: "download/index.html",
        roadmap: "roadmap/index.html",
        watch: "watch/index.html",
        party: "party/index.html",
        passkey: "passkey/index.html",
      },
    },
  },
});
