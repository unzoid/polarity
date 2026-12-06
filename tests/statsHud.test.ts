import { describe, expect, test } from "bun:test";
import {
  appendRingSample,
  buildSparkline,
  computeBufferedAhead,
  formatAudioSummary,
  formatBitrate,
  formatBufferAhead,
  formatColorPipeline,
  formatDelay,
  formatDiagnosticsText,
  formatDroppedFrames,
  formatFps,
  formatHwdec,
  formatReadyState,
  formatResolution,
  formatThroughput,
  formatVideoCodec,
  redactDiagnosticsText,
  StatsRingBuffer,
} from "../src/lib/playback/statsHud";

describe("StatsRingBuffer & appendRingSample", () => {
  test("maintains fixed FIFO capacity, clamps negatives, ignores non-finite", () => {
    const ring = new StatsRingBuffer(4);
    expect(ring.capacity).toBe(4);
    expect(ring.length).toBe(0);
    expect(ring.latest()).toBeUndefined();
    expect(ring.max()).toBe(0);

    ring.push(10);
    ring.push(-5);
    ring.push(Number.NaN);
    ring.push(Number.POSITIVE_INFINITY);
    ring.push(30);
    ring.push(20);
    expect(ring.values()).toEqual([10, 0, 30, 20]);
    expect(ring.latest()).toBe(20);
    expect(ring.max()).toBe(30);

    ring.push(40);
    expect(ring.values()).toEqual([0, 30, 20, 40]);
    expect(ring.length).toBe(4);

    // values() returns a copy
    const snap = ring.values();
    snap.push(999);
    expect(ring.values()).toEqual([0, 30, 20, 40]);

    ring.clear();
    expect(ring.length).toBe(0);
    expect(ring.latest()).toBeUndefined();
  });

  test("appendRingSample is pure and respects capacity", () => {
    const base = [1, 2, 3];
    const next = appendRingSample(base, 4, 3);
    expect(base).toEqual([1, 2, 3]);
    expect(next).toEqual([2, 3, 4]);
    expect(appendRingSample(next, Number.NaN, 3)).toEqual([2, 3, 4]);
    expect(appendRingSample(next, -10, 3)).toEqual([3, 4, 0]);
  });
});

describe("buildSparkline", () => {
  test("handles empty samples or invalid dimensions without NaN", () => {
    const empty = buildSparkline([], 264, 36);
    expect(empty.linePath).toBe("");
    expect(empty.areaPath).toBe("");
    expect(empty.endPoint).toBeNull();

    const zeroDim = buildSparkline([10, 20], 0, 36);
    expect(zeroDim.linePath).toBe("");
    expect(zeroDim.endPoint).toBeNull();
  });

  test("renders horizontal baseline for single sample and all-zero samples", () => {
    const single = buildSparkline([50], 100, 40, { padding: 2 });
    expect(single.linePoints).toBe("2,2 98,2");
    expect(single.linePath).toBe("M2 2 L98 2");
    expect(single.areaPath).toBe("M2 2 L98 2 L98 38 L2 38 Z");
    expect(single.endPoint).toEqual({ x: 98, y: 2 });

    const zeros = buildSparkline([0, 0, 0], 100, 40, { padding: 2 });
    expect(zeros.linePoints).toBe("2,38 50,38 98,38");
    expect(zeros.linePath).not.toContain("NaN");
    expect(zeros.areaPath).toContain("Z");
  });

  test("maps multi-point values accurately within padded bounds", () => {
    const geom = buildSparkline([0, 50, 100], 104, 44, { padding: 2 });
    // innerW = 100, innerH = 40, bottomY = 42
    expect(geom.linePoints).toBe("2,42 52,22 102,2");
    expect(geom.linePath).toBe("M2 42 L52 22 L102 2");
    expect(geom.areaPath).toBe("M2 42 L52 22 L102 2 L102 42 L2 42 Z");
    expect(geom.maxValue).toBe(100);
    expect(geom.latestValue).toBe(100);
    expect(geom.endPoint).toEqual({ x: 102, y: 2 });

    // minMax prevents tiny values from filling the full height
    const scaled = buildSparkline([10, 20], 104, 44, { padding: 2, minMax: 100 });
    expect(scaled.endPoint).toEqual({ x: 102, y: 34 });
  });
});

