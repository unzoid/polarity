/** Pictures of the app, made by `scripts/web-shots.ts`. Each is there 1440 and 2880 pixels wide. */
export type Shot = { name: string; width: number; height: number; alt: string };

const shot = (name: string, height: 1620 | 1740 | 1800, alt: string): Shot => ({ name, width: 2880, height, alt });

export const SHOTS = {
  home: shot("home", 1740, "Home in Polarity: Big Buck Bunny with a Play button, and below it what somebody is still watching"),
  seek: shot("seek", 1620, "Big Buck Bunny in the player, with a small picture of the film above the timeline"),
  search: shot("search", 1800, "Search in Polarity: somebody typed “animated rabbit vs three bullies”, and Big Buck Bunny comes first"),
  library: shot("library", 1800, "The library in Polarity: a grid of short films, space documentaries and anime"),
  player: shot("player", 1620, "Big Buck Bunny in the player"),
  tv: shot("tv", 1620, "TV mode: large cards, and a white ring around the one that is chosen"),
  anime: shot("anime", 1800, "The Anime page in Polarity, with this season’s shows in a row"),
};

/** A close view of a part of the app, once in the size it is needed. */
export type Part = { name: string; width: number; height: number; alt: string };

export const PARTS = {
  party: { name: "party", width: 1260, height: 1428, alt: "A watch party with four people and their chat" },
  subtitles: { name: "subtitles", width: 1800, height: 1064, alt: "The menu of the player, with a list to choose the second subtitles from" },
  skip: { name: "skip", width: 1800, height: 1066, alt: "Saturn in the player, with a Skip Intro button above the timeline" },
  again: { name: "again", width: 1800, height: 1066, alt: "Say again, over an astronaut on the Moon, with the subtitle “Houston, Tranquility Base here. The Eagle has landed.”" },
  next: { name: "next", width: 1800, height: 1064, alt: "The end of an episode, with a card for the next one: Apollo 16" },
  small: { name: "small", width: 1440, height: 810, alt: "Big Buck Bunny in a small window with a pause button and a timeline" },
  sources: { name: "sources", width: 1800, height: 1066, alt: "Five files of one film. The one in 4K and HDR is marked as the best match" },
  languages: { name: "languages", width: 1800, height: 1064, alt: "The list of languages in the settings, each in its own script" },
  calendar: { name: "calendar", width: 1788, height: 1059, alt: "Thursday to Saturday in the calendar, with the episodes of each day" },
  downloads: { name: "downloads", width: 1716, height: 1014, alt: "Three downloaded episodes of a show" },
  profiles: { name: "profiles", width: 1800, height: 1066, alt: "Who’s Watching: the profiles Ada, Bo, Charlie and Dee" },
  playlists: { name: "playlists", width: 1596, height: 945, alt: "Four playlists: Blender films, Space, Sunday and Short ones" },
  ratings: { name: "ratings", width: 1680, height: 993, alt: "The ratings of two seasons, one box for each episode" },
} satisfies Record<string, Part>;
