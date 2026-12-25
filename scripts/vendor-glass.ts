// Refreshes desktop/vendor/glass from a checkout of GPUI Glass, the library of the desktop app's
// controls, and of the changed GPUI inside it. Its working tree is taken as it is.
//
//   bun scripts/vendor-glass.ts <folder of the checkout>
//
// Only what the app is built from goes along: no tests, benchmarks, examples or pictures.
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

const from = process.argv[2];
if (!from || !existsSync(join(from, "crates", "uiui"))) {
  console.error("usage: bun scripts/vendor-glass.ts <folder of a GPUI Glass checkout>");
  process.exit(1);
}
const to = join(import.meta.dir, "..", "desktop", "vendor", "glass");

const LEFT_OUT = new Set(["benches", "docs", "examples", "target", "test_fonts", "tests"]);
const text = (path: string) => readFileSync(path, "utf8").replaceAll("\r\n", "\n");

/** A manifest without the tables of what was left out. */
export const slimManifest = (manifest: string) =>
  manifest
    .replace(/^\[\[(?:bench|example|test)\]\]\n(?:[^[\n].*\n)*\n*/gm, "")
    .replace(/^ *"crates\/gpui_visual_tests",\n/m, "")
    .replace(/\n+$/, "\n");

function copyCrate(source: string, target: string) {
  mkdirSync(target, { recursive: true });
  for (const entry of readdirSync(source, { withFileTypes: true })) {
    const [old, own] = [join(source, entry.name), join(target, entry.name)];
    if (LEFT_OUT.has(entry.name) || entry.name === "AGENTS.md") continue;
    if (entry.name === "Cargo.toml") writeFileSync(own, slimManifest(text(old)));
    else if (existsSync(join(old, "Cargo.toml"))) copyCrate(old, own);
    else cpSync(old, own, { recursive: true });
  }
}

rmSync(to, { recursive: true, force: true });
mkdirSync(to, { recursive: true });
for (const file of ["Cargo.toml", "LICENSE", "LICENSE-UiUi"]) writeFileSync(join(to, file), text(join(from, file)));
for (const name of ["uiui", "uiui_render", "uiui_shaders"]) copyCrate(join(from, "crates", name), join(to, "crates", name));

const [gpui, ownGpui] = [join(from, "vendor", "gpui"), join(to, "vendor", "gpui")];
mkdirSync(ownGpui, { recursive: true });
writeFileSync(join(ownGpui, "Cargo.toml"), slimManifest(text(join(gpui, "Cargo.toml"))));
writeFileSync(join(ownGpui, "LICENSE-APACHE"), text(join(gpui, "LICENSE-APACHE")));
for (const name of readdirSync(join(gpui, "crates"))) {
  if (name !== "gpui_visual_tests") copyCrate(join(gpui, "crates", name), join(ownGpui, "crates", name));
}
console.log(`${basename(from)} is in desktop/vendor/glass`);
