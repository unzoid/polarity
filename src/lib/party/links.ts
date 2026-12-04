import { canEmbedOtherSites, os, type Os } from "../platform/device";
import type { PartyMedia } from "./messages";

export const LINK_PREFIX = "link:", LINK_MAX = 2048;
export const isLinkId = (id: string) => id.startsWith(LINK_PREFIX);
const STREAM_PATH = /\.(m3u8|mpd)$/i, YOUTUBE_ID = /^[\w-]{11}$/;
const YOUTUBE_HOSTS = new Set(["youtube.com", "www.youtube.com", "m.youtube.com", "youtube-nocookie.com", "www.youtube-nocookie.com"]);

const parseUrl = (input: string): URL | null => { try { return new URL(input); } catch { return null; } };
export const isStreamLink = (url: string) => { const u = parseUrl(url); return !!u && STREAM_PATH.test(u.pathname); };

export type LinkCheck = { ok: true; url: string } | { ok: false; reason: string };

export function checkLink(input: string): LinkCheck {
  const text = input.trim();
  if (!text) return { ok: false, reason: "Paste a link to a video." };
  if (text.length > LINK_MAX) return { ok: false, reason: "That link is too long." };
  const url = parseUrl(text);
  if (!url) return { ok: false, reason: "That isn't a link. Links start with https://" };
  if (url.protocol !== "https:" && url.protocol !== "http:") return { ok: false, reason: "Only web links (https://) can be watched together." };
  if (url.username || url.password) return { ok: false, reason: "This link has a sign-in in it. It would be shown to everyone, so it isn't shared." };
  const yt = youtubeId(url.href);
  return { ok: true, url: yt ? youtubeLink(yt) : url.href };
}

export function shortHash(text: string): string {
  let a = 0x811c9dc5, b = 0x01000193;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    a = Math.imul(a ^ c, 0x01000193) >>> 0;
    b = Math.imul(b ^ c, 0x811c9dc5) >>> 0;
  }
  return `${a.toString(16).padStart(8, "0")}${b.toString(16).padStart(8, "0")}`;
}

export const linkId = (url: string): string => `${LINK_PREFIX}${shortHash(url)}`;

export function linkLabel(url: string): string {
  if (youtubeId(url)) return "YouTube video";
  const u = parseUrl(url);
  if (!u) return url;
  try {
    const file = decodeURIComponent(u.pathname.split("/").filter(Boolean).pop() ?? "");
    return file ? `${u.host} · ${file}` : u.host;
  } catch { return url; }
}

export function linkMedia(url: string): PartyMedia {
  const id = linkId(url);
  return { type: "movie", metaId: id, videoId: id, url, label: linkLabel(url) };
}

export const partyRoute = (m: PartyMedia) =>
  ({ name: "player", type: m.type, metaId: m.metaId, videoId: m.videoId, ...(m.url ? { stream: { url: m.url, name: m.label } } : {}) }) as const;

export function youtubeId(url: string): string | undefined {
  const u = parseUrl(url);
  if (!u || (u.protocol !== "https:" && u.protocol !== "http:")) return undefined;
  const host = u.hostname.toLowerCase(), parts = u.pathname.split("/").filter(Boolean);
  let id: string | null | undefined;
  if (host === "youtu.be" || host === "www.youtu.be") id = parts.length === 1 ? parts[0] : undefined;
  else if (YOUTUBE_HOSTS.has(host)) {
    if (parts.length === 1 && parts[0] === "watch") id = u.searchParams.get("v");
    else if (parts.length === 2 && ["shorts", "live", "embed"].includes(parts[0])) id = parts[1];
  }
  return id && YOUTUBE_ID.test(id) ? id : undefined;
}

export const youtubeLink = (id: string) => `https://www.youtube.com/watch?v=${id}`;
export const youtubeLinkProblem = (url: string, o: Os = os): string | undefined =>
  !youtubeId(url) || canEmbedOtherSites(o) ? undefined : "On Android, YouTube videos open in YouTube, so they can't be watched together here.";
