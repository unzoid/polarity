import { useEffect } from "react";
import { api } from "../../lib/api";
import { discordActivity, sameActivity, type DiscordActivity, type DiscordPresence, type PresenceLinks } from "../../lib/playback";
import type { Meta } from "../../lib/types";
import type { MediaLike } from "./mpvMedia";

const EVENTS = ["play", "pause", "playing", "seeking", "seeked", "ended", "loadedmetadata", "durationchange", "ratechange", "timeupdate"] as const;

export function useDiscordPresence(media: MediaLike | null, meta: Meta | undefined, videoId: string, mode: DiscordPresence, links: PresenceLinks = {}) {
  const name = meta?.name, poster = meta?.poster;
  const v = meta?.videos?.find((x) => x.id === videoId);
  const season = v?.season, episode = v?.episode, episodeTitle = v?.title;
  const { watch, join } = links;
  const joinParty = join?.party, joinSecret = join?.secret, joinMembers = join?.members, joinAsk = join?.ask;

  useEffect(() => {
    if (mode === "off" || !media || !name) return;
    let sent: DiscordActivity | null = null;
    let begun = media.currentTime > 0;
    const update = () => {
      begun ||= !media.paused;
      if (!begun) return;
      const next = discordActivity(mode, {
        name, poster,
        episode: season !== undefined && episode !== undefined ? { season, episode, title: episodeTitle } : undefined,
        paused: media.paused, ended: media.ended, current: media.currentTime, duration: media.duration, rate: media.playbackRate,
      }, Date.now(), {
        watch,
        join: joinParty && joinSecret && joinMembers !== undefined ? { party: joinParty, secret: joinSecret, members: joinMembers, ask: !!joinAsk } : undefined,
      });
      if (sameActivity(sent, next)) return;
      sent = next;
      void api.discordPresence(next);
    };
    update();
    for (const e of EVENTS) media.addEventListener(e, update);
    return () => {
      for (const e of EVENTS) media.removeEventListener(e, update);
      if (sent) void api.discordPresence(null);
    };
  }, [media, mode, name, poster, season, episode, episodeTitle, watch, joinParty, joinSecret, joinMembers, joinAsk]);
}
