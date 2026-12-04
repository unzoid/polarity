import { expect, test } from "bun:test";
import { settle } from "./helpers/stubs";
import { confirmAddon, dismissAddonOffer, getAddonOffer, offerAddon, type OfferDeps } from "../src/lib/deepLink/addonOffer";
import { STREMIO_NOTES, isLocalHost, openStremioLink, parseStremioLink, type StremioOpen } from "../src/lib/deepLink/stremio";

test("parseStremioLink handles install links, local hosts, title links, and rejects invalid inputs", () => {
  expect(parseStremioLink("stremio://addon.example.com/manifest.json")).toEqual({ kind: "addon", manifestUrl: "https://addon.example.com/manifest.json" });
  expect(parseStremioLink("stremio://addon.example.com/c0nf1g%3D/manifest.json")).toEqual({ kind: "addon", manifestUrl: "https://addon.example.com/c0nf1g%3D/manifest.json" });
  expect(parseStremioLink("  stremio://addon.example.com:8443/a/manifest.json?lang=en ")).toEqual({ kind: "addon", manifestUrl: "https://addon.example.com:8443/a/manifest.json?lang=en" });
  for (const bad of [
    "stremio://addon.example.com/", "stremio://addon.example.com/manifest.json.exe",
    "stremio://user:TOKEN@addon.example.com/manifest.json", "stremio://addon.example.com/manifest.json#x",
    "stremio:///manifest.json", "stremio://",
  ]) expect(parseStremioLink(bad)).toEqual({ kind: "unknown" });

  for (const host of [
    "localhost:7000", "127.0.0.1:7000", "192.168.1.20", "10.0.0.5", "172.20.1.1", "[::1]:7000", "[fd00::1]",
    "nas.local", "addon", "169.254.1.1", "localhost.", "nas.local.", "addon.", "[::127.0.0.1]",
    "[::ffff:192.168.1.20]", "[64:ff9b::a00:5]", "127.1", "0x7f.1", "0",
  ]) expect(parseStremioLink(`stremio://${host}/manifest.json`)).toEqual({ kind: "unknown", local: true });
  for (const pub of ["addon.example.com", "addon.example.com.", "2001:db8::1", "172.32.0.1", "203.0.113.9"]) {
    expect(isLocalHost(pub)).toBe(false);
  }

  expect(parseStremioLink("stremio:///detail/movie/tt0000000")).toEqual({ kind: "title", type: "movie", id: "tt0000000" });
  expect(parseStremioLink("stremio://detail/series/tt0000000")).toEqual({ kind: "title", type: "series", id: "tt0000000" });
  expect(parseStremioLink("stremio:///detail/series/tt0000000/tt0000000%3A1%3A2")).toEqual({ kind: "title", type: "series", id: "tt0000000", videoId: "tt0000000:1:2" });
  expect(parseStremioLink("stremio:///detail/series/kitsu:42/kitsu:42:3")).toEqual({ kind: "title", type: "series", id: "kitsu:42", videoId: "kitsu:42:3" });
  expect(parseStremioLink("stremio:///detail/movie/tt0000000/tt0000000")).toEqual({ kind: "title", type: "movie", id: "tt0000000" });
  expect(parseStremioLink("stremio:///detail/series/tt0000000/tt0000001:1:2")).toEqual({ kind: "title", type: "series", id: "tt0000000" });
  for (const bad of [
    "stremio:///detail/channel/tt0000000", "stremio:///detail/movie/file:abc", "stremio:///detail/movie/tt0000000/x/y",
    "stremio:///detail/movie/%E0%A4%A", "stremio:///detail/movie/tt0000000?autoplay=1", "stremio:///search?q=x", "stremio:///board",
  ]) expect(parseStremioLink(bad)).toEqual({ kind: "unknown" });
  expect(parseStremioLink("polarity://title/movie/tt0000000")).toBeNull();
  expect(parseStremioLink("https://addon.example.com/manifest.json")).toBeNull();
});

