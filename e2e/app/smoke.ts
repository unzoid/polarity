/**
 * Smoke test of the built Tauri app via tauri-driver (docs/testing.md).
 * Usage: bunx tauri build --debug --no-bundle && bun e2e/app/smoke.ts
 */
import { spawn, type ChildProcess } from "node:child_process";
import { mkdtempSync, readdirSync, readlinkSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const windows = process.platform === "win32", PORT = 4444, BASE = `http://127.0.0.1:${PORT}`, ELEMENT = "element-6066-11e4-a52e-4f735466cecf";
const app = resolve(process.env.POLAR_APP ?? join("target", "debug", windows ? "polar.exe" : "polar"));
const TITLE = { id: "tt9999990", type: "movie", name: "Polar Smoke Test" };
type Ref = { [ELEMENT]: string };
const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));

if (windows && !process.env.CI && !process.env.POLAR_E2E_APP_OK) {
  console.error("On Windows this writes into your own Polarity profile; set POLAR_E2E_APP_OK=1 to run it anyway.");
  process.exit(2);
}

async function wd<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(BASE + path, {
    method, headers: { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body), signal: AbortSignal.timeout(60_000),
  });
  const json = (await res.json()) as { value: T & { error?: string; message?: string } };
  if (!res.ok) throw new Error(`${method} ${path}: ${json.value?.error ?? res.status} ${json.value?.message ?? ""}`);
  return json.value;
}

async function until<T>(what: string, probe: () => Promise<T | null | undefined | false>, ms = 30_000): Promise<T> {
  const end = Date.now() + ms;
  let last: unknown;
  while (Date.now() < end) {
    try { const v = await probe(); if (v) return v; } catch (e) { last = e; }
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`timed out waiting for ${what}${last ? ` (${last})` : ""}`);
}

