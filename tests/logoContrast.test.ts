import { describe, expect, test } from "bun:test";
import { backdropLuminance, chooseLogo, clearShare, contrast, DARK_PAGE, logoLook, logoShaped, measureInk, pickLogo, type Ink } from "../src/lib/ui/logoContrast";

type Rgb = [number, number, number];
function pixels(...runs: [n: number, colour: number | Rgb, alpha?: number][]) {
  const out: number[] = [];
  for (const [n, colour, alpha = 255] of runs) {
    const [r, g, b] = typeof colour === "number" ? [colour, colour, colour] : colour;
    for (let i = 0; i < n; i++) out.push(r, g, b, alpha);
  }
  return new Uint8ClampedArray(out);
}
const ink = (...runs: Parameters<typeof pixels>) => measureInk(pixels(...runs)) as Ink;
const dark = backdropLuminance(pixels([200, [40, 34, 30]]), 0.5);
const light = backdropLuminance(pixels([200, [235, 232, 228]]), 0.2);
const black = ink([500, 0]), white = ink([500, 245]);

describe("logoLook & luminance", () => {
  test("classifies silhouette, halos, as-is logos, and empty ink", () => {
    expect(logoLook(ink([400, 10], [600, 0, 0]), dark)).toBe("silhouette");
    expect(logoLook(ink([380, 12], [10, 160], [10, 200, 140], [600, 0, 0]), dark)).toBe("silhouette");
    expect(logoLook(ink([150, 50], [150, 70], [150, 85], [50, 100]), dark)).toBe("silhouette");
    expect(logoLook(ink([880, 6], [120, 245]), dark)).toBe("silhouette");
    expect(logoLook(ink([300, [90, 10, 10]], [300, [10, 20, 80]], [100, [250, 210, 40]], [80, 240]), dark)).toBe("halo-light");
    expect(logoLook(ink([800, 8], [200, 235], [1000, 0, 0]), dark)).not.toBe("silhouette");
    expect(logoLook(ink([500, 225]), light)).toBe("halo-dark");
    for (const [sample, bg] of [
      [ink([500, 240]), dark], [ink([500, 240]), DARK_PAGE], [ink([550, 250], [450, 0]), dark],
      [ink([500, 5]), light], [ink([500, [250, 200, 30]]), dark],
    ] as [Ink, number][]) expect(logoLook(sample, bg)).toBe("as-is");
    expect(measureInk(pixels([500, 0, 0]))).toBeNull();
  });

  test("backdropLuminance and WCAG contrast", () => {
    const w = pixels([10, 255]);
    expect(backdropLuminance(w, 0)).toBeCloseTo(1, 5);
    expect(backdropLuminance(w, 0.7)).toBeLessThan(0.2);
    expect(backdropLuminance(w, 1)).toBeCloseTo(DARK_PAGE, 5);
    expect(backdropLuminance(new Uint8ClampedArray(), 0.5)).toBe(DARK_PAGE);
    expect(contrast(1, 0)).toBeCloseTo(21, 5);
    expect(contrast(0.5, 0.5)).toBe(1);
  });
});

describe("pickLogo, chooseLogo & logo shape (#371)", () => {
  const logos = ["https://media.example.com/en.png", "https://media.example.com/white.png"];
  const urls = ["https://media.example.com/cover.jpg", "https://media.example.com/logo.png"];
  const wordmark = { width: 800, height: 310, clear: clearShare(pixels([600, 0, 0], [400, 245])) };
  const cover = { width: 460, height: 460, clear: clearShare(pixels([1000, 120])) };
  const poster = { width: 460, height: 650, clear: 0.6 };
  const still = { width: 1280, height: 720, clear: clearShare(pixels([1000, 90])) };

  test("pickLogo and chooseLogo prefer readable logos, then treated first, handling unmeasured cases", () => {
    expect(pickLogo([black, white, ink([500, 230])], dark)).toEqual({ index: 1, look: "as-is" });
    expect(pickLogo([white, black], dark)).toEqual({ index: 0, look: "as-is" });
    expect(pickLogo([black, white], light)).toEqual({ index: 0, look: "as-is" });
    expect(pickLogo([black, ink([500, 20])], dark)).toEqual({ index: 0, look: "silhouette" });
    expect(pickLogo([null, black], dark)).toEqual({ index: 1, look: "silhouette" });
    expect(pickLogo([null, white], dark)).toEqual({ index: 1, look: "as-is" });
    expect(pickLogo([null, null], dark)).toBeNull();

    expect(chooseLogo(logos, [black, white], dark)).toEqual({ src: logos[1], look: "as-is" });
    expect(chooseLogo(logos, [black, null], dark)).toEqual({ src: logos[0], look: "silhouette" });
    expect(chooseLogo(logos, [black, null], null)).toEqual({ src: logos[0], look: "silhouette" });
    expect(chooseLogo(logos, [null, null], null)).toBe("unsure");
    expect(chooseLogo(logos.slice(0, 1), [null], DARK_PAGE)).toEqual({ src: logos[0], look: "as-is" });
    expect(chooseLogo(logos.slice(0, 1), [null], dark)).toEqual({ src: logos[0], look: "as-is" });
  });

  test("logoShaped rejects covers/posters/stills and chooseLogo skips non-logo shapes", () => {
    expect(wordmark.clear).toBeCloseTo(0.6);
    expect([logoShaped(wordmark), logoShaped({ width: 600, height: 480, clear: 0.5 }), logoShaped({ ...wordmark, clear: null })]).toEqual([true, true, true]);
    expect([logoShaped(cover), logoShaped({ ...cover, clear: 0.7 }), logoShaped(poster), logoShaped(still), logoShaped({ ...cover, clear: null })]).toEqual([false, false, false, false, false]);
    expect(chooseLogo(urls, [white, black], dark, [cover, wordmark])).toEqual({ src: urls[1], look: "silhouette" });
    expect(chooseLogo(urls, [null, null], dark, [cover, wordmark])).toEqual({ src: urls[1], look: "as-is" });
    expect(chooseLogo(urls.slice(0, 1), [white], dark, [cover])).toBe("none");
    expect(chooseLogo(urls, [white, null], DARK_PAGE, [cover, poster])).toBe("none");
    expect(chooseLogo(urls, [null, white], dark, [null, wordmark])).toEqual({ src: urls[1], look: "as-is" });
  });
});
