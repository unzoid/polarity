import "./storageStub";
import { describe, expect, test } from "bun:test";
import { bakedFilter } from "../src/components/AmbientWash";
import { toneUrl } from "../src/components/TitleLogo";
import { uiFontOf } from "../src/lib/settings/fonts";
import { mediumOffset, restingDetent } from "../src/lib/ui/detents";
import { trapTarget } from "../src/lib/ui/layer";
import { isFresh, metacriticTone, scoreTone } from "../src/lib/ui/score";
import { upNextMove } from "../src/lib/ui/shelfScroll";
import { systemBackAction } from "../src/lib/ui/systemBack";
import { glideAt, GLIDE_MS } from "../src/lib/ui/useFoldSnap";

describe("UI primitives", () => {
  test("uiFontOf, score tones, bakedFilter (#36), and toneUrl", () => {
    for (const f of ["polarity", "inter", "system", "testsans"] as const) expect(uiFontOf(f)).toBe(f);
    for (const old of ["instrument", "hanken", "onest", "mona", "opendyslexic", "netflix", undefined]) expect(uiFontOf(old)).toBe("polarity");

    expect([7, 6.9, 5, 4.9].map(scoreTone)).toEqual(["good", "mid", "mid", "low"]);
    expect([61, 60, 40, 39].map(metacriticTone)).toEqual(["good", "mid", "mid", "low"]);
    expect([isFresh(60), isFresh(59)]).toEqual([true, false]);

    expect(bakedFilter("blur(60px) saturate(1.5) brightness(0.65)", 1920, 160)).toBe("blur(5px) saturate(1.5) brightness(0.65)");
    expect(bakedFilter(" blur(40px) saturate(1.5) brightness(0.75) ", 1280, 160)).toBe("blur(5px) saturate(1.5) brightness(0.75)");
    expect(bakedFilter("saturate(1.5)", 1920, 160)).toBe("saturate(1.5)");
    expect([bakedFilter("blur(60px)", 0, 160), bakedFilter("", 1920, 160), bakedFilter("none", 1920, 160)]).toEqual([null, null, null]);

    expect([
      toneUrl("https://image.tmdb.org/t/p/w500/abc.png"),
      toneUrl("https://image.tmdb.org/t/p/original/abc.jpg"),
      toneUrl("https://images.metahub.space/logo/medium/tt0000000/img"),
      toneUrl("https://media.example.com/logo.png"),
      toneUrl("not a url"),
    ]).toEqual([
      "https://image.tmdb.org/t/p/w185/abc.png?tone=1",
      "https://image.tmdb.org/t/p/w185/abc.jpg?tone=1",
      "https://live.metahub.space/logo/medium/tt0000000/img?tone=1",
      "https://media.example.com/logo.png?tone=1",
      "not a url",
    ]);
  });

  test("shelfScroll, sheet detents, systemBack, fold glide, and layer focus trap", () => {
    const view = { left: 100, width: 1000 };
    expect([
      upNextMove({ newList: true, card: { left: 3000, width: 300 }, view }),
      upNextMove({ newList: false, card: { left: 400, width: 300 }, view }),
      upNextMove({ newList: false, card: { left: 1500, width: 300 }, view }),
      upNextMove({ newList: false, card: { left: 950, width: 300 }, view }),
      upNextMove({ newList: false, card: null, view }),
    ]).toEqual(["jump", "none", "smooth", "smooth", "none"]);

    expect([mediumOffset(800, 900), mediumOffset(300, 900)]).toEqual([350, 0]);
    expect([40, 300, 500, 620, -400].map((y) => restingDetent(y, 350, 800))).toEqual(["large", "medium", "medium", null, "large"]);

    expect([
      systemBackAction({ open: true, pushed: 0, atHome: true }), systemBackAction({ open: false, pushed: 2, atHome: false }),
      systemBackAction({ open: true, pushed: 1, atHome: false }), systemBackAction({ open: false, pushed: 0, atHome: false }),
      systemBackAction({ open: false, pushed: 0, atHome: true }), systemBackAction({ open: true, pushed: 0, atHome: true, swipe: true }),
      systemBackAction({ open: false, pushed: 1, atHome: false, swipe: true }), systemBackAction({ open: false, pushed: 0, atHome: false, swipe: true }),
      systemBackAction({ open: false, pushed: 0, atHome: true, swipe: true }),
    ]).toEqual(["escape", "escape", "escape", "home", "leave", "escape", "escape", "none", "none"]);

    let last = 0;
    for (let t = 0; t <= GLIDE_MS; t += 16) { const y = glideAt(0, 800, t); expect(y).toBeGreaterThanOrEqual(last); last = y; }
    expect([glideAt(0, 800, GLIDE_MS), glideAt(0, 800, GLIDE_MS + 100), glideAt(0, 900, GLIDE_MS)]).toEqual([800, 800, 900]);
    expect(glideAt(0, 900, GLIDE_MS / 2 + 16)).toBeGreaterThan(glideAt(0, 800, GLIDE_MS / 2));
    expect([glideAt(800, 0, 0), glideAt(800, 0, GLIDE_MS)]).toEqual([800, 0]);
    expect(glideAt(800, 0, GLIDE_MS / 2)).toBeLessThan(800);

    expect([
      trapTarget(3, 2, false, true), trapTarget(3, 0, true, true), trapTarget(3, 1, false, true), trapTarget(3, 1, true, true), trapTarget(3, 0, false, true),
      trapTarget(3, -1, false, true), trapTarget(3, -1, true, true), trapTarget(3, -1, false, false), trapTarget(3, -1, true, false),
      trapTarget(0, -1, false, true), trapTarget(0, -1, true, false), trapTarget(3, -1, false, false, true), trapTarget(0, -1, true, false, true),
    ]).toEqual([0, 2, null, null, null, 0, 2, 0, 2, -1, -1, null, null]);
  });
});
