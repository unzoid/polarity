/**
 * Runs the Windows setup (desktop/installer/polarity.nsi) for real, with a stand-in for the app. All of its names
 * and places belong to this test, but it does write to the registry of whoever runs it, so it only runs where
 * POLARITY_TEST_SETUP is set, as in ci.yml. It needs rustc, and makensis from POLARITY_NSIS or the network.
 */
import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { makeSetup } from "../scripts/desktopBundle";

const APP = { name: "Setup Test App", id: "test.setup.app", scheme: "setup-test-app", folder: "test.setup.app", program: "setuptest", page: "" };
const MAKER = "setup-test-maker";
const ENTRY = `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\${APP.name}`;
const KEYS = [ENTRY, `HKCU\\Software\\${MAKER}`, `HKCU\\Software\\Classes\\${APP.scheme}`, `HKCU\\Software\\Classes\\Applications\\${APP.program}.exe`];
/** What the app passes when it updates itself, and what the app before it passed too. */
const UPDATE = ["/S", "/UPDATE", "/R", "/ARGS", "--minimized"];

/** Notes each start with its version, and stays open for as many seconds as the file `stay` beside it says. */
const STAND_IN = `#![windows_subsystem = "windows"]
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let own = std::env::current_exe().unwrap();
    let log = std::fs::OpenOptions::new().append(true).create(true).open(env!("LOG")).unwrap();
    std::io::Write::write_all(&mut &log, format!("{} {args:?}\\n", env!("VERSION")).as_bytes()).unwrap();
    let stay = std::fs::read_to_string(own.with_file_name("stay")).ok().and_then(|stay| stay.parse().ok());
    std::thread::sleep(std::time::Duration::from_secs(stay.unwrap_or(0)));
}
`;

// In full, as a shortcut writes it: the folder for temporary files can have a short name, such as RUNNER~1.
const root = realpathSync.native(mkdtempSync(join(tmpdir(), "polarity-setup-")));
const [place, menu, desk, pins, log] = ["place", "menu", "desk", "pins", "log.txt"].map((name) => join(root, name));
const setup = join(root, "setup.exe");
const write = (file: string, text: string) => (mkdirSync(dirname(file), { recursive: true }), writeFileSync(file, text));
const inPlace = (file: string) => readFileSync(join(place, file), "utf8");
const opened = () => (existsSync(log) ? readFileSync(log, "utf8").trim().split("\n") : []);

function registry(...args: string[]): string | undefined {
  const done = spawnSync("reg", args, { encoding: "utf8" });
  return done.status === 0 ? done.stdout : undefined;
}

function powershell(script: string): string {
  return spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).stdout.trim();
}

const link = (file: string, target: string) => powershell(`$s = (New-Object -ComObject WScript.Shell).CreateShortcut('${file}'); $s.TargetPath = '${target}'; $s.Save()`);
/** What a shortcut opens, and the name the taskbar knows its app by. */
const linked = (file: string) =>
  powershell(
    `$s = (New-Object -ComObject WScript.Shell).CreateShortcut('${file}'); $i = (New-Object -ComObject Shell.Application).Namespace('${dirname(file)}').ParseName([IO.Path]::GetFileName('${file}')); "$($s.TargetPath)|$($i.ExtendedProperty('System.AppUserModel.ID'))"`,
  );

async function until(isSo: () => boolean) {
  for (const start = performance.now(); !isSo() && performance.now() - start < 15_000; ) await Bun.sleep(50);
  expect(isSo()).toBe(true);
}

const standIn = (version: string) => join(root, `${version}.exe`);

/** The folder as the setup of the app before this one left it, with something in it that is not ours. */
function installOlder() {
  copyFileSync(standIn("1.0.0"), (mkdirSync(place), join(place, `${APP.program}.exe`)));
  for (const file of ["mpv.exe", "polarity_film.dll", "uninstall.exe", "fonts/OpenDyslexic-Bold.otf", "licenses/Onest/OFL.txt"]) write(join(place, file), "older");
  write(join(place, "Somebody Else/theirs.txt"), "theirs");
  registry("add", `HKCU\\Software\\${MAKER}\\${APP.name}`, "/ve", "/d", place, "/f");
  registry("add", ENTRY, "/v", "DisplayVersion", "/d", "1.0.0", "/f");
  link(join(pins, `${APP.name}.lnk`), join(place, `${APP.program}.exe`));
  link(join(pins, "Other.lnk"), "C:\\Windows\\notepad.exe");
}

