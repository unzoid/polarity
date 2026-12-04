import { expect, test } from "bun:test";
import {
  applySubtitleStyleToMpv,
  DEFAULT_SUBTITLE_STYLE,
  dialogueLook,
  forgetAssOverride,
  SubtitlePreview,
  SubtitleSettings,
} from "../../src/components/player/SubtitleSettings";
import type { MpvMedia, MpvTrack } from "../../src/components/player/mpvMedia";
import type { SubtitleStyle } from "../../src/lib/types";
import { fakeMpv } from "./helpers";
import { render, tick } from "./render";

const HEADER = [
  "[Script Info]",
  "PlayResY: 720",
  "[V4+ Styles]",
  "Format: Name, Fontname, Fontsize, PrimaryColour, Bold, Alignment",
  "Style: Main,Rounded Sans,48,&H00FFFFFF,0,2",
  "Style: Sign,Brush Script,40,&H00202020,0,8",
].join("\n");

const styledMpv = (codec: string, extradata: string | null = HEADER) =>
  fakeMpv([{ id: 1, type: "sub", codec, selected: true } as MpvTrack], { "sub-ass-extradata": extradata });

const apply = async (mpv: MpvMedia, style: SubtitleStyle) => {
  applySubtitleStyleToMpv(mpv, style, 0);
  await tick(20);
};
const px = (el: HTMLElement, name: string) => parseFloat(el.style.getPropertyValue(name));

test("with the defaults, a styled track keeps its own font and look (#347)", async () => {
  const { mpv, set } = styledMpv("ass");
  await apply(mpv, DEFAULT_SUBTITLE_STYLE);
  expect(set.get("sub-ass-override")).toBe("scale");
  expect(set.get("sub-ass-style-overrides")).toBe("");
});

test("choosing Segoe UI forces it on a styled track's dialogue, not its signs (#347)", async () => {
  const { mpv, set } = styledMpv("ass");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, font: "Segoe UI Semibold", fontFromSubtitles: false });
  expect(set.get("sub-ass-override")).toBe("scale");
  expect(set.get("sub-ass-style-overrides")).toBe("Main.Fontname=Segoe UI Semibold,Main.Bold=0");
});

test("changing size or colour with From the subtitles keeps the release's font (#347)", async () => {
  const { mpv, set } = styledMpv("ass");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, size: 150 });
  expect(set.get("sub-scale")).toBe(1.5);
  expect(set.get("sub-ass-override")).toBe("scale");
  expect(set.get("sub-ass-style-overrides")).toBe("");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, size: 150, color: "#FFE45C" });
  expect(set.get("sub-ass-override")).toBe("scale");
  expect(set.get("sub-ass-style-overrides")).toBe("Main.PrimaryColour=&H005CE4FF");
});

test("the overrides are only sent again when they change: each change re-reads the stream", async () => {
  const { mpv, calls } = styledMpv("ass");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, color: "#FFE45C" });
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, color: "#FFE45C" });
  expect(calls.filter((c) => c === "sub-ass-style-overrides").length).toBe(1);
  expect(calls.filter((c) => c === "sub-ass-override").length).toBe(1);
  forgetAssOverride(mpv);
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, color: "#FFE45C" });
  expect(calls.filter((c) => c === "sub-ass-style-overrides").length).toBe(2);
});

test("an mpv that can't show the header still forces a picked font, as before (#347)", async () => {
  const { mpv, set } = styledMpv("ass", null);
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, font: "Georgia", fontFromSubtitles: false });
  expect(set.get("sub-ass-override")).toBe("force");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, color: "#FFE45C" });
  expect(set.get("sub-ass-override")).toBe("scale");
  expect(set.get("sub-ass-style-overrides")).toBe("Default.PrimaryColour=&H005CE4FF");
});

test("plain-text subtitles use the system font with From the subtitles, and a picked one otherwise", async () => {
  const { mpv, set } = styledMpv("subrip");
  await apply(mpv, DEFAULT_SUBTITLE_STYLE);
  expect(set.get("sub-font")).toBe(DEFAULT_SUBTITLE_STYLE.font);
  expect(set.get("sub-ass-style-overrides")).toBe("");
  await apply(mpv, { ...DEFAULT_SUBTITLE_STYLE, font: "Georgia", fontFromSubtitles: false });
  expect(set.get("sub-font")).toBe("Georgia");
});

