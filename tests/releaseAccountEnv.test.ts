import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadEnv, missingAccountEnv } from "../scripts/accountEnv";

const dirs: string[] = [];
function project(files: Record<string, string>) {
  const dir = mkdtempSync(join(tmpdir(), "polar-env-"));
  dirs.push(dir);
  for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
  return dir;
}
// Bun reads the repository's .env into process.env, and Vite's loadEnv reads process.env too:
// without this the test would see the developer's own account settings as the project's.
const KEYS = ["VITE_SUPABASE_URL", "VITE_SUPABASE_PUBLISHABLE_KEY"] as const;
const own: Record<string, string | undefined> = {};
beforeEach(() => {
  for (const k of KEYS) {
    own[k] = process.env[k];
    delete process.env[k];
  }
});
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
  for (const k of KEYS) {
    if (own[k] === undefined) delete process.env[k];
    else process.env[k] = own[k];
  }
});

const env = { PATH: "/usr/bin" };

test("#14: a release without the account settings is caught before it's built", () => {
  expect(missingAccountEnv(project({}), env)).toEqual(["VITE_SUPABASE_URL", "VITE_SUPABASE_PUBLISHABLE_KEY"]);
  expect(missingAccountEnv(project({ ".env": "VITE_SUPABASE_URL=\nVITE_SUPABASE_PUBLISHABLE_KEY=\n" }), env)).toHaveLength(2);
  expect(missingAccountEnv(project({ ".env.local": "VITE_SUPABASE_URL=https://db.example.com\n" }), env)).toEqual(["VITE_SUPABASE_PUBLISHABLE_KEY"]);
});

test("settings from .env files or the environment are enough, as Vite reads them", () => {
  const files = project({ ".env.production.local": "VITE_SUPABASE_URL=https://db.example.com\nVITE_SUPABASE_PUBLISHABLE_KEY=xxx\n" });
  expect(missingAccountEnv(files, env)).toEqual([]);
  const both = { ...env, VITE_SUPABASE_URL: "https://db.example.com", VITE_SUPABASE_PUBLISHABLE_KEY: "xxx" };
  expect(missingAccountEnv(project({}), both)).toEqual([]);
});

test("loadEnv matches Vite precedence, prefix filtering, quotes, and comments", () => {
  const dir = project({
    ".env": '# comment\nVITE_A="from env # keep" # trailing\nVITE_B=base\nOTHER_KEY=ignored\n',
    ".env.local": "export VITE_B='from local'\nVITE_C=local\n",
    ".env.production": "VITE_C=`from prod` # trailing\n",
    ".env.production.local": 'VITE_D="line1\\nline2"\n',
  });
  expect(loadEnv("production", dir, "VITE_", { VITE_B: "from-env", OTHER_KEY: "no" })).toEqual({
    VITE_A: "from env # keep",
    VITE_B: "from-env",
    VITE_C: "from prod",
    VITE_D: "line1\nline2",
  });
});
