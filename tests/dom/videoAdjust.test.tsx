import { describe, expect, mock, test } from "bun:test";
import { act, useState } from "react";
import { ChapterList } from "../../src/components/player/ChapterList";
import { VideoAdjustSettings } from "../../src/components/player/VideoAdjustSettings";
import {
  DEFAULT_VIDEO_ADJUST,
  loadStoredVideoAdjust,
  VIDEO_ADJUST_PRESET_MAP,
  type VideoAdjust,
} from "../../src/lib/playback/videoFilters";
import { byText, click, render } from "./render";

async function setRange(input: HTMLInputElement, value: number) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, String(value));
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function Harness({ initial = DEFAULT_VIDEO_ADJUST }: { initial?: VideoAdjust }) {
  const [value, setValue] = useState<VideoAdjust>(initial);
  return <VideoAdjustSettings value={value} onChange={setValue} />;
}

describe("VideoAdjustSettings DOM behavior", () => {
  test("selects presets, reflects active radio state, and updates numeric readouts", async () => {
    const { container } = await render(<Harness />);

    const neutralBtn = byText(container, 'button[role="radio"]', "Neutral");
    const cinemaBtn = byText(container, 'button[role="radio"]', "Cinema");
    const vividBtn = byText(container, 'button[role="radio"]', "Vivid");
    const nightBtn = byText(container, 'button[role="radio"]', "Night");

    expect(neutralBtn.getAttribute("aria-checked")).toBe("true");
    expect(cinemaBtn.getAttribute("aria-checked")).toBe("false");

    await click(cinemaBtn);
    expect(cinemaBtn.getAttribute("aria-checked")).toBe("true");
    expect(neutralBtn.getAttribute("aria-checked")).toBe("false");

    const brightness = container.querySelector<HTMLInputElement>('input[aria-label="Brightness"]')!;
    const contrast = container.querySelector<HTMLInputElement>('input[aria-label="Contrast"]')!;
    const saturation = container.querySelector<HTMLInputElement>('input[aria-label="Saturation"]')!;
    const gamma = container.querySelector<HTMLInputElement>('input[aria-label="Gamma"]')!;

    expect(Number(brightness.value)).toBe(VIDEO_ADJUST_PRESET_MAP.cinema.brightness);
    expect(Number(contrast.value)).toBe(VIDEO_ADJUST_PRESET_MAP.cinema.contrast);
    expect(Number(saturation.value)).toBe(VIDEO_ADJUST_PRESET_MAP.cinema.saturation);
    expect(Number(gamma.value)).toBe(VIDEO_ADJUST_PRESET_MAP.cinema.gamma);

    await click(vividBtn);
    expect(vividBtn.getAttribute("aria-checked")).toBe("true");
    expect(Number(saturation.value)).toBe(16);

    await click(nightBtn);
    expect(nightBtn.getAttribute("aria-checked")).toBe("true");
    expect(Number(brightness.value)).toBe(-14);
    expect(Number(gamma.value)).toBe(-10);
  });

  test("handles slider edits, individual reset button, double-click reset, and Reset all", async () => {
    const { container } = await render(<Harness />);

    const resetAll = byText(container, "button", "Reset all") as HTMLButtonElement;
    expect(resetAll.disabled).toBe(true);

    const brightness = container.querySelector<HTMLInputElement>('input[aria-label="Brightness"]')!;
    const contrast = container.querySelector<HTMLInputElement>('input[aria-label="Contrast"]')!;

    await setRange(brightness, 18);
    await setRange(contrast, -12);

    expect(container.textContent).toContain("+18");
    expect(container.textContent).toContain("-12");
    expect(container.textContent).toContain("Custom");
    expect(resetAll.disabled).toBe(false);

    // Individual reset button resets only brightness.
    const resetBrightness = container.querySelector<HTMLButtonElement>('button[aria-label="Reset brightness"]')!;
    expect(resetBrightness.disabled).toBe(false);
    await click(resetBrightness);
    expect(Number(brightness.value)).toBe(0);
    expect(Number(contrast.value)).toBe(-12);

    // Double-click on contrast slider resets contrast to 0.
    await act(async () => {
      contrast.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    expect(Number(contrast.value)).toBe(0);
    expect(resetAll.disabled).toBe(true);

    // Apply Vivid preset and click Reset all.
    await click(byText(container, 'button[role="radio"]', "Vivid"));
    expect(resetAll.disabled).toBe(false);
    await click(resetAll);
    expect(Number(brightness.value)).toBe(0);
    expect(Number(contrast.value)).toBe(0);
    expect(resetAll.disabled).toBe(true);
    expect(byText(container, 'button[role="radio"]', "Neutral").getAttribute("aria-checked")).toBe("true");
  });

  test("persists settings to localStorage only when Remember for all videos is enabled", async () => {
    const { container } = await render(<Harness />);

    const toggle = container.querySelector<HTMLInputElement>('input[role="switch"]')!;
    expect(toggle.checked).toBe(false);

    // Changes while session-only do NOT write to localStorage.
    await click(byText(container, 'button[role="radio"]', "Cinema"));
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });

    // Enabling the remember switch persists current adjustments.
    await click(toggle);
    expect(toggle.checked).toBe(true);
    expect(loadStoredVideoAdjust()).toEqual({
      adjust: { ...VIDEO_ADJUST_PRESET_MAP.cinema },
      remember: true,
    });

    // Subsequent edits while remembered update localStorage.
    const gamma = container.querySelector<HTMLInputElement>('input[aria-label="Gamma"]')!;
    await setRange(gamma, 10);
    expect(loadStoredVideoAdjust().adjust.gamma).toBe(10);

    // Turning remember off clears persisted settings.
    await click(toggle);
    expect(toggle.checked).toBe(false);
    expect(loadStoredVideoAdjust()).toEqual({ adjust: DEFAULT_VIDEO_ADJUST, remember: false });
  });
});

