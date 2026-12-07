import { afterEach, beforeEach, expect, spyOn, test } from "bun:test";
import { TitleLogo } from "../../src/components/TitleLogo";
import { LOGO_SPOTS } from "../../src/lib/ui";
import { render, stubTauriInvoke, waitFor } from "./render";

const BLACK = "https://media.example.com/black.png";
const WHITE = "https://media.example.com/white.png";
const BACKDROP = "https://media.example.com/backdrop.jpg";
const COVER = "https://media.example.com/cover.jpg";
const DARK = "https://media.example.com/no-cors-logo.png";

let shades: Record<string, number> = {};
let sizes: Record<string, [number, number]> = {};
let opaque = new Set<string>([BACKDROP]);
let plainOnly = new Set<string>();
const realImage = globalThis.Image;
const realGetContext = HTMLCanvasElement.prototype.getContext;

class FakeImage {
  crossOrigin = "";
  decoding = "";
  naturalWidth = 400;
  naturalHeight = 100;
  onload?: () => void;
  onerror?: () => void;
  shade?: number;
  key = "";
  set src(url: string) {
    const key = url.replace("?tone=1", "");
    this.key = key;
    [this.naturalWidth, this.naturalHeight] = sizes[key] ?? [400, 100];
    const loads = key in shades && (!this.crossOrigin || !plainOnly.has(key));
    setTimeout(() => (loads ? ((this.shade = shades[key]), this.onload?.()) : this.onerror?.()));
  }
}

beforeEach(() => {
  (globalThis as { Image: unknown }).Image = FakeImage;
  HTMLCanvasElement.prototype.getContext = function () {
    let shade = 0;
    let clear = false;
    return {
      drawImage: (img: FakeImage) => ((shade = img.shade ?? 0), (clear = !opaque.has(img.key))),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        data: new Uint8ClampedArray(w * h * 4).map((_, i) => (i % 4 === 3 ? (clear && (i >> 2) % 2 ? 0 : 255) : shade)),
      }),
    };
  } as unknown as typeof realGetContext;
});

afterEach(() => {
  (globalThis as { Image: unknown }).Image = realImage;
  HTMLCanvasElement.prototype.getContext = realGetContext;
  shades = {};
  sizes = {};
  opaque = new Set([BACKDROP]);
  plainOnly = new Set();
});

function appReads(shade: number | null, asked: string[]) {
  const [realCreate, realRevoke] = [URL.createObjectURL, URL.revokeObjectURL];
  const restoreInvoke = stubTauriInvoke(async (cmd, args: { url: string }) => {
    if (cmd !== "picture_bytes") throw { code: "unsupported", message: cmd };
    asked.push(args.url);
    if (shade === null) throw { code: "upstream", message: "HTTP 403" };
    return new ArrayBuffer(8);
  });
  URL.createObjectURL = () => ((shades["blob:app-read"] = shade ?? 0), "blob:app-read");
  URL.revokeObjectURL = () => {};
  return () => {
    restoreInvoke();
    URL.createObjectURL = realCreate;
    URL.revokeObjectURL = realRevoke;
  };
}

test("TitleLogo: picks readable logo over backdrop, and lone black logo becomes silhouette (#215, #371)", async () => {
  shades = { [BLACK]: 0, [WHITE]: 245, [BACKDROP]: 30 };
  const a = await render(<TitleLogo src={BLACK} logos={[BLACK, WHITE]} backdrop={BACKDROP} spot={LOGO_SPOTS.hero} alt="A Show" />);
  expect(a.container.querySelector("img")?.getAttribute("src")).toBe(BLACK);
  expect(a.container.querySelector("img")?.hasAttribute("data-logo-pending")).toBe(true);
  await waitFor(() => !a.container.querySelector("img")?.hasAttribute("data-logo-pending"));
  expect(a.container.querySelector("img")?.getAttribute("src")).toBe(WHITE);
  expect(a.container.querySelector("img")?.dataset.logoLook).toBeUndefined();
  await a.unmount();

  const b = await render(<TitleLogo src={BLACK} alt="A Show" />);
  await waitFor(() => !b.container.querySelector("img")?.hasAttribute("data-logo-pending"));
  expect(b.container.querySelector("img")?.dataset.logoLook).toBe("silhouette");
});