describe("telemetry formatters", () => {
  test("formatResolution", () => {
    expect(formatResolution(3840, 2160)).toBe("3840 × 2160 (4K)");
    expect(formatResolution(1920, 1080)).toBe("1920 × 1080 (1080p)");
    expect(formatResolution(1280, 720)).toBe("1280 × 720 (720p)");
    expect(formatResolution(0, 0)).toBe("—");
    expect(formatResolution(undefined, 1080)).toBe("—");
  });

  test("formatFps", () => {
    expect(formatFps(23.976)).toBe("23.98 fps");
    expect(formatFps(undefined, 59.94)).toBe("59.94 fps");
    expect(formatFps(0, 0)).toBe("—");
  });

  test("formatBitrate & formatThroughput", () => {
    expect(formatBitrate(24_500_000)).toBe("24.5 Mbps");
    expect(formatBitrate(768_000)).toBe("768 kbps");
    expect(formatBitrate(1_500_000_000)).toBe("1.50 Gbps");
    expect(formatBitrate(0)).toBe("—");

    expect(formatThroughput(0)).toBe("0 B/s");
    expect(formatThroughput(512)).toBe("512 B/s");
    expect(formatThroughput(840_000)).toBe("840 KB/s");
    expect(formatThroughput(12_400_000)).toBe("12.4 MB/s");
    expect(formatThroughput(-1)).toBe("—");
  });

  test("formatBufferAhead & computeBufferedAhead", () => {
    expect(formatBufferAhead(0)).toBe("0.0 s");
    expect(formatBufferAhead(18.44)).toBe("18.4 s");
    expect(formatBufferAhead(75)).toBe("1m 15s");
    expect(formatBufferAhead(-2)).toBe("—");

    const ranges = {
      length: 2,
      start: (i: number) => (i === 0 ? 0 : 100),
      end: (i: number) => (i === 0 ? 45 : 130.5),
    };
    expect(computeBufferedAhead(ranges, 30)).toBe(15);
    expect(computeBufferedAhead(ranges, 110)).toBeCloseTo(20.5, 5);
    expect(computeBufferedAhead(ranges, 60)).toBe(0);
    expect(computeBufferedAhead(null, 10)).toBeUndefined();
  });

  test("formatDroppedFrames warns strictly above 1%", () => {
    expect(formatDroppedFrames(undefined, undefined, undefined)).toMatchObject({ text: "—", warn: false });
    expect(formatDroppedFrames(0, 0, 1000)).toMatchObject({ text: "0 (0.0%)", dropRatePct: 0, warn: false });
    expect(formatDroppedFrames(10, 0, 1000)).toMatchObject({ text: "10 (1.0%)", dropRatePct: 1, warn: false });
    expect(formatDroppedFrames(11, 0, 1000)).toMatchObject({ text: "11 (1.1%)", dropRatePct: 1.1, warn: true });
    expect(formatDroppedFrames(4, 3, 500)).toMatchObject({
      totalDropped: 7,
      text: "7 (1.4%) · 3 dec",
      warn: true,
    });
    expect(formatDroppedFrames(3, 2)).toMatchObject({
      totalDropped: 5,
      text: "5 (3 vo, 2 dec)",
      warn: false,
    });
    expect(formatDroppedFrames(2, 0)).toMatchObject({
      totalDropped: 2,
      text: "2",
      warn: false,
    });
  });

  test("codec, hwdec, color, audio, readyState, delay helpers", () => {
    expect(formatVideoCodec("hevc (Main 10)")).toBe("HEVC");
    expect(formatVideoCodec("h264")).toBe("H.264");
    expect(formatVideoCodec("av1")).toBe("AV1");

    expect(formatHwdec("d3d11va")).toBe("HW (d3d11va)");
    expect(formatHwdec("no")).toBe("Software");
    expect(formatHwdec("")).toBe("Software");

    expect(formatColorPipeline({ primaries: "bt.2020", gamma: "pq" })).toBe("HDR10 · BT.2020");
    expect(formatColorPipeline({ primaries: "bt.2020", dolbyVision: 5 })).toBe("Dolby Vision · BT.2020");
    expect(formatColorPipeline({ colormatrix: "bt.709" })).toBe("SDR · BT.709");

    expect(formatAudioSummary({ audioCodec: "eac3", audioProfile: "Dolby Digital Plus + Dolby Atmos", audioChannels: 8, audioSampleRate: 48000 }))
      .toBe("Dolby Atmos · 7.1 · 48 kHz");
    expect(formatAudioSummary({ audioCodec: "opus", audioChannels: 2, audioSampleRate: 44100 }))
      .toBe("OPUS · 2.0 · 44.1 kHz");

    expect(formatReadyState(4)).toBe("Ready (4/4)");
    expect(formatReadyState(0)).toBe("Nothing (0/4)");

    expect(formatDelay(0)).toBeUndefined();
    expect(formatDelay(0.15)).toBe("+0.15s");
    expect(formatDelay(-0.25)).toBe("-0.25s");
  });
});