describe("ChapterList DOM behavior", () => {
  const chapters = [
    { title: "Prologue", time: 0 },
    { title: "The Arrival", time: 120 },
    { title: "", time: 420 },
    { title: "Finale", time: 900 },
  ];

  test("highlights active chapter, displays timestamps & durations, and seeks on click", async () => {
    const onSeek = mock((_t: number) => {});
    const onSelect = mock(() => {});

    const { container } = await render(
      <ChapterList
        chapters={chapters}
        currentTime={145}
        duration={1200}
        onSeek={onSeek}
        onSelect={onSelect}
      />,
    );

    const rows = [...container.querySelectorAll<HTMLButtonElement>(".va-ch-row")];
    expect(rows).toHaveLength(4);
    expect(rows[0].getAttribute("aria-current")).toBeNull();
    expect(rows[1].getAttribute("aria-current")).toBe("true");
    expect(rows[1].dataset.active).toBe("true");
    expect(rows[2].textContent).toContain("Chapter 3");
    expect(rows[1].textContent).toContain("2:00");
    expect(rows[1].textContent).toContain("5:00");
    expect(container.textContent).toContain("2 / 4");

    await click(rows[3]);
    expect(onSeek).toHaveBeenCalledWith(900);
    expect(onSelect).toHaveBeenCalledTimes(1);
  });

  test("prev/next chapter buttons apply the 3-second restart rule", async () => {
    const onSeek = mock((_t: number) => {});

    // 10s into Chapter 2 (starts at 120) -> Prev restarts Chapter 2 (120), Next goes to Chapter 3 (420).
    const { container, rerender } = await render(
      <ChapterList chapters={chapters} currentTime={130} duration={1200} onSeek={onSeek} />,
    );

    const prevBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Previous chapter"]')!;
    const nextBtn = container.querySelector<HTMLButtonElement>('button[aria-label="Next chapter"]')!;

    await click(prevBtn);
    expect(onSeek).toHaveBeenLastCalledWith(120);

    await click(nextBtn);
    expect(onSeek).toHaveBeenLastCalledWith(420);

    // Within 3s of Chapter 2 start (122s) -> Prev jumps to Chapter 1 (0).
    await rerender(<ChapterList chapters={chapters} currentTime={122} duration={1200} onSeek={onSeek} />);
    await click(prevBtn);
    expect(onSeek).toHaveBeenLastCalledWith(0);

    // At final chapter -> Next is disabled.
    await rerender(<ChapterList chapters={chapters} currentTime={950} duration={1200} onSeek={onSeek} />);
    expect(nextBtn.disabled).toBe(true);
  });

  test("falls back to SkipSegments markers when chapters are empty and handles empty state", async () => {
    const onSeek = mock((_t: number) => {});

    const { container, rerender } = await render(
      <ChapterList
        chapters={[]}
        currentTime={100}
        duration={1400}
        segments={{ intro: { start: 90, end: 180 }, outro: { start: 1300, end: 1400 } }}
        onSeek={onSeek}
      />,
    );

    expect(container.textContent).toContain("Markers");
    expect(container.textContent).toContain("Intro");
    expect(container.textContent).toContain("Credits");

    const active = container.querySelector<HTMLButtonElement>('.va-ch-row[aria-current="true"]')!;
    expect(active.textContent).toContain("Intro");

    const creditsRow = [...container.querySelectorAll<HTMLButtonElement>(".va-ch-row")].find((r) =>
      r.textContent?.includes("Credits"),
    )!;
    await click(creditsRow);
    expect(onSeek).toHaveBeenCalledWith(1300);

    await rerender(<ChapterList chapters={[]} currentTime={0} duration={1400} segments={null} onSeek={onSeek} />);
    expect(container.textContent).toContain("No chapters available");
  });

  test("auto-scrolls active chapter into view when opened", async () => {
    const onSeek = mock((_t: number) => {});
    const scrollIntoView = mock(() => {});
    const orig = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrollIntoView;
    try {
      const { rerender } = await render(
        <ChapterList chapters={chapters} currentTime={450} duration={1200} onSeek={onSeek} open={false} />,
      );
      expect(scrollIntoView).toHaveBeenCalledTimes(0);

      await rerender(
        <ChapterList chapters={chapters} currentTime={450} duration={1200} onSeek={onSeek} open={true} />,
      );
      expect(scrollIntoView).toHaveBeenCalledTimes(1);
    } finally {
      Element.prototype.scrollIntoView = orig;
    }
  });
});
