import { afterAll, beforeAll, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { createKeychainStorage, type KeychainDeps } from "../src/lib/platform/keychain";

const warn = console.warn;
beforeAll(() => void (console.warn = () => {}));
afterAll(() => void (console.warn = warn));

function setup(opts: { shell?: boolean; keychain?: "ok" | "unsupported" | "other" } = {}) {
  const kept = new Map<string, string>(), local = memoryStorage(), calls: string[] = [];
  let mode = opts.keychain ?? "ok";
  const call: KeychainDeps["call"] = async <T>(command: string, args: Record<string, unknown>) => {
    calls.push(command);
    if (mode !== "ok") throw { code: mode, message: `keychain ${mode}` };
    const name = String(args.name);
    if (command === "keychain_get") return (kept.get(name) ?? null) as T;
    if (command === "keychain_set") kept.set(name, String(args.value));
    if (command === "keychain_delete") kept.delete(name);
    return undefined as T;
  };
  const make = (shell = opts.shell ?? true) => createKeychainStorage({ call, shell, local });
  return { storage: make(), make, kept, local: local.m, calls, setMode: (m: typeof mode) => (mode = m) };
}

test("stores in keychain, migrates webview copies (preferring newer local), and caches reads", async () => {
  const a = setup();
  await a.storage.setItem("polar.auth", "{session}");
  expect([a.kept.get("polar.auth"), a.local.size, await a.storage.getItem("polar.auth")]).toEqual(["{session}", 0, "{session}"]);

  const b = setup();
  b.local.set("polar.auth", "{old}");
  expect([await b.storage.getItem("polar.auth"), b.kept.get("polar.auth"), b.local.has("polar.auth")]).toEqual(["{old}", "{old}", false]);

  const c = setup();
  c.kept.set("polar.auth", "{stale}");
  c.local.set("polar.auth", "{newer}");
  expect([await c.storage.getItem("polar.auth"), c.kept.get("polar.auth"), c.local.has("polar.auth")]).toEqual(["{newer}", "{newer}", false]);

  const d = setup();
  d.kept.set("polar.auth", "{s}");
  await d.storage.getItem("polar.auth");
  await d.storage.getItem("polar.auth");
  expect([await d.storage.getItem("polar.auth-code-verifier"), await d.storage.getItem("polar.auth-code-verifier")]).toEqual([null, null]);
  expect(d.calls).toEqual(["keychain_get", "keychain_get"]);
});

test("handles unsupported/failing keychain, recovery on restart, sign-out, non-shell, concurrency, and absent deletes", async () => {
  const u = setup({ keychain: "unsupported" });
  await u.storage.setItem("polar.auth", "{s}");
  expect(u.local.get("polar.auth")).toBe("{s}");
  await u.storage.setItem("polar.auth", "{s2}");
  await u.storage.removeItem("polar.auth");
  expect([u.local.has("polar.auth"), u.calls]).toEqual([false, ["keychain_set"]]);

  const r = setup({ keychain: "other" });
  await r.storage.setItem("polar.auth", "{s}");
  expect(r.local.get("polar.auth")).toBe("{s}");
  r.setMode("ok");
  const next = r.make(true);
  expect([await next.getItem("polar.auth"), r.kept.get("polar.auth"), r.local.has("polar.auth")]).toEqual(["{s}", "{s}", false]);

  const out = setup();
  await out.storage.setItem("polar.auth", "{s}");
  out.local.set("polar.auth", "{left}");
  await out.storage.removeItem("polar.auth");
  expect([out.kept.has("polar.auth"), out.local.has("polar.auth"), await out.storage.getItem("polar.auth")]).toEqual([false, false, null]);

  const web = setup({ shell: false });
  web.local.set("polar.auth", "{s}");
  expect(await web.storage.getItem("polar.auth")).toBe("{s}");
  await web.storage.setItem("polar.auth", "{t}");
  expect([web.local.get("polar.auth"), web.calls]).toEqual(["{t}", []]);

  let resolveGet!: (v: string | null) => void;
  const calls: string[] = [];
  const conc = createKeychainStorage({
    shell: true,
    call: <T>(command: string) => (calls.push(command), new Promise<T>((res) => { resolveGet = (v) => res(v as T); })),
    local: memoryStorage(),
  });
  const reads = Promise.all([conc.getItem("polar.auth"), conc.getItem("polar.auth"), conc.getItem("polar.auth")]);
  resolveGet("{session}");
  expect(await reads).toEqual(["{session}", "{session}", "{session}"]);
  expect(calls).toEqual(["keychain_get"]);

  const abs = setup();
  expect(await abs.storage.getItem("polar.auth-code-verifier")).toBeNull();
  await abs.storage.removeItem("polar.auth-code-verifier");
  expect(abs.calls).toEqual(["keychain_get"]);
});
