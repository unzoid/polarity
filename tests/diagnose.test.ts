import { describe, expect, test } from "bun:test";
import { buildFixPlan, classifyPlaybackError } from "../src/lib/playback/diagnose";
import type { StartStep } from "../src/lib/playback/startLog";

const BASE = { dialogueBoost: true, volumeLeveling: true, drcProfile: "livingRoom" as const, passthrough: false, hdrOutput: "auto" as const, hwdec: true, deband: "auto" as const, frameRateMatch: "seamless" as const };
const ENV = { engine: "mpv" as const, hasNextSource: true, canHtmlFallback: true };

describe("classifyPlaybackError & buildFixPlan", () => {
  test.each([
    [
      [{ at: 100, text: "Contacting cdn.example.com", tone: "info", stage: "server" }, { at: 320, text: "403 Forbidden from cdn.example.com · 220 ms", tone: "warn", stage: "server" }],
      "The source link expired.", "permanentSource", false, BASE, ["nextSource"],
    ],
    [
      [{ at: 100, text: "200 OK from media.example.com · video/x-matroska · 120 ms", tone: "ok", stage: "server" }, { at: 400, text: "mpv: TLS certificate verify failed", tone: "fail", stage: "player" }],
      "TLS handshake failed", "splitBrainTls", undefined, BASE, ["htmlFallback", "nextSource"],
    ],
    [
      [{ at: 200, text: "HDR swapchain colorspace failed", tone: "fail", stage: "player" }],
      "d3d11 HDR failure", "hdrPipeline", undefined, BASE, ["forceSdr", "disableHwdec", "htmlFallback", "nextSource"],
    ],
    [
      [{ at: 200, text: "HDR swapchain colorspace failed", tone: "fail", stage: "player" }],
      "d3d11 HDR failure", "hdrPipeline", undefined, { ...BASE, hdrOutput: "sdr" as const }, ["disableHwdec", "htmlFallback", "nextSource"],
    ],
    [
      [], "This file couldn't be played.", "unknown", undefined,
      { dialogueBoost: false, volumeLeveling: false, drcProfile: "pure" as const, passthrough: false, hdrOutput: "sdr" as const, hwdec: false, deband: "off" as const, frameRateMatch: "off" as const },
      ["nextSource", "htmlFallback"],
    ],
  ] as [StartStep[], string, string, boolean | undefined, typeof BASE, string[]][])(
    "classifies %s and produces expected plan",
    (steps, msg, kind, retrySame, prefs, ids) => {
      const diag = classifyPlaybackError(steps, msg);
      expect(diag.kind).toBe(kind);
      if (retrySame !== undefined) expect(diag.retrySameSource).toBe(retrySame);
      expect(buildFixPlan(diag, prefs, ENV).map((a) => a.id)).toEqual(ids);
    },
  );

  test("audioFilter and hwdecDecode select first fix step based on active prefs", () => {
    const audio = classifyPlaybackError([{ at: 200, text: "lavfi dynaudnorm filter failed", tone: "fail", stage: "player" }], "audio filter error");
    expect([audio.kind, buildFixPlan(audio, BASE, ENV)[0]?.id]).toEqual(["audioFilter", "resetAudioFilters"]);
    const hw = classifyPlaybackError([{ at: 250, text: "MediaCodec decoder crashed", tone: "fail", stage: "player" }], "hwdec failed");
    expect([hw.kind, buildFixPlan(hw, BASE, ENV)[0]?.id, buildFixPlan(hw, { ...BASE, hwdec: false }, ENV)[0]?.id]).toEqual(["hwdecDecode", "disableHwdec", "forceSdr"]);
  });
});
