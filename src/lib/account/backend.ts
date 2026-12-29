/** Account provider contract (`AccountBackend`). The app only talks to this interface. */
import type { AnimeLink } from "../library/identity";
import type { ContentType, Progress, SyncLibraryItem } from "../types";
import { count, isRecord, str } from "../parse";
import { normalizeAvatar, type AvatarId } from "./avatars";
import type { TvClaim, TvSignInRequest } from "./tvSignIn";
import { readLock, type ProfileLock } from "./profileLock";
export type { ProfileLock } from "./profileLock";

export interface AccountUser { id: string; email: string; newEmail?: string; }
export interface Authenticator { id: string; name: string; }
export interface Passkey { id: string; name: string; createdAt: string; lastUsedAt?: string; }
export interface AuthenticatorSetup { id: string; qr: string; secret: string; }
export interface Profile { id: string; name: string; avatar: AvatarId; position: number; lock?: ProfileLock; }
export type ProfileInput = Pick<Profile, "name" | "avatar">;

export function readProfile(v: unknown): Profile | undefined {
  const id = isRecord(v) ? str(v.id) : undefined;
  if (!isRecord(v) || !id) return;
  const lock = readLock(v.lock);
  return { id, name: str(v.name) ?? "", avatar: normalizeAvatar(str(v.avatar) ?? ""), position: count(v.position) ?? 0, ...(lock && { lock }) };
}

export type AccountErrorCode =
  | "invalid_email" | "invalid_code" | "email_taken" | "rate_limited" | "captcha_needed"
  | "profile_limit" | "playlist_limit" | "library_limit" | "progress_limit" | "anime_links_limit"
  | "settings_too_large" | "friends_off" | "friend_code_unknown" | "friend_self"
  | "friend_limit" | "friend_requests_limit" | "friend_tries_limit" | "friend_invite_limit"
  | "not_set_up" | "cancelled" | "network" | "unknown";

export class AccountError extends Error {
  constructor(public code: AccountErrorCode, message: string) { super(message); }
}

export interface SyncChanges { library: SyncLibraryItem[]; progress: Progress[]; links: AnimeLink[]; }
export interface PulledChanges { library: SyncLibraryItem[]; progress: Progress[]; links: AnimeLink[] | null; cursor: string | null; }
export interface PushResult { links: boolean; unsent: string[]; full?: { kinds: (keyof SyncChanges)[]; error: AccountError }; }
export interface RemotePlaylist { id: string; name: string; items: Uint8Array; deleted: boolean; updatedAt: number; }
export interface RemoteSettings { data: Record<string, unknown>; updatedAt: number; }

export const isLimit = (e: unknown): e is AccountError =>
  e instanceof AccountError && ["library_limit", "progress_limit", "anime_links_limit", "playlist_limit"].includes(e.code);

export interface PartyPresence {
  id: string; name: string; avatar: string; joinedAt: number; waiting: boolean;
  away?: boolean; buffering?: boolean; knock?: boolean; seq?: number;
  /** The same for one account in one room, however often it joins. */
  who?: string;
}
export interface PartyLink {
  send(message: Record<string, unknown>): void;
  track(presence: PartyPresence): void;
  reconnect(): void;
  close(): void;
}
export interface PartyHandlers {
  onMessage(message: Record<string, unknown>): void;
  onPresence(members: PartyPresence[]): void;
  onStatus(status: "joined" | "error" | "closed", detail?: { setup: boolean; message: string }): void;
}

export interface FriendEntry { id: string; name: string; avatar: AvatarId; state: "pending" | "accepted" | "blocked"; incoming: boolean; }
export interface FriendPrivacy { online: boolean; watching: boolean; join: boolean; }
export interface FriendSettings extends FriendPrivacy { code: string; }
export type FriendRequestResult = "sent" | "accepted" | "already" | "blocked";
export interface FriendPresence {
  id: string; seq: number; party?: string;
  watching?: { type: ContentType; metaId: string; title: string; label?: string };
}
export interface FriendsHandlers {
  onPresence(friendId: string, presence: FriendPresence | null): void;
  onInvite(invite: { from: string; party: string }): void;
  onChanged(): void;
}
export interface FriendsLink { track(presence: FriendPresence | null): void; follow(friendIds: string[]): void; close(): void | Promise<unknown>; }