test("openStremioLink dispatches enabled links and blocks when disabled", () => {
  const opener = (enabled: boolean) => {
    const did: string[] = [];
    const to: StremioOpen = {
      enabled,
      openTitle: (type, id, videoId) => did.push(`title ${type} ${id} ${videoId ?? ""}`.trim()),
      home: (note) => did.push(`home ${note}`),
      offerAddon: (url) => did.push(`offer ${url}`),
    };
    return { did, to };
  };
  const on = opener(true);
  expect(openStremioLink("stremio://addon.example.com/manifest.json", on.to)).toBe(true);
  openStremioLink("stremio:///detail/series/tt0000000/tt0000000:1:2", on.to);
  openStremioLink("stremio:///board", on.to);
  openStremioLink("stremio://localhost:7000/manifest.json", on.to);
  expect(on.did).toEqual([
    "offer https://addon.example.com/manifest.json", "title series tt0000000 tt0000000:1:2",
    `home ${STREMIO_NOTES.unknown}`, `home ${STREMIO_NOTES.local}`,
  ]);
  expect(openStremioLink("polarity://title/movie/tt0000000", on.to)).toBe(false);

  const off = opener(false);
  openStremioLink("stremio://addon.example.com/manifest.json", off.to);
  openStremioLink("stremio:///detail/movie/tt0000000", off.to);
  expect(off.did).toEqual([`home ${STREMIO_NOTES.off}`, `home ${STREMIO_NOTES.off}`]);
});

function fakeDeps(fail = false) {
  const installed: string[] = [];
  const deps: OfferDeps = {
    preview: async () => (fail ? Promise.reject({ message: "network: error sending request" }) : { name: "Linked Add-on", description: "An add-on." }),
    install: async (url) => void installed.push(url),
  };
  return { installed, deps };
}

test("addon offer lifecycle: confirm, cancel, truncate, supersede, and error", async () => {
  const { installed, deps } = fakeDeps();
  offerAddon("https://addon.example.com/manifest.json", deps);
  expect(getAddonOffer()?.step).toBe("loading");
  expect(await confirmAddon(getAddonOffer()?.id ?? 0, deps)).toBeNull();
  await settle();
  expect(getAddonOffer()).toMatchObject({ step: "confirm", name: "Linked Add-on", description: "An add-on.", manifestUrl: "https://addon.example.com/manifest.json" });
  expect(installed).toEqual([]);

  dismissAddonOffer();
  expect(getAddonOffer()).toBeNull();
  expect(await confirmAddon(getAddonOffer()?.id ?? 0, deps)).toBeNull();
  expect(installed).toEqual([]);

  offerAddon("https://addon.example.com/manifest.json", deps);
  await settle();
  expect(await confirmAddon(getAddonOffer()?.id ?? 0, deps)).toBe("Linked Add-on");
  expect(installed).toEqual(["https://addon.example.com/manifest.json"]);
  expect(getAddonOffer()).toBeNull();

  offerAddon("https://addon.example.com/manifest.json", { preview: async () => ({ name: "N".repeat(300), description: "d ".repeat(2000) }), install: async () => {} });
  await settle();
  const shown = getAddonOffer();
  expect(shown?.step).toBe("confirm");
  if (shown?.step === "confirm") {
    expect(shown.name.length).toBeLessThanOrEqual(80);
    expect(shown.description!.length).toBeLessThanOrEqual(500);
    expect(shown.name.endsWith("…")).toBe(true);
  }
  dismissAddonOffer();

  offerAddon("https://one.example.com/manifest.json", deps);
  offerAddon("https://two.example.com/manifest.json", deps);
  await settle();
  expect(getAddonOffer()).toMatchObject({ step: "confirm", manifestUrl: "https://two.example.com/manifest.json" });
  dismissAddonOffer();

  offerAddon("https://one.example.com/manifest.json", deps);
  await settle();
  const pressed = getAddonOffer()!.id;
  offerAddon("https://two.example.com/manifest.json", deps);
  await settle();
  expect(await confirmAddon(pressed, deps)).toBeNull();
  expect(getAddonOffer()).toMatchObject({ step: "confirm", manifestUrl: "https://two.example.com/manifest.json" });
  dismissAddonOffer();

  const broken = fakeDeps(true);
  offerAddon("https://addon.example.com/manifest.json", broken.deps);
  await settle();
  expect(getAddonOffer()).toMatchObject({ step: "error", error: "network: error sending request" });
  expect(await confirmAddon(getAddonOffer()?.id ?? 0, broken.deps)).toBeNull();
  expect(broken.installed).toEqual([]);
  dismissAddonOffer();
});
