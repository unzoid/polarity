import type { ContentType, RankedStream } from "../types";

export interface PlayRequest {
  type: ContentType; metaId: string; videoId: string;
  subtitle?: string; resumable?: boolean; shuffle?: boolean; startParty?: boolean;
}

export const needsPick = (autoPick: boolean, req: PlayRequest, stream?: RankedStream) => !stream && !autoPick && !req.resumable;