test("styles saved before the choice: the old default font keeps the release's font, a picked font stays forced (#347)", () => {
  const old = { size: 120, raise: 0, color: "#FFFFFF", opacity: 100, outline: "thin", outlineColor: "#000000", background: 0 } as const;
  for (const [extra, want] of [
    [{ font: "Segoe UI Semibold" }, undefined],
    [{ font: "Helvetica Neue" }, undefined],
    [{}, undefined],
    [{ font: "Georgia" }, "Georgia"],
    [{ font: "Segoe UI Semibold", fontFromSubtitles: false }, "Segoe UI Semibold"],
  ] as const)
    expect(dialogueLook({ ...old, ...extra }).font).toBe(want);
});

test("the Font menu says From the subtitles by default, also for a style saved before the choice (#347)", async () => {
  const { font: _, fontFromSubtitles: __, ...old } = DEFAULT_SUBTITLE_STYLE;
  const { container, rerender } = await render(<SubtitleSettings style={{ ...old, font: "Segoe UI Semibold" }} onChange={() => {}} canPosition />);
  expect(container.textContent).toContain("From the subtitles");
  await rerender(<SubtitleSettings style={{ ...old, font: "Georgia" }} onChange={() => {}} canPosition />);
  expect(container.textContent).toContain("Georgia");
  expect(container.querySelector("[aria-label='Subtitle font']")).not.toBeNull();
});

test("the preview shows the release's dialogue font with From the subtitles on a styled track (#347)", async () => {
  const { mpv } = styledMpv("ass");
  const { container, rerender } = await render(<SubtitlePreview style={DEFAULT_SUBTITLE_STYLE} media={mpv} />);
  await tick(20);
  const font = () => container.querySelector<HTMLElement>(".sub-preview")!.style.getPropertyValue("--sub-font");
  expect(font()).toBe('"Rounded Sans"');
  await rerender(<SubtitlePreview style={{ ...DEFAULT_SUBTITLE_STYLE, font: "Georgia", fontFromSubtitles: false }} media={mpv} />);
  await tick(20);
  expect(font()).toBe('"Georgia"');
});

test("with mpv, the preview takes its size from mpv's options and window, not a fixed guess (#228)", async () => {
  const h = window.innerHeight;
  const osd = { w: 1920, h: 1080, mt: 138, mb: 138, ml: 0, mr: 0 };
  const { mpv, asked } = fakeMpv([], { "osd-dimensions": osd, "sub-font-size": 50, "sub-text": "A line on screen" });
  const { container } = await render(<SubtitlePreview style={{ ...DEFAULT_SUBTITLE_STYLE, size: 150 }} media={mpv} />);
  await tick(20);
  const preview = container.querySelector<HTMLElement>(".sub-preview")!;
  expect(asked).toContain("osd-dimensions");
  expect(asked).toContain("sub-margin-y");
  expect(container.textContent).toBe("A line on screen");
  expect(px(preview, "--sub-line")).toBeCloseTo((50 * 1.5 * h) / 720, 3);
  expect(px(preview, "--sub-stroke")).toBeCloseTo((2 * 1.6 * 1.5 * h) / 720, 3);
  expect(preview.dataset.engine).toBe("mpv");
});

test("without mpv, the preview follows the built-in player's ::cue size", async () => {
  const { container } = await render(<SubtitlePreview style={{ ...DEFAULT_SUBTITLE_STYLE, size: 200 }} media={null} />);
  const preview = container.querySelector<HTMLElement>(".sub-preview")!;
  const expected = Math.min(Math.max(24, 0.03 * window.innerWidth), 64) * 2;
  expect(px(preview, "--sub-size")).toBeCloseTo(expected, 3);
  expect(px(preview, "--sub-line")).toBeCloseTo(expected * 1.25, 3);
  expect(preview.dataset.engine).toBe("built-in");
});
