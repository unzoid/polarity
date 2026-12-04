export type DiscordPresence = "off" | "app" | "title";

export interface DiscordActivity {
  details: string; state?: string; start?: number; end?: number;
  image?: string; imageText?: string;
  buttons?: { label: string; url: string }[];
  join?: { party: string; secret: string; size: [number, number]; ask: boolean };
}

export interface PresenceJoin { party: string; secret: string; members: number; ask: boolean }
export interface PresenceLinks { watch?: string; join?: PresenceJoin }
export interface Playing {
  name: string; poster?: string; episode?: { season: number; episode: number; title?: string };
  paused: boolean; ended: boolean; current: number; duration: number; rate: number;
}

export const PARTY_ROOM = 10;

const joinOf = (j: PresenceJoin): NonNullable<DiscordActivity["join"]> => ({
  party: j.party, secret: j.secret, size: [j.members, Math.max(PARTY_ROOM, j.members + 1)], ask: j.ask,
});

const episodeLine = (e: NonNullable<Playing["episode"]>) => {
  const code = e.season === 0 ? `Special ${e.episode}` : `S${e.season} E${e.episode}`;
  const title = e.title?.trim();
  return title && !/^episode \d+$/i.test(title) ? `${code} · ${title}` : code;
};

export function discordActivity(mode: DiscordPresence, p: Playing | null, now = Date.now(), links: PresenceLinks = {}): DiscordActivity | null {
  if (mode === "off" || !p || p.ended) return null;
  const rate = p.rate > 0 ? p.rate : 1;
  const times =
    !p.paused && p.duration > 0 && Number.isFinite(p.duration)
      ? { start: Math.round(now - (p.current * 1000) / rate), end: Math.round(now + ((p.duration - p.current) * 1000) / rate) }
      : {};
  const offer = links.join ? { join: joinOf(links.join) } : null;
  if (mode === "app") return { details: "Watching on Polarity", state: p.paused ? "Paused" : undefined, ...times, ...offer };
  const lines = [p.episode && episodeLine(p.episode), p.paused && "Paused"].filter(Boolean);
  return {
    details: p.name,
    state: lines.length ? lines.join(" · ") : undefined,
    ...times,
    ...(sharedPoster(p.poster) ? { image: p.poster, imageText: p.name } : {}),
    ...(offer ?? (links.watch ? { buttons: [{ label: "Watch in Polarity", url: links.watch }] } : {})),
  };
}

const POSTER_HOSTS = new Set(["image.tmdb.org", "images.metahub.space", "media.kitsu.app", "s4.anilist.co", "cdn.myanimelist.net", "artworks.thetvdb.com"]);

function sharedPoster(poster: string | undefined): poster is string {
  if (!poster) return false;
  try {
    const u = new URL(poster);
    return u.protocol === "https:" && POSTER_HOSTS.has(u.hostname) && !u.port && !u.username && !u.password && !u.search && !u.hash;
  } catch { return false; }
}

const DRIFT_MS = 3000;

export function sameActivity(a: DiscordActivity | null, b: DiscordActivity | null) {
  if (!a || !b) return a === b;
  const near = (x?: number, y?: number) => (x === undefined || y === undefined ? x === y : Math.abs(x - y) < DRIFT_MS);
  const urls = (x: DiscordActivity) => (x.buttons ?? []).map((b) => b.url).join(" ");
  const join = (x: DiscordActivity) => (x.join ? [x.join.party, x.join.secret, ...x.join.size, x.join.ask].join(" ") : "");
  return a.details === b.details && a.state === b.state && a.image === b.image && urls(a) === urls(b) && join(a) === join(b) && near(a.start, b.start) && near(a.end, b.end);
}
