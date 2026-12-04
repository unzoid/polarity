import { isRecord } from "../parse";
import type { Stream, VideoFile } from "../types";

export function requestHeaders(stream: Pick<Stream, "behaviorHints"> | undefined): Record<string, string> | null {
  const proxy = stream?.behaviorHints?.proxyHeaders;
  const request = isRecord(proxy) ? proxy.request : undefined;
  if (!isRecord(request)) return null;
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(request)) if (typeof v === "string") out[k] = v;
  return Object.keys(out).length ? out : null;
}

export function videoFile(stream: Pick<Stream, "behaviorHints"> | undefined): VideoFile {
  const hints = stream?.behaviorHints;
  return {
    size: typeof hints?.videoSize === "number" && Number.isSafeInteger(hints.videoSize) && hints.videoSize > 0 ? hints.videoSize : undefined,
    name: typeof hints?.filename === "string" && hints.filename.trim() ? hints.filename.trim() : undefined,
  };
}
