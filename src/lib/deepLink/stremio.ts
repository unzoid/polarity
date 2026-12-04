import type { ContentType } from "../types";
import { decodeParts, isSharedId } from "./deepLink";

export type StremioLink =
  | { kind: "addon"; manifestUrl: string }
  | { kind: "title"; type: ContentType; id: string; videoId?: string }
  | { kind: "unknown"; local?: boolean };

export interface StremioOpen {
  enabled: boolean;
  openTitle: (type: ContentType, id: string, videoId?: string) => void;
  home: (note: string) => void;
  offerAddon: (manifestUrl: string) => void;
}

export const STREMIO_SCHEME = "stremio://";
export const isStremioLink = (link: string) => link.trim().toLowerCase().startsWith(STREMIO_SCHEME);
const episodeOf = (id: string, videoId: string) => videoId.startsWith(`${id}:`) && /^(:\d{1,4}){1,2}$/.test(videoId.slice(id.length));

export function parseStremioLink(link: string): StremioLink | null {
  const raw = link.trim();
  if (!isStremioLink(raw)) return null;
  const rest = raw.slice(STREMIO_SCHEME.length);
  const title = /^\/?detail\/([^?#]*)$/.exec(rest);
  if (title) {
    const [type, id = "", videoId, ...more] = decodeParts(title[1]);
    if ((type !== "movie" && type !== "series") || !isSharedId(id) || more.length) return { kind: "unknown" };
    return type === "series" && videoId && episodeOf(id, videoId) ? { kind: "title", type, id, videoId } : { kind: "title", type, id };
  }
  let url: URL;
  try { url = new URL(`https://${rest}`); } catch { return { kind: "unknown" }; }
  if (rest.startsWith("/") || url.username || url.password || url.hash || !url.pathname.endsWith("/manifest.json")) return { kind: "unknown" };
  return isLocalHost(url.hostname) ? { kind: "unknown", local: true } : { kind: "addon", manifestUrl: url.href };
}

export function isLocalHost(host: string) {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.+$/, "");
  if (h === "localhost" || /\.(localhost|local|lan|internal|home\.arpa)$/.test(h) || (!h.includes(".") && !h.includes(":"))) return true;
  const v4 = /^(\d{1,3})\.(\d{1,3})\.\d{1,3}\.\d{1,3}$/.exec(h);
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])];
    return a === 10 || a === 127 || a === 0 || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127);
  }
  return h.includes(":") && (h.startsWith("::") || /^f[cd]/.test(h) || /^fe[89ab]/.test(h) || h.startsWith("64:ff9b:"));
}

export const STREMIO_NOTES = {
  unknown: "Polarity can't open this link meant for Stremio.",
  local: "This add-on link points at this device or your local network. To install it, paste its address into Settings → Add-ons → Install from URL.",
  off: "A link meant for Stremio opened Polarity. To open these here, turn on Open Stremio links in Polarity in Settings → Add-ons.",
} as const;

export function openStremioLink(raw: string, to: StremioOpen): boolean {
  const link = parseStremioLink(raw);
  if (!link) return false;
  if (!to.enabled) to.home(STREMIO_NOTES.off);
  else if (link.kind === "addon") to.offerAddon(link.manifestUrl);
  else if (link.kind === "title") to.openTitle(link.type, link.id, link.videoId);
  else to.home(link.local ? STREMIO_NOTES.local : STREMIO_NOTES.unknown);
  return true;
}