describe.skipIf(process.platform !== "win32" || !process.env.POLARITY_TEST_SETUP)("the Windows setup", () => {
  beforeAll(async () => {
    write(join(root, "stand-in.rs"), STAND_IN);
    for (const version of ["1.0.0", "2.0.0"]) {
      const built = spawnSync("rustc", ["-o", standIn(version), join(root, "stand-in.rs")], { env: { ...process.env, LOG: log, VERSION: version }, encoding: "utf8" });
      expect(built.stderr).toBe("");
    }
    const files = join(root, "files");
    for (const file of ["mpv.exe", "polarity_film.dll", "licenses/Polarity.txt", "licenses/mpv/COPYRIGHT.txt"]) write(join(files, file), "newer");
    copyFileSync(standIn("2.0.0"), join(files, `${APP.program}.exe`));
    await makeSetup(files, APP, "2.0.0", setup, { PLACE: place, MAKER, MENU: menu, DESK: desk, PINS: pins }, process.env.POLARITY_NSIS);
  }, 120_000);

  beforeEach(() => {
    for (const path of [place, menu, desk, pins, log]) rmSync(path, { recursive: true, force: true });
    for (const folder of [menu, desk, pins]) mkdirSync(folder);
    for (const key of KEYS) registry("delete", key, "/f");
  });

  afterAll(() => {
    for (const key of KEYS) registry("delete", key, "/f");
    rmSync(root, { recursive: true, force: true });
  });

  test("puts an update in the place of the app before it and opens it", async () => {
    installOlder();
    expect(spawnSync(setup, UPDATE).status).toBe(0);
    await until(() => opened().length > 0);
    expect(opened()).toEqual(["2.0.0 []"]);
    expect(readdirSync(place).sort()).toEqual(["Somebody Else", "licenses", "mpv.exe", "polarity_film.dll", `${APP.program}.exe`, "uninstall.exe"]);
    expect(readdirSync(join(place, "licenses")).sort()).toEqual(["Polarity.txt", "mpv"]);
    expect([inPlace("mpv.exe"), inPlace("Somebody Else/theirs.txt")]).toEqual(["newer", "theirs"]);
    expect(registry("query", ENTRY, "/v", "DisplayVersion")).toContain("2.0.0");
    // The pin of the user stays the pin of the app, and nobody gets shortcuts they removed.
    expect(linked(join(pins, `${APP.name}.lnk`))).toBe(`${join(place, `${APP.program}.exe`)}|${APP.id}`);
    expect(linked(join(pins, "Other.lnk")).toLowerCase()).toBe("c:\\windows\\notepad.exe|");
    expect([readdirSync(menu), readdirSync(desk)]).toEqual([[], []]);
  }, 60_000);

  test("closes an app that stays open", async () => {
    installOlder();
    write(join(place, "stay"), "60");
    const app = spawn(join(place, `${APP.program}.exe`), { stdio: "ignore" });
    await until(() => opened().length === 1);
    const installing = spawn(setup, UPDATE);
    expect(await new Promise((done) => installing.on("exit", done))).toBe(0);
    await until(() => opened().length === 2 && app.exitCode !== null);
    expect(opened()).toEqual(["1.0.0 []", "2.0.0 []"]);
    rmSync(join(place, "stay"));
    spawnSync("taskkill", ["/f", "/im", `${APP.program}.exe`]);
  }, 60_000);

  test("leaves the app as it was when a file can't be replaced", async () => {
    installOlder();
    const held = `$file = [IO.File]::Open('${join(place, "polarity_film.dll")}', 'Open', 'Read', 'Read'); 'held'; Start-Sleep 60`;
    const holding = spawn("powershell", ["-NoProfile", "-Command", held]);
    await new Promise((isHeld) => holding.stdout.once("data", isHeld));
    const { status } = spawnSync(setup, UPDATE);
    holding.kill();
    expect(status).toBe(2);
    await until(() => opened().length > 0);
    expect(opened()).toEqual(["1.0.0 []"]);
    expect(["mpv.exe", "polarity_film.dll", "uninstall.exe"].map(inPlace)).toEqual(["older", "older", "older"]);
    expect(registry("query", ENTRY, "/v", "DisplayVersion")).toContain("1.0.0");
  }, 60_000);

  test("installs anew with shortcuts, and leaves nothing when it is uninstalled", async () => {
    expect(spawnSync(setup, ["/S"]).status).toBe(0);
    expect(opened()).toEqual([]);
    expect(linked(join(menu, `${APP.name}.lnk`))).toBe(`${join(place, `${APP.program}.exe`)}|${APP.id}`);
    expect(registry("query", `HKCU\\Software\\Classes\\${APP.scheme}\\shell\\open\\command`)).toContain(`"${join(place, `${APP.program}.exe`)}" "%1"`);
    // It goes on as a copy of itself.
    spawnSync(join(place, "uninstall.exe"), ["/S"]);
    await until(() => !existsSync(place));
    await until(() => KEYS.every((key) => registry("query", key) === undefined));
    expect(opened()).toEqual(['2.0.0 ["--forget"]']);
    expect(readdirSync(menu)).toEqual([]);
  }, 60_000);
});
