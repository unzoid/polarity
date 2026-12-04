import { isTvCode, normalizeTvCode } from "../account/tvSignIn";
import { isJoinToken } from "../party/discordJoin";
import { checkLink } from "../party/links";
import { linkScheme } from "../platform/build";
import type { ContentType } from "../types";

export const SITE = "https://getpolar.app";
const MAX_AT = 24 * 60 * 60;
const MAX_NAME = 200;

export type DeepLink =
  | { kind: "title"; type: ContentType; id: string }
  | { kind: "tmdb"; type: ContentType; id: number }
  | { kind: "anime"; source: "anilist" | "mal"; id: number }
  | { kind: "party"; token: string }
  | { kind: "together"; url: string; at: number; name?: string }
  | { kind: "tv-sign-in"; code: string };

const SHARED_ID = /^(tt\d{1,10}|kitsu:\d{1,9})$/;
const TMDB_ID = /^tmdb:([1-9]\d{0,9})$/;
const NUMBER = /^[1-9]\d{0,9}$/;
export const isSharedId = (id: string) => SHARED_ID.test(id);

export const decodeParts = (path: string) =>
  path.split("/").map((p) => { try { return decodeURIComponent(p); } catch { return ""; } });

export function parseDeepLink(link: string, scheme: string = linkScheme): DeepLink | null {
  const text = link.trim();
  if (!text.startsWith(`${scheme}://`)) return null;
  const rest = text.slice(scheme.length + 3);
  if (rest.startsWith("together?")) return parseTogether(rest.slice("together?".length));
  const m = /^(title|anime|party|tv-sign-in)\/([^?#]*)$/.exec(rest);
  if (!m) return null;
  const parts = decodeParts(m[2]);
  if (m[1] === "title") {
    const [type, id = "", ...more] = parts;
    if ((type !== "movie" && type !== "series") || more.length) return null;
    const tmdb = TMDB_ID.exec(id);
    return tmdb ? { kind: "tmdb", type, id: Number(tmdb[1]) } : isSharedId(id) ? { kind: "title", type, id } : null;
  }
  if (m[1] === "anime") {
    const [source, id = "", ...more] = parts;
    return (source === "anilist" || source === "mal") && NUMBER.test(id) && !more.length ? { kind: "anime", source, id: Number(id) } : null;
  }
  if (m[1] === "tv-sign-in") {
    const code = m[2];
    return code === normalizeTvCode(code) && isTvCode(code) ? { kind: "tv-sign-in", code } : null;
  }
  return parts.length === 1 && isJoinToken(parts[0]) ? { kind: "party", token: parts[0] } : null;
}

export const tvSignInLink = (code: string, scheme: string = linkScheme) => `${scheme}://tv-sign-in/${normalizeTvCode(code)}`;

function parseTogether(query: string): DeepLink | null {
  if (query.includes("#")) return null;
  const q = new URLSearchParams(query);
  if ([...q.keys()].some((k) => !["u", "t", "n"].includes(k)) || q.getAll("u").length !== 1 || q.getAll("t").length > 1 || q.getAll("n").length > 1) return null;
  const link = checkLink(q.get("u")!);
  if (!link.ok) return null;
  const t = q.get("t") ?? "0";
  if (!/^\d{1,6}$/.test(t)) return null;
  const name = (q.get("n") ?? "").replace(/\s+/g, " ").replace(/[\p{Cc}\p{Cf}]/gu, "").trim().slice(0, MAX_NAME);
  return { kind: "together", url: link.url, at: Math.min(Number(t), MAX_AT), ...(name ? { name } : {}) };
}

export const watchPage = (type: ContentType, id: string) => (isSharedId(id) ? `${SITE}/watch/?${new URLSearchParams({ type, id })}` : null);
export const partyPage = (token: string) => `${SITE}/party/?${new URLSearchParams({ t: token })}`;
