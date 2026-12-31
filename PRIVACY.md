# Privacy Policy

Last updated: 31/12/2026

Polarity is a media player. This page says what it stores about you, where, and who else your device talks to while
you use it. It's written from what the app does today; where something isn't settled yet, it says so. The app for
computers was made anew in version 0.26, and what is only true of older ones is marked as such.

## Who is responsible

The Polarity project, run by the maintainers of the
[github.com/unzoid/polarity](https://github.com/unzoid/polarity) repository. For anything about your data (a question,
a copy of it, a correction, deletion) write to support@getpolar.app, or open an issue on that repository
for anything that isn't private.

## In short

- You can use Polarity without an account. Then nothing about you leaves your device except what the services in
  [Services your device talks to](#services-your-device-talks-to) need to answer it.
- With an account, your profiles, library, watch progress, playlists and settings are kept on Polarity's account
  server so they sync between your devices.
- Polarity has no ads, tracking or analytics, and doesn't sell your data.

## What the account server stores

The account server runs on [Supabase](https://supabase.com). Hosted in the EU: Supabase's eu-west-3 region (Paris,
France). When you sign in, it keeps:

- **Your email address**, which you sign in with (a login code is emailed to you; there's no password), and the
  times you signed in. Supabase's sign-in service also keeps its own logs of requests, which include your IP address;
  those logs are kept for 1 day.
- **Signing in on a TV with a code** (Settings → Account → Sign in a TV): while a code is waiting, at most five
  minutes, the server keeps the kind of device that asked (for example "Android TV"), a scrambled form of its IP
  address (to limit how many codes one address can ask for) and, once you approve, which account approved it. It's
  deleted when the TV signs in, or when the code expires. Each code you look up is counted for ten minutes, to stop
  guessing.
- **Profiles:** each profile's name and the avatar picked for it (one of the app's built-in pictures, never a photo).
- **Library:** which titles are in each profile's library, by id (for example an IMDb or Kitsu id), and when they
  were added. Not their names or pictures.
- **Watch progress and history:** for each title, the episode you were on, how far in, its length, and when.
- **Anime links:** which anime entries count as the same show for each profile (AniList, MyAnimeList and Kitsu
  ids).
- **Playlists:** their names and the titles in them.
- **Friends** (see [Friends](#friends)), for each profile with Friends on: its friend code and what its friends may
  see; who it asked, who asked it, its friends and who it blocked; and that Friends was turned on or off for it once,
  so a profile that turned it off keeps it off. Friend codes tried that nobody has, and invites sent, are counted per
  account for an hour, to stop guessing and flooding.
- **Settings**, including **API keys and add-on links** you entered. These are readable by the server, so by its
  operators, **unless you set a passphrase in Settings → Account**: then they're encrypted on your device before
  they're sent, and only a device with the passphrase can read them.

Polarity's account server doesn't keep what you search for, which sources you picked, stream links, subtitles, your
downloads or your local files.

**How long:** until you delete it. Removing a title or playlist leaves a small marker so your other devices remove it
too; markers older than 90 days are cleared when a profile reaches its size limit. Backups of the account server are
kept for 1 day, so something you delete is gone from them a day later.

## What stays on your device

When you upgrade from desktop version 0.25 or earlier, Polarity makes a local copy of your library
(`polarity.before.json`) before importing your data. The old web storage may also contain settings and
sign-in data. After a successful import, Polarity keeps these files for 30 days and then removes them
the next time it runs long enough to finish cleanup. If the import fails, the backup stays on the device.

These never go to the account server:

- **The log** (`polarity.log` on a computer, `polar.log` on Android, at most 1 MB plus one older copy). It records what
  went wrong, never your keys, add-on or stream links, or what you watch. It leaves your device only if you copy it
  yourself, for example with "Copy details" on a playback error on Android, which is redacted the same way.
- **Recent searches**, while "Remember recent searches" is on (Settings → Browsing). On a computer it's "Remember
  searches" in Settings → Catalog.
- **Notifications**, if you turn any on (Settings → Notifications, off by default): which episodes of the shows you
  follow were already out, so the next check can tell what's new. The checks look those shows up as title pages do;
  the notes are shown by your system, and there is no notification server.
- **Picked tracks**, on Android: the audio track, subtitles and subtitle delay you pick for a source, so they come back
  when that source plays again; up to 500 sources, stored without the link or the title. Settings → About → Cache shows
  and clears them, and resetting a title's progress removes its own.
- **Caches** of catalog and anime data (most kept up to a day, the anime id list a week). Settings → About → Cache, on a
  computer Settings → Storage, shows and clears them.
- **Downloads**, **local files** you open (and their Recent files list and where you stopped in them), and the
  **Stremio export file** if you import one: it's read on your device and only the library and add-ons you choose are
  kept.
- The **Letterboxd export** if you import one: it's read on your device. Each film's title and year is looked up in the
  catalog (TMDB or Cinemeta), as a search would be, and nothing is sent to Letterboxd. Only the library and watched
  films you import are kept.
- A **Letterboxd list** you import as a playlist: when you paste its link, your device reads the list's page on
  letterboxd.com (as opening it in a browser would) for its name and films, then looks each film up in the catalog.
  Only the playlist you make is kept.
- **API keys and add-on links** on your device are kept in the system's keychain where there is one.
- **Discord status** talks only to the Discord app on the same computer, while something plays. By default it shows
  only that you're watching something in Polarity, no title; in Settings → Services → Discord status you can turn it
  off, or choose to show the title you're watching. What it shows appears on your Discord profile, so Discord and the
  people who can see your profile see it, under [Discord's privacy policy](https://discord.com/privacy). It carries no
  stream links, add-on links or anything about you.

  Up to version 0.25 it was set in Settings → Playback → Show on Discord, and people who see it may also see:
  - **Watch in Polarity** (only when it shows the title, and not in a watch party others can join from Discord):
    a link to a page on getpolar.app carrying the title's public id (IMDb's or Kitsu's), which opens that title in
    their own Polarity. That page only opens Polarity on the visitor's computer (or offers the download): it looks
    nothing up about you or the title.
  - **Discord's Join** (only while you're in a watch party and "Who can join from Discord" isn't Nobody; "Ask to
    Join" with "Ask me"): the activity then also carries how many people are in the party, a random id for the
    party on Discord, and a random join token, not your party code. Discord hands the token to the Polarity of a
    friend who presses Join. A token is replaced every ten minutes and stops working ten minutes after that, or
    when you leave the party. Their Polarity asks yours to join, under the name of their Polarity profile; with
    "Ask me" (the default) you see that name and allow or decline, with "Anyone who sees it" they're let in.
    Only someone let in receives the party code, encrypted so that only their app can read it. When a friend
    asks to join through Discord, your Polarity accepts it on Discord at once, so that the decision is yours in
    Polarity; it reads nothing about them from Discord beyond the request.

  Neither carries stream links, add-on links or anything about you.
- **Casting to a TV** (when you choose Cast in the player): your device looks for TVs with Chromecast or AirPlay on your
  own network. The one you pick is told the title, its picture and where to read the video: at its source, whose
  server then sees the TV's request, or on your computer, which hands the video on within your network for as long as
  it plays there. A TV that asks for a code is remembered in the system's keychain where there is one.
- **Starting Polarity from Discord**, up to version 0.25: so that Discord can start Polarity when you press Join on a
  friend's profile, the desktop app registers itself with Discord as the app to start for Polarity's Discord
  application, as Discord's own developer library does: a `discord-<application id>` link registration for your user on
  Windows (registry) and Linux (a hidden desktop file), and a small file in Discord's own folder on macOS
  (`~/Library/Application Support/discord/games`). It names only the Polarity program; nothing is sent anywhere. Newer
  versions add no such registration, and leave one that is there.

- **The browser extension "Open in Polarity"**, if you install it, runs only on the film, TV, anime and YouTube
  sites it lists. There it reads the page's address and, where that alone doesn't say which title it is, the
  page's links to the title's IMDb and TMDB pages; on a YouTube video, also the video's title and where it's
  playing. It sends nothing anywhere itself and stores nothing. Its buttons open a page on getpolar.app that
  hands the title or video to Polarity on your computer: for a title, the page's address carries the title's
  public id (as Watch in Polarity above); for a video to watch together, the video's link is in the part of the
  address after `#`, which browsers don't send to the website. Polarity shows the link and asks before a watch
  party starts with it.

**Android's system backup:** on Android, the system's own backup, if it's on, may copy Polarity's library, watch
progress and settings to your Google account, as it does for other apps, under
[Google's privacy policy](https://policies.google.com/privacy). It never copies your keys, add-on links or sign-ins:
Polarity keeps those out of it. You can turn backups off in your phone's settings.

## Services your device talks to

Polarity looks titles up by contacting these services **directly from your device**. Each sees your IP address and
what it's asked for (usually a title id or a search), and uses your key where you entered one. Their own privacy
terms apply:

- **Catalogs and details:** TMDB, Cinemeta, IMDb, AniList, ani.zip, the Fribb anime list (on GitHub), Jikan
  (MyAnimeList), Anime Filler List, and the image hosts they point to.
- **Ratings, skip times and previews:** MDBList, OMDb, AniSkip, IntroDB, Seekr (the ones with keys only when you've
  entered a key).
- **Subtitles:** the OpenSubtitles add-on Polarity starts with, and any subtitle add-ons you install.
- **Your own add-ons:** the add-ons you install are run by other people. They see your IP address and which titles
  you ask them about. Add-ons with a catalog that takes a search also receive what you type in search. Polarity
  doesn't choose, check or vouch for them.
- **Torrent playback:** while a torrent source plays (and afterwards, only if you turned on Keep sharing after playback), the
  other people in that torrent see your IP address and which pieces of the file you download and upload. On a computer
  nothing is uploaded since version 0.26.
- **Linked list accounts:** only for a profile that links an AniList or MyAnimeList account in Settings → Services.
  The anime episodes and films it watches, and the changes you make on an anime's page, go to that service under
  your account, and its list is read to show and import it. The sign-in and what is read from the list stay on your
  device (the system's keychain where there is one) and never go to Polarity's account server. Unlinking removes them.
- **Trakt:** only for a profile that links a Trakt account in Settings → Services. While it plays a film or an
  episode that has an IMDb id, Trakt is told what is playing and how far along it is (Trakt shows this as "watching
  now" on your profile, as public as your Trakt profile is); what you finish or mark watched goes to your Trakt
  history, and ratings you give on a title page go to Trakt. With the watchlist switch on, titles you add to or remove
  from your library are added to or removed from your Trakt watchlist. Your Trakt history, watchlist and ratings are
  read to import them and to bring in what you watch elsewhere. Anime played from Kitsu ids aren't sent. The sign-in
  stays on your device (the system's keychain where there is one) and never goes to Polarity's account server;
  unlinking revokes it and removes it.
- **Simkl:** only for a profile that links a Simkl account in Settings → Services. While it plays a film or an
  episode that has an IMDb id, or an anime played from a Kitsu id, Simkl is told what is playing and how far along it
  is; what you finish or mark watched goes to your Simkl history, and the list and rating you pick on a title page go
  to Simkl. With the Plan to Watch switch on, titles you add to your library are added to Simkl's Plan to Watch, and
  titles you remove leave it while they are still there. Your Simkl lists, history and ratings are read to show them,
  to import them and to bring in what you watch elsewhere. The sign-in stays on your device (the system's keychain
  where there is one) and never goes to Polarity's account server; unlinking revokes it and removes it.
- **Updates and the add-on list:** GitHub, to check for and download updates and to load the list of add-ons in
  Settings.
- **Sign-in check:** Cloudflare Turnstile, only if the account server asks for one before sending a login code.
- **Trailers and YouTube links:** IMDb's video files, or YouTube's player in its privacy-enhanced mode
  (youtube-nocookie.com), when you open a trailer or play a YouTube link put on with "Watch a link". On a computer,
  since version 0.26, a trailer on YouTube opens in your browser instead. Since version 0.28, a YouTube link plays in
  Polarity's own player there: yt-dlp, a separate program on your computer, asks YouTube for the video, and the video
  and its subtitles come from YouTube's servers, without an account or cookies. YouTube sees your IP address and which
  video it is. If yt-dlp is missing, Polarity asks before it downloads it from GitHub, with Deno if that is needed too.

The full list of data sources, with what each is used for, is in Settings → About → Credits.

## Watch parties

A watch party needs an account. Its messages pass through the account server's live connection; Polarity doesn't
store them. The other members see:

- each member's profile name and avatar, and who is host;
- what is playing (the title and episode), play, pause and position, and whether someone is loading;
- the name of the release you're playing, so others can pick the same one, but **never its stream link**. The one
  exception is a link you paste with "Watch a link": that link is sent to the members so their players can open it.

Anyone with the party code can join until the host locks the party.

## Friends

Friends is on for a new profile until you turn it off in Settings → Account → Friends, on a computer in the options of
the Friends page (profiles made before it became the default keep what they had). A profile with Friends on has a friend code; someone who has the code can send it a
friend request, which you accept or decline. You can remove or block a friend at any time.

Your friends (only those you accepted) see your profile name and avatar and, while the app is open:

- **that you're online**, while "Who sees you're online" is Friends (the default). With Nobody you look offline to
  them and nothing below is shown;
- **the watch party you're in**, so they can join it from their list, while "Friends can join your watch party" is on
  (the default);
- **what you're watching** (the title and episode), only while "Who sees what you watch" is Friends. It starts at
  Nobody.

This travels over the account server's live connection and isn't stored. A friend can invite you into their watch
party; an invite carries the party code, never what plays or a stream link.

## Your rights

Under the GDPR you can:

- **See** the data kept about you, and **get a copy** of it: write to the contact address above.
- **Correct** it: most of it you can change in the app (profiles, library, settings); for the rest, write to us.
- **Delete** it: Settings → Account → Delete account removes your account and everything stored with it on the
  account server, straight away. You can also ask by email.
- **Object** to how it's used, or ask us to limit it.
- **Complain** to the Dutch data protection authority, the
  [Autoriteit Persoonsgegevens](https://autoriteitpersoonsgegevens.nl), or the one where you live.

## Changes

When this policy changes, the new version is published here with its date, and the app's links lead to it.
