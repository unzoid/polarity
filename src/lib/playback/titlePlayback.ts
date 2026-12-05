import type { ContentType, Progress, RankedStream } from "../types";

export interface PlayRequest {
  type: ContentType; metaId: string; videoId: string;
  subtitle?: string; resumable?: boolean; shuffle?: boolean; startParty?: boolean;
}

export const needsPick = (autoPick: boolean, req: PlayRequest, stream?: RankedStream) => !stream && !autoPick && !req.resumable;

/** True only when the episode has an active mid-episode resume point with a remembered stream (not finished or at 0s). */
export const isResumable = (
  p: Pick<Progress, "position" | "duration" | "stream"> | undefined,
  watched: number,
): boolean => !!p && !!p.stream && p.duration > 0 && p.position > 30 && p.position / p.duration < watched;
