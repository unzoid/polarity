import type { Prefs } from "../settings/prefs";
import { isSplitBrainTls, type StartStep } from "./startLog";

/** Deterministic playback failure classification and ordered self-healing fix plan. */
export type PlaybackIssueKind =
  | "permanentSource" | "splitBrainTls" | "audioFilter" | "hdrPipeline"
  | "hwdecDecode" | "networkTransient" | "unknown";

export interface PlaybackDiagnosis {
  kind: PlaybackIssueKind; summary: string; retrySameSource: boolean; engineLevel: boolean;
}

export type FixAction =
  | { id: "resetAudioFilters"; label: string; prefsPatch: Partial<Prefs> }
  | { id: "forceSdr"; label: string; prefsPatch: Partial<Prefs> }
  | { id: "disableHwdec"; label: string; prefsPatch: Partial<Prefs> }
  | { id: "nextSource"; label: string }
  | { id: "htmlFallback"; label: string };

export interface FixPlanContext { engine: string | null; hasNextSource: boolean; canHtmlFallback: boolean }

const PERMANENT_SOURCE_RE =
  /\b(401|403|404|410|451|unauthorized|forbidden|not found|gone|expired|web page|html|placeholder|no playable link|invalid source)\b/i;

const DIAGNOSIS_RULES: [RegExp, PlaybackIssueKind, string, boolean, boolean][] = [
  [/\b(lavfi|dynaudnorm|pan=stereo|audio-spdif|audio filter|equalizer|alimiter|af\b|ao\b|audiounit|wasapi)\b/i, "audioFilter", "Audio processing or passthrough failed on this device.", true, true],
  [/\b(hdr|colorspace|bt\.?2020|pq\b|hlg\b|tone-?mapping|d3d11.*hdr|swapchain|10-?bit)\b/i, "hdrPipeline", "HDR output failed on this display driver.", true, true],
  [/\b(hwdec|mediacodec|videotoolbox|d3d11va|dxva2|nvdec|vaapi|vdpau|couldn't decode|decoder|player exited|crashed|unsupported format|format not supported)\b/i, "hwdecDecode", "Hardware video decoding failed on this file.", true, true],
  [/\b(timeout|timed out|unreachable|econnreset|econnrefused|ehostunreach|network error|connection reset|429|500|502|503|504|stopped sending)\b/i, "networkTransient", "The source's server timed out or dropped the connection.", false, false],
];

export function classifyPlaybackError(steps: readonly StartStep[], error: string | null | undefined): PlaybackDiagnosis {
  const err = (error ?? "").trim();
  const combined = [err, ...steps.filter((s) => s.tone === "fail" || s.tone === "warn").map((s) => s.text)].join(" · ");
  if (isSplitBrainTls(steps, err)) {
    return { kind: "splitBrainTls", summary: "The link check passed, but the player's TLS certificate verification failed.", retrySameSource: false, engineLevel: false };
  }
  const serverFail = steps.some((s) => s.stage === "server" && (s.tone === "fail" || s.tone === "warn") && PERMANENT_SOURCE_RE.test(s.text));
  if (serverFail || PERMANENT_SOURCE_RE.test(err)) {
    return { kind: "permanentSource", summary: "This source link is unavailable or expired.", retrySameSource: false, engineLevel: false };
  }
  const hit = DIAGNOSIS_RULES.find(([re]) => re.test(combined));
  if (hit) return { kind: hit[1], summary: hit[2], retrySameSource: hit[3], engineLevel: hit[4] };
  return { kind: "unknown", summary: err || "Playback couldn't start.", retrySameSource: true, engineLevel: false };
}

const PLAN_ORDER: Record<PlaybackIssueKind, FixAction["id"][]> = {
  permanentSource: ["nextSource"],
  networkTransient: ["nextSource"],
  splitBrainTls: ["htmlFallback", "nextSource"],
  audioFilter: ["resetAudioFilters", "htmlFallback", "nextSource"],
  hdrPipeline: ["forceSdr", "disableHwdec", "htmlFallback", "nextSource"],
  hwdecDecode: ["disableHwdec", "forceSdr", "htmlFallback", "nextSource"],
  unknown: ["resetAudioFilters", "forceSdr", "disableHwdec", "nextSource", "htmlFallback"],
};

export function buildFixPlan(
  diagnosis: PlaybackDiagnosis,
  prefs: Pick<Prefs, "dialogueBoost" | "volumeLeveling" | "drcProfile" | "passthrough" | "hdrOutput" | "hwdec" | "deband" | "frameRateMatch">,
  ctx: FixPlanContext,
): FixAction[] {
  const mpv = ctx.engine === "mpv";
  const actions: Record<FixAction["id"], FixAction | null> = {
    resetAudioFilters: mpv && (prefs.dialogueBoost || prefs.volumeLeveling || prefs.drcProfile === "lateNight" || prefs.passthrough)
      ? { id: "resetAudioFilters", label: "Turn off audio filters & passthrough", prefsPatch: { dialogueBoost: false, volumeLeveling: false, drcProfile: "livingRoom", passthrough: false } }
      : null,
    forceSdr: mpv && prefs.hdrOutput !== "sdr" ? { id: "forceSdr", label: "Tone-map HDR to SDR", prefsPatch: { hdrOutput: "sdr" } } : null,
    disableHwdec: mpv && prefs.hwdec ? { id: "disableHwdec", label: "Switch to software decoding", prefsPatch: { hwdec: false, deband: "off", frameRateMatch: "off" } } : null,
    nextSource: ctx.hasNextSource ? { id: "nextSource", label: "Try the next source" } : null,
    htmlFallback: mpv && ctx.canHtmlFallback ? { id: "htmlFallback", label: "Switch to built-in player" } : null,
  };
  return PLAN_ORDER[diagnosis.kind].map((id) => actions[id]).filter((a): a is FixAction => a !== null);
}