class Session {
  constructor(readonly id: string) {}
  static async start() {
    const v = await wd<{ sessionId: string }>("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: app } } } });
    return new Session(v.sessionId);
  }
  run<T>(script: string, ...args: unknown[]) { return wd<T>("POST", `/session/${this.id}/execute/sync`, { script, args }); }
  async invoke<T>(cmd: string, args: Record<string, unknown> = {}) {
    const r = await wd<{ ok?: T; err?: string }>("POST", `/session/${this.id}/execute/async`, {
      script: `const done = arguments[arguments.length - 1];
        window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then((v) => done({ ok: v }), (e) => done({ err: String(e?.message ?? JSON.stringify(e)) }));`,
      args: [cmd, args],
    });
    if (r.err !== undefined) throw new Error(`${cmd}: ${r.err}`);
    return r.ok as T;
  }
  find(selector: string, text?: string) {
    return this.run<Ref | null>(
      `const [sel, text] = arguments;
       const want = text?.toLowerCase();
       return [...document.querySelectorAll(sel)].find((el) => {
         if (el.closest("[inert]")) return false;
         if (want == null) return true;
         const own = (el.getAttribute("aria-label") || el.textContent || "").trim().toLowerCase();
         return own.startsWith(want) || (el.closest("label")?.textContent || "").trim().toLowerCase().startsWith(want);
       }) ?? null;`,
      selector, text ?? null,
    );
  }
  async click(what: string, selector: string, text?: string) { await this.press(what, await until(what, () => this.find(selector, text))); }
  async press(what: string, el: Ref) {
    try { await wd("POST", `/session/${this.id}/element/${el[ELEMENT]}/click`, {}); }
    catch (e) {
      if (!(e instanceof Error) || !e.message.includes("intercepted")) throw e;
      console.log(`::warning::clicking ${what} was intercepted, so it was clicked from the page: ${await this.covering(el)}`);
      await this.run("arguments[0].click()", el);
    }
  }
  covering(el: Ref) {
    return wd<string>("POST", `/session/${this.id}/execute/async`, {
      script: `const [el, done] = arguments;
        const describe = (n) => n ? n.tagName.toLowerCase() + (n.id ? "#" + n.id : "") + (n.className && typeof n.className === "string" ? "." + n.className.trim().split(/\\s+/).join(".") : "")
          + [...n.attributes].filter((a) => a.name.startsWith("data-") || a.name === "aria-label" || a.name === "role").map((a) => "[" + a.name + (a.value ? "=" + a.value : "") + "]").join("") : "nothing";
        const r = el.getBoundingClientRect(), top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        const animations = document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => (a.effect?.target ? describe(a.effect.target) : "?") + " " + a.playState).slice(0, 5);
        let frames = 0; const count = () => { if (++frames < 3) requestAnimationFrame(count); }; requestAnimationFrame(count);
        setTimeout(() => done("at " + Math.round(r.left + r.width / 2) + "," + Math.round(r.top + r.height / 2) + " in " + innerWidth + "x" + innerHeight
          + ": " + (top === el || el.contains(top) ? "the element itself" : describe(top) + (top?.parentElement ? " in " + describe(top.parentElement) : ""))
          + "; body pointer-events " + getComputedStyle(document.body).pointerEvents + "; animations [" + animations.join(", ") + "]; " + document.visibilityState + ", " + frames + " frames in 500 ms"), 500);`,
      args: [el],
    }).catch((e) => `(couldn't tell: ${errMsg(e)})`);
  }
  checked(el: Ref) { return this.run<boolean>('const el = arguments[0]; return el.checked ?? el.getAttribute("aria-checked") === "true"', el); }
  answers() { return wd("GET", `/session/${this.id}/title`).then(() => true, () => false); }
  async quit() {
    const close = await until("the window's Close button", () => this.find(".window-controls button[aria-label=Close]"));
    const gone = async () => (running() ?? (await this.answers())) === false;
    const said: string[] = [];
    const tries: [string, () => Promise<unknown>][] = [
      ["clicked", () => wd("POST", `/session/${this.id}/element/${close[ELEMENT]}/click`, {}).catch(async (e) => { throw new Error(`${errMsg(e)} (over it: ${await this.covering(close)})`); })],
      ["clicked from the page", () => this.run("arguments[0].click()", close)],
      ["closed through the bridge", () => this.invoke("plugin:window|close", { label: "main" })],
    ];
    for (const [how, act] of tries) {
      await act().then(() => said.push(`${how}: ok`), (e) => said.push(`${how}: ${errMsg(e)}`));
      if (await until("the app to quit", gone, 10_000).catch(() => false)) {
        if (how !== tries[0][0]) console.log(`::warning::the Close button didn't quit the app; it quit once ${how} (${said.join("; ")})`);
        await wd("DELETE", `/session/${this.id}`).catch(() => {});
        return;
      }
    }
    const proc = running();
    throw new Error(`timed out waiting for the app to quit (${said.join("; ")}; ${proc === null ? "" : `process ${proc ? "running" : "gone"}, `}window ${(await this.answers()) ? "answering" : "gone"})`);
  }
}

function running(): boolean | null {
  if (process.platform !== "linux") return null;
  const exe = realpathSync(app);
  for (const pid of readdirSync("/proc")) {
    if (!/^\d+$/.test(pid)) continue;
    try { if (readlinkSync(`/proc/${pid}/exe`) === exe) return true; } catch {}
  }
  return false;
}

const NAV = "nav[aria-label=Sections], nav[aria-label=Primary]";

async function enter(s: Session) {
  await until("the first screen", () => s.find(`${NAV}, button`, "Continue without an account").then((el) => el ?? s.find(NAV)));
  if (await s.find("button", "Continue without an account")) await s.click("Continue without an account", "button", "Continue without an account");
  await until("the navigation bar", () => s.find(NAV));
}

async function skipIntros(s: Session) {
  await s.click("the profile menu", ".dk-nav .dk-profile-btn, [aria-label^='Profile:']");
  await s.press(
    "Settings in the menu",
    await until("Settings in the menu", () => s.find(".dk-profiles button", "App Settings").then((el) => el ?? s.find("[role=menuitem]", "Settings"))),
  );
  const sw = await until("the Skip intros switch", () => s.find("[role=switch]", "Skip intros"));
  const close = async () => {
    await s.click("Close settings", "[aria-label='Close settings']");
    if (!(await until("Settings to close", () => s.run<boolean>("return !document.querySelector('.t3s-backdrop')"), 5_000).catch(() => false))) {
      const nav = await s.find(NAV);
      console.log(`::warning::Settings was still on the page 5 s after closing it${nav ? ` (over the navigation bar: ${await s.covering(nav)})` : ""}`);
    }
  };
  return { sw, checked: () => s.checked(sw), close };
}

const data = windows ? null : mkdtempSync(join(tmpdir(), "polar-e2e-app-"));
const env = data ? { ...process.env, XDG_DATA_HOME: join(data, "data"), XDG_CONFIG_HOME: join(data, "config"), XDG_CACHE_HOME: join(data, "cache") } : process.env;
const driver: ChildProcess = spawn(process.env.TAURI_DRIVER ?? "tauri-driver", ["--port", String(PORT)], { env, stdio: ["ignore", "inherit", "inherit"] });
const step = (s: string) => console.log(`- ${s}`);

try {
  await until("tauri-driver", () => fetch(`${BASE}/status`).then((r) => r.ok), 20_000);
  let s = await Session.start();
  step("the app opened");
  await enter(s);
  step("in without an account");
  const first = await skipIntros(s);
  if (await first.checked()) throw new Error("Skip intros is on in a fresh profile");
  await s.press("the Skip intros switch", first.sw);
  await until("Skip intros to turn on", () => first.checked(), 5_000);
  await first.close();
  step("Skip intros turned on");
  if (!(await s.invoke<boolean>("library_toggle", { item: TITLE }))) throw new Error("library_toggle removed the title instead of adding it");
  step("a title added to the Library");
  await s.quit();
  step("quit");

  s = await Session.start();
  step("the app opened again");
  await enter(s);
  const again = await skipIntros(s);
  if (!(await again.checked())) throw new Error("Skip intros was off after a restart");
  await again.close();
  step("Skip intros still on");
  const library = await s.invoke<{ id: string }[]>("library_list");
  if (!library.some((i) => i.id === TITLE.id)) throw new Error(`the Library lost the title: ${JSON.stringify(library.map((i) => i.id))}`);
  await s.click("Library in the navigation bar", "nav[aria-label=Sections] button, nav[aria-label=Primary] button", "Library");
  await until("the title on the Library page", () => s.run<boolean>("return document.body.innerText.includes(arguments[0])", TITLE.name));
  step("the title still in the Library");
  await s.quit();
  console.log("smoke test passed");
} catch (e) {
  console.error(`smoke test failed: ${errMsg(e)}`);
  process.exitCode = 1;
} finally {
  driver.kill();
  if (data) rmSync(data, { recursive: true, force: true });
}
