/**
 * Builds `fake.html` into `e2e/.dist` (keeping Vite's production code-splitting) and serves it
 * statically on `127.0.0.1:${PORT}` for Playwright E2E runs.
 * Set `POLAR_E2E_SKIP_BUILD=1` to reuse an existing `e2e/.dist/fake.html`.
 */
import { existsSync, statSync } from "node:fs";
import { extname, resolve, sep } from "node:path";

const CONTENT_TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".ttf": "font/ttf",
  ".otf": "font/otf",
  ".json": "application/json; charset=utf-8",
  ".wasm": "application/wasm",
  ".txt": "text/plain; charset=utf-8",
  ".map": "application/json; charset=utf-8",
};

function resolvePort(): number {
  const idx = process.argv.indexOf("--port");
  const raw = idx >= 0 ? process.argv[idx + 1] : process.env.PORT;
  const port = raw ? Number(raw) : 5199;
  if (!Number.isInteger(port) || port <= 0 || port > 65535) {
    throw new Error(`Invalid port: ${raw}`);
  }
  return port;
}

const root = resolve(import.meta.dir, "..");
const distDir = resolve(root, "e2e/.dist");
const distPrefix = distDir.endsWith(sep) ? distDir : distDir + sep;
const entry = resolve(distDir, "fake.html");
const port = resolvePort();

if (!(process.env.POLAR_E2E_SKIP_BUILD === "1" && existsSync(entry))) {
  const build = Bun.spawnSync([process.execPath, "x", "vite", "build", "--mode", "development", "--logLevel", "warn"], {
    cwd: root,
    env: { ...process.env, NODE_ENV: "development", VITE_POLAR_FAKE_SHELL: "1" },
    stdout: "inherit",
    stderr: "inherit",
  });
  if (build.exitCode !== 0 || !existsSync(entry)) {
    process.exit(build.exitCode || 1);
  }
}

const server = Bun.serve({
  hostname: "127.0.0.1",
  port,
  fetch(req) {
    if (req.method !== "GET" && req.method !== "HEAD") {
      return new Response("Method Not Allowed", { status: 405 });
    }
    let pathname: string;
    try {
      pathname = decodeURIComponent(new URL(req.url).pathname);
    } catch {
      return new Response("Bad Request", { status: 400 });
    }
    const rel = pathname.replace(/^\/+/, "");
    if (!rel) return new Response("Not Found", { status: 404 });
    const filePath = resolve(distDir, rel);
    if (!filePath.startsWith(distPrefix)) {
      return new Response("Not Found", { status: 404 });
    }
    let size: number;
    try {
      const st = statSync(filePath);
      if (!st.isFile()) return new Response("Not Found", { status: 404 });
      size = st.size;
    } catch {
      return new Response("Not Found", { status: 404 });
    }
    const ext = extname(filePath).toLowerCase();
    const headers: Record<string, string> = {
      "Content-Type": CONTENT_TYPES[ext] ?? "application/octet-stream",
      "Cache-Control": pathname.startsWith("/assets/") ? "public, max-age=31536000, immutable" : "no-cache",
    };
    if (req.method === "HEAD") {
      headers["Content-Length"] = String(size);
      return new Response(null, { status: 200, headers });
    }
    return new Response(Bun.file(filePath), { headers });
  },
});

const shutdown = () => {
  server.stop(true);
  process.exit(0);
};
process.on("SIGINT", shutdown);
process.on("SIGTERM", shutdown);
