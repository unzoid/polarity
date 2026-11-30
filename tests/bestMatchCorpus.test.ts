import { describe, expect, test } from "bun:test";
import corpus from "../contract/best_match_corpus.json";
import { NEUTRAL, scoreSources, type Device, type MatchContext } from "../src/lib/playback/bestMatch";
import { filterBoilerplateSteps, formatReport, type StartStep } from "../src/lib/playback/startLog";
import type { RankedStream, StreamQuality } from "../src/lib/types";

describe("bestMatch differential snapshot corpus (#426/#510)", () => {
  for (const scenario of corpus.scenarios) {
    test(scenario.name, () => {
      const candidates: RankedStream[] = scenario.candidates.map((c) => {
        expect(c.url).toContain("example.com");
        return {
          stream: { url: c.url, title: c.id },
          addon: "Open Films",
          label: c.id,
          quality: {
            hdr: false,
            dolbyVision: false,
            lowQualitySource: false,
            direct: true,
            languages: [],
            tags: [],
            ...(c.quality as Partial<StreamQuality>),
          },
        };
      });
      const ctx: MatchContext = {
        ...NEUTRAL,
        device: scenario.device as Device,
        runtimeSec: scenario.runtimeSec,
        connectionMbps: scenario.connectionMbps,
        now: 1e12,
      };
      const scores = scoreSources(candidates, ctx);
      const ranked = [...candidates].sort((a, b) => scores.get(b)!.score - scores.get(a)!.score);
      expect(ranked[0]?.label).toBe(scenario.expectedWinner);
    });
  }
});

describe("startLog boilerplate filter & redaction", () => {
  test("collapses >30% repeated noise and redacts tokens/home paths in reports", () => {
    const steps: StartStep[] = [
      { at: 10, text: "Contacting media.example.com", tone: "info", stage: "server" },
      { at: 100, text: "Buffering", tone: "info", stage: "player" },
      { at: 200, text: "Buffering", tone: "info", stage: "player" },
      { at: 300, text: "Buffering", tone: "info", stage: "player" },
      { at: 400, text: "Buffering", tone: "info", stage: "player" },
      { at: 500, text: "Failed to open https://secret-host.example.com/private/TOKEN/film.mkv from /Users/alice/video.mkv", tone: "fail", stage: "player" },
    ];
    const filtered = filterBoilerplateSteps(steps);
    expect(filtered).toHaveLength(4);
    expect(filtered[2]?.text).toContain("repeated 4× total");

    const report = formatReport(steps, {
      app: "0.18.0",
      platform: "Windows",
      backend: "mpv",
      outcome: "Failed",
      stage: "player",
    });
    // AGENTS.md redaction invariant: token path & user home path must never appear!
    expect(report).not.toContain("TOKEN");
    expect(report).not.toContain("alice");
    expect(report).toContain("<secret-host.example.com>");
  });
});
