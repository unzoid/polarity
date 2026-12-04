export interface NowPlayingText { title: string; subtitle?: string }
export interface NowPlayingEpisode { season: number; episode: number; title?: string }

export function nowPlayingText(name: string, episode?: NowPlayingEpisode): NowPlayingText {
  if (!episode) return { title: name };
  const code = episode.season === 0 ? `Special ${episode.episode}` : `S${episode.season} E${episode.episode}`;
  const own = episode.title?.trim();
  return own && own !== name ? { title: own, subtitle: `${name} · ${code}` } : { title: name, subtitle: code };
}