test("TitleLogo: square cover is skipped for next logo; unmeasurable or bad-shape logos fail to caller (#371)", async () => {
  shades = { [COVER]: 245, [BLACK]: 0, [BACKDROP]: 40 };
  sizes = { [COVER]: [460, 460] };
  opaque = new Set([BACKDROP, COVER]);
  const a = await render(<TitleLogo src={COVER} logos={[COVER, BLACK]} backdrop={BACKDROP} spot={LOGO_SPOTS.detail} alt="A Show" />);
  await waitFor(() => !a.container.querySelector("img")?.hasAttribute("data-logo-pending"));
  expect(a.container.querySelector("img")?.getAttribute("src")).toBe(BLACK);
  expect(a.container.querySelector("img")?.hasAttribute("data-logo-pending")).toBe(false);
  await a.unmount();

  for (const [src, backdrop, sz, noCors] of [
    ["https://media.example.com/refused.png", "https://media.example.com/refused.jpg", undefined, false],
    [COVER, BACKDROP, [460, 650] as [number, number], false],
    [COVER, BACKDROP, [460, 460] as [number, number], true],
  ] as const) {
    if (sz) sizes = { [COVER]: [...sz] };
    plainOnly = noCors ? new Set([COVER]) : new Set();
    let failed = 0;
    const v = await render(<TitleLogo src={src} backdrop={backdrop} spot={LOGO_SPOTS.detail} alt="A Show" onFail={() => failed++} />);
    if (!sz) expect(v.container.querySelector("img")).not.toBeNull();
    await waitFor(() => failed > 0);
    expect(failed).toBe(1);
    expect(v.container.querySelector("img")).toBeNull();
    await v.unmount();
  }
});

test("TitleLogo: dark no-CORS logo is measured through app; unreadable one logs host only (#354)", async () => {
  const warn = spyOn(console, "warn").mockImplementation(() => {});
  const asked: string[] = [];
  shades = { [DARK]: 0 };
  plainOnly = new Set([DARK]);
  let restore = appReads(0, asked);
  try {
    const a = await render(<TitleLogo src={DARK} alt="A Show" />);
    await waitFor(() => !a.container.querySelector("img")?.hasAttribute("data-logo-pending"));
    expect(asked).toEqual([`${DARK}?tone=1`]);
    expect(a.container.querySelector("img")?.getAttribute("src")).toBe(DARK);
    expect(a.container.querySelector("img")?.dataset.logoLook).toBe("silhouette");
    expect(warn).not.toHaveBeenCalled();
    await a.unmount();
    restore();

    const logo = "https://pictures.example.org/tt0000000/logo.png";
    shades = { [logo]: 0 };
    plainOnly = new Set([logo]);
    restore = appReads(null, []);
    const b = await render(<TitleLogo src={logo} alt="A Show" />);
    await waitFor(() => !b.container.querySelector("img")?.hasAttribute("data-logo-pending"));
    expect(b.container.querySelector("img")?.getAttribute("src")).toBe(logo);
    const said = warn.mock.calls.map((c) => String(c[0]));
    expect(said).toEqual(["TitleLogo: couldn't measure the logo from pictures.example.org; it's drawn without the contrast check"]);
    expect(said.join(" ")).not.toContain("tt0000000");
  } finally {
    warn.mockRestore();
    restore();
  }
});

test("TitleLogo: non-image app answer or createObjectURL failure counts as unmeasured, never an error (#354)", async () => {
  const logo = "https://pictures.example.org/odd-answer.png";
  const srcs = [`${logo}?null`, `${logo}?bytes`];
  shades = { [srcs[0]!]: 0, [srcs[1]!]: 0 };
  plainOnly = new Set(srcs);
  const realCreate = URL.createObjectURL;
  const warn = spyOn(console, "warn").mockImplementation(() => {});
  let restoreInvoke: (() => void) | undefined;
  try {
    for (const answer of [null, new ArrayBuffer(8)]) {
      restoreInvoke?.();
      restoreInvoke = stubTauriInvoke(async () => answer);
      URL.createObjectURL = () => {
        throw new TypeError("createObjectURL expects a Blob object");
      };
      const src = `${logo}?${answer ? "bytes" : "null"}`;
      const { container, unmount } = await render(<TitleLogo src={src} alt="A Show" />);
      await waitFor(() => !container.querySelector("img")?.hasAttribute("data-logo-pending"));
      expect(container.querySelector("img")?.getAttribute("src")).toBe(src);
      await unmount();
    }
  } finally {
    warn.mockRestore();
    restoreInvoke?.();
    URL.createObjectURL = realCreate;
  }
});
