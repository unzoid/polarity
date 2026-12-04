import type { Priority } from "../net/limiter";
import { ApiError, SignedOutError } from "../syncCore/http";

export type ListStatus = "CURRENT" | "PLANNING" | "COMPLETED" | "DROPPED" | "PAUSED" | "REPEATING";
export const LIST_STATUSES: readonly ListStatus[] = ["CURRENT", "PLANNING", "COMPLETED", "PAUSED", "DROPPED", "REPEATING"];

export interface ListEntry {
  id: number; mediaId: number; status: ListStatus; progress: number; score: number; repeat: number; updatedAt: number;
  episodes?: number | null; isAdult?: boolean; format?: string; title?: string; poster?: string; createdAt?: number;
}

export interface Viewer { id: number; name: string; scoreFormat: string; adult: boolean }
export interface EntryChange { status?: ListStatus; progress?: number; score?: number; repeat?: number }
export interface RelayRequest { method: "GET" | "PATCH" | "DELETE"; path: string; query: [string, string][]; form: [string, string][]; token: string }
export type Relay = (req: RelayRequest) => Promise<{ status: number; body: string }>;
export interface Caller { token: string; fetch?: typeof fetch; priority?: Priority; signal?: AbortSignal; relay?: Relay }

export class SignedOut extends SignedOutError { constructor(service = "AniList") { super(service, "SignedOut"); } }
export class ListError extends ApiError { constructor(message: string, status: number) { super(message, status, "ListError"); } }

export const isStatus = (v: unknown): v is ListStatus => typeof v === "string" && (LIST_STATUSES as readonly string[]).includes(v);