describe("strict diagnostics redaction", () => {
  test("redacts generic URLs, tokens, prefixed secret params, JWTs, IPs, .local hosts, emails, hashes, and spaced home paths", () => {
    const dirty = [
      "URL: (https://cdn.example.invalid/stream/movie.mkv?token=supersecret123&sig=abcdef).",
      "Schemes: rtsp://stream.example.invalid/live sftp://files.example.invalid/clip.mkv smb://server.example.invalid/media/clip.mkv ipfs://bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi rtsps://live.example.invalid/a rtmps://live.example.invalid/b srt://live.example.invalid:9000",
      "Auth: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1c2VyMSJ9.signaturePart123",
      "Params: api_key=sk_test_999999 password=examplepass client_secret=sec_test_123 my_api_key=key_test_456 id_token=tok_test_789",
      "Net: 203.0.113.42:8080 and 198.51.100.5 and [::1]:4242 and fe80::1%eth0 and [fe80::1%eth0]:8080 and nas.local:8096",
      "Email: user@example.invalid",
      "Paths: C:\\Users\\user\\Videos\\movie.mkv C:\\Users\\Test User\\Videos\\clip.mkv /Users/user/Movies/clip.mp4 /home/Test User/Videos/clip.mkv \\\\fileserver\\share\\clip.mkv",
      "Hash: deadbeef0123456789abcdef0123456789abcdef",
    ].join("\n");

    const clean = redactDiagnosticsText(dirty);
    expect(clean).not.toContain("cdn.example.invalid");
    expect(clean).not.toContain("supersecret123");
    expect(clean).not.toContain("rtsp://");
    expect(clean).not.toContain("sftp://");
    expect(clean).not.toContain("smb://");
    expect(clean).not.toContain("ipfs://");
    expect(clean).not.toContain("rtsps://");
    expect(clean).not.toContain("rtmps://");
    expect(clean).not.toContain("srt://");
    expect(clean).not.toContain("eyJhbGciOiJIUzI1NiJ9");
    expect(clean).not.toContain("sk_test_999999");
    expect(clean).not.toContain("examplepass");
    expect(clean).not.toContain("sec_test_123");
    expect(clean).not.toContain("key_test_456");
    expect(clean).not.toContain("tok_test_789");
    expect(clean).not.toContain("203.0.113.42");
    expect(clean).not.toContain("198.51.100.5");
    expect(clean).not.toContain("::1");
    expect(clean).not.toContain("fe80::1");
    expect(clean).not.toContain("%eth0");
    expect(clean).not.toContain("nas.local");
    expect(clean).not.toContain("user@example.invalid");
    expect(clean).not.toContain("C:\\Users\\user");
    expect(clean).not.toContain("Test User");
    expect(clean).not.toContain("/Users/user");
    expect(clean).not.toContain("/home/");
    expect(clean).not.toContain("\\\\fileserver\\share");
    expect(clean).not.toContain("deadbeef0123456789");

    expect(clean).toContain("([redacted-url]).");
    expect(clean).toContain("Bearer [redacted]");
    expect(clean).toContain("api_key=[redacted]");
    expect(clean).toContain("password=[redacted]");
    expect(clean).toContain("client_secret=[redacted]");
    expect(clean).toContain("my_api_key=[redacted]");
    expect(clean).toContain("id_token=[redacted]");
    expect(clean).toContain("[redacted-ip]");
    expect(clean).toContain("[redacted-host]");
    expect(clean).toContain("[redacted-email]");
    expect(clean).toContain("[redacted-path]");
    expect(clean).toContain("[redacted-token]");
  });

  test("preserves clean technical playback values in formatDiagnosticsText", () => {
    const out = formatDiagnosticsText(
      {
        engine: "mpv",
        container: "matroska,webm",
        width: 3840,
        height: 2160,
        fps: 23.976,
        videoCodec: "hevc",
        hwdec: "d3d11va",
        primaries: "bt.2020",
        gamma: "pq",
        droppedFrames: 2,
        decoderDroppedFrames: 0,
        totalFrames: 1000,
        audioCodec: "truehd",
        audioChannels: 8,
        audioSampleRate: 48000,
        videoBitrateBps: 24_500_000,
        audioBitrateBps: 4_200_000,
        bufferAheadSec: 18.4,
        cacheSpeedBps: 6_400_000,
        playbackRate: 1,
        paused: false,
      },
      {
        kind: "http",
        label: "https://secret.example.invalid/file.mkv?token=abc 203.0.113.9",
        audioDelay: 0.05,
        subDelay: -0.1,
        cropMode: "Auto-crop",
      },
    );

    expect(out).toContain("Polarity Playback Diagnostics");
    expect(out).toContain("Engine:       mpv");
    expect(out).toContain("3840 × 2160 (4K) · HEVC · 23.98 fps");
    expect(out).toContain("HW (d3d11va)");
    expect(out).toContain("HDR10 · BT.2020");
    expect(out).toContain("2 (0.2%)");
    expect(out).toContain("TrueHD · 7.1 · 48 kHz");
    expect(out).toContain("Video 24.5 Mbps · Audio 4.2 Mbps");
    expect(out).toContain("18.4 s");
    expect(out).toContain("6.4 MB/s");
    expect(out).toContain("1.00× · Playing");
    expect(out).toContain("Audio +0.05s · Sub -0.10s · Crop Auto-crop");

    // Sensitive source label values are redacted
    expect(out).not.toContain("secret.example.invalid");
    expect(out).not.toContain("token=abc");
    expect(out).not.toContain("203.0.113.9");
    expect(out).toContain("[redacted-url]");
    expect(out).toContain("[redacted-ip]");
  });
});
