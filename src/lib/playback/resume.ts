import type { Progress } from "../types";

export interface ResumeRule { resume: boolean; rewind: number; watchedFraction: number }

export const resumeFrom = (r: Pick<Progress, "position" | "duration"> | undefined, rule: ResumeRule): number | undefined =>
  !rule.resume || !r || r.position <= 30 || r.position / r.duration >= rule.watchedFraction ? undefined : Math.max(0, r.position - rule.rewind);

export const startPosition = (party: number | null | undefined, reached: number | undefined, saved: number | undefined): number | undefined =>
  party ?? reached ?? saved;
