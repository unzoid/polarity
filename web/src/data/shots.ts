/**
 * Pictures of the app, made by `scripts/web-shots.ts`. The width and height are those of the file. There is one with
 * half as many pixels too, unless the picture is only shown small.
 */
export type Shot = { name: string; width: number; height: number; alt: string; isOne?: boolean };

/** On an iPad that lies on its side, and on one that stands upright. */
const wide = (name: string, alt: string): Shot => ({ name, width: 2400, height: 1800, alt });
const tall = (name: string, alt: string): Shot => ({ name, width: 1620, height: 2160, alt });

export const SHOTS = {
  home: wide("home", "Home in Polarity: Tears of Steel with a Play button, and below it what somebody is still watching"),
  rabbit: wide("search-rabbit", "Search results. The words are “rabbit takes on three bullies”, and Big Buck Bunny comes first"),
  mystery: wide("search-mystery", "Search results. The words are “slow burn mystery movie”, and eight mysteries come first"),
  moon: wide("search-moon", "Search results. The words are “first people to walk on the moon”, and Apollo comes first"),
  anime: wide("anime", "The Anime page, with this season’s shows in a row"),
  film: wide("film", "Sintel in the player, with the timeline at the bottom"),

  sources: wide("sources", "Five files of one film. The one in 4K and HDR is marked as the best match"),
  skip: wide("skip", "The Earth above the Moon in the player, with a Skip Intro button above the timeline"),
  again: wide("again", "An astronaut on the Moon, with Say Again above and the subtitle “Houston, Tranquility Base here. The Eagle has landed.”"),
  two: wide("two", "The same astronaut, with the subtitle in English and below it in Dutch"),
  small: { name: "small", width: 1200, height: 675, alt: "The astronaut in a small window with a pause button and a timeline", isOne: true },
  next: wide("next", "The end of an episode, with a card for the next one: Apollo 16"),

  library: tall("library", "My list: a grid of short films, space documentaries and anime"),
  calendar: tall("calendar", "The calendar: the new episodes of a week, day by day"),
  playlists: tall("playlists", "Five playlists: Blender films, Space, With Bo, Sunday and Short ones"),
  downloads: tall("downloads", "Downloads: two episodes on their way, and four titles that are ready"),
  profiles: tall("profiles", "Who’s Watching: the profiles Ada, Bo, Charlie and Dee"),
  ratings: tall("ratings", "The ratings of two seasons, one box for each episode"),

  party: { name: "party", width: 2240, height: 1400, alt: "A watch party on top of the film, with four people and their chat" },
  tv: { name: "tv", width: 2880, height: 1620, alt: "TV mode: a large picture of Apollo, with Play chosen" },
} satisfies Record<string, Shot>;