export interface AccountBackend {
  readonly name: string;
  party: { connect(code: string, me: PartyPresence, handlers: PartyHandlers): PartyLink };
  friends: {
    settings(profileId: string): Promise<FriendSettings | null>;
    on(profileId: string): Promise<FriendSettings>;
    defaultOn(profileId: string): Promise<FriendSettings | null>;
    off(profileId: string): Promise<void>;
    resetCode(profileId: string): Promise<string>;
    setPrivacy(profileId: string, privacy: FriendPrivacy): Promise<void>;
    list(profileId: string): Promise<FriendEntry[]>;
    request(profileId: string, code: string): Promise<FriendRequestResult>;
    respond(profileId: string, otherId: string, accept: boolean): Promise<void>;
    remove(profileId: string, otherId: string): Promise<void>;
    block(profileId: string, otherId: string): Promise<void>;
    unblock(profileId: string, otherId: string): Promise<void>;
    invite(profileId: string, otherId: string, party: string): Promise<void>;
    connect(profileId: string, handlers: FriendsHandlers): FriendsLink;
  };
  auth: {
    current(): Promise<AccountUser | null>;
    onChange(cb: (user: AccountUser | null) => void): () => void;
    sendCode(email: string, captchaToken?: string): Promise<void>;
    verifyCode(email: string, code: string): Promise<AccountUser>;
    signOut(): Promise<void>;
    deleteAccount(): Promise<void>;
    changeEmail(email: string): Promise<void>;
    confirmEmailChange(address: string, code: string): Promise<AccountUser>;
    refreshUser(): Promise<AccountUser | null>;
  };
  passkeys: {
    supported(): boolean;
    list(): Promise<Passkey[]>;
    register(friendlyName?: string): Promise<Passkey>;
    signIn(opts?: { captchaToken?: string; signal?: AbortSignal; conditional?: boolean }): Promise<AccountUser>;
    remove(id: string): Promise<void>;
  };
  twoStep: {
    list(): Promise<Authenticator[]>;
    pending(): Promise<Authenticator[]>;
    add(): Promise<AuthenticatorSetup>;
    confirmAdd(id: string, code: string): Promise<void>;
    cancelAdd(id: string): Promise<void>;
    verify(id: string, code: string): Promise<AccountUser>;
    remove(ids: string[], proof: { id: string; code: string }): Promise<void>;
  };
  tvSignIn: {
    start(device: string): Promise<TvSignInRequest>;
    claim(poll: string): Promise<TvClaim>;
    finish(tokenHash: string): Promise<AccountUser>;
    look(code: string): Promise<string>;
    answer(code: string, approve: boolean): Promise<void>;
  };
  profiles: {
    list(): Promise<Profile[]>;
    create(input: ProfileInput & { position: number }): Promise<Profile>;
    update(id: string, patch: Partial<ProfileInput>): Promise<Profile>;
    remove(id: string): Promise<void>;
    setLock(id: string, patch: Partial<ProfileLock>): Promise<Profile>;
  };
  reauth: { start(captchaToken?: string): Promise<void>; verify(code: string): Promise<void> };
  sync: { pull(profileId: string, cursor: string | null): Promise<PulledChanges>; push(profileId: string, changes: SyncChanges): Promise<PushResult> };
  settings: { get(profileId: string): Promise<RemoteSettings | null>; put(profileId: string, settings: RemoteSettings): Promise<number | null> };
  playlists: {
    pull(profileId: string, cursor: string | null): Promise<{ playlists: RemotePlaylist[]; cursor: string | null }>;
    push(profileId: string, playlists: RemotePlaylist[]): Promise<void>;
  };
}
