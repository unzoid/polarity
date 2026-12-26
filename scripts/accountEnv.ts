// The account backend is chosen at build time (src/lib/account/index.ts): a
// build without these settings has no sign-in at all. The release scripts
// check them first, so a release can't go out without accounts by accident.
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

const KEYS = ["VITE_SUPABASE_URL", "VITE_SUPABASE_PUBLISHABLE_KEY"] as const;

function parseEnvFile(content: string): Record<string, string> {
  const out: Record<string, string> = {};
  const text = content.charCodeAt(0) === 0xfeff ? content.slice(1) : content;
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const match = /^(?:export\s+)?([A-Za-z_][A-Za-z0-9_.-]*)\s*=\s*(.*)$/.exec(line);
    if (!match) continue;
    const key = match[1]!;
    let value = match[2]!.trim();
    const quote = value[0];
    if (quote === '"' || quote === "'" || quote === "`") {
      let end = -1;
      for (let i = 1; i < value.length; i++) {
        if (quote === '"' && value[i] === "\\") {
          i++;
          continue;
        }
        if (value[i] === quote) {
          end = i;
          break;
        }
      }
      if (end !== -1) {
        value = value.slice(1, end);
        if (quote === '"') {
          value = value.replace(/\\([nrt"\\])/g, (_, ch: string) =>
            ch === "n" ? "\n" : ch === "r" ? "\r" : ch === "t" ? "\t" : ch,
          );
        }
      }
    } else {
      const comment = value.indexOf("#");
      if (comment !== -1) value = value.slice(0, comment).trim();
    }
    out[key] = value;
  }
  return out;
}

/** Loads `.env` files matching Vite's `loadEnv(mode, envDir, prefixes)` order, with `env` winning. */
export function loadEnv(
  mode: string,
  envDir: string,
  prefixes: string | string[] = "VITE_",
  env: Record<string, string | undefined> = process.env,
): Record<string, string> {
  const list = Array.isArray(prefixes) ? prefixes : [prefixes];
  const matches = (key: string) => list.some((p) => key.startsWith(p));
  const merged: Record<string, string> = {};
  for (const name of [".env", ".env.local", `.env.${mode}`, `.env.${mode}.local`]) {
    const file = join(envDir, name);
    if (!existsSync(file) || !statSync(file).isFile()) continue;
    for (const [k, v] of Object.entries(parseEnvFile(readFileSync(file, "utf8")))) {
      if (matches(k)) merged[k] = v;
    }
  }
  for (const [k, v] of Object.entries(env)) {
    if (v !== undefined && matches(k)) merged[k] = v;
  }
  return merged;
}

/** Which account settings a production build of `root` would miss, read as Vite reads them (.env files, the environment winning). */
export function missingAccountEnv(root: string, env: Record<string, string | undefined> = process.env): string[] {
  const values = loadEnv("production", root, "VITE_SUPABASE_", env);
  return KEYS.filter((k) => !values[k]?.trim());
}

/** Stops a release build that would have no sign-in, unless `--no-account` asks for one. */
export function requireAccountEnv(root: string, flags: Set<string>) {
  if (flags.has("--no-account")) return;
  const missing = missingAccountEnv(root);
  if (!missing.length) return;
  console.error(
    `${missing.join(" and ")} not set (environment or .env): this build would have no sign-in, and guests couldn't sign in.\n` +
      "Set them, or pass --no-account to build without accounts on purpose.",
  );
  process.exit(1);
}
