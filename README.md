<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/polarity-colored.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/polarity-black.svg">
    <img src="assets/brand/polarity-colored.svg" alt="Polarity" width="260">
  </picture>
</p>

<p align="center">
  A player and library for shows, movies and anime, for Windows, macOS and Linux.<br>
  It plays streams from add-ons you install that use the Stremio add-on protocol; it isn't made or endorsed by Stremio.
</p>

<p align="center">
  <a href="https://ko-fi.com/polarityapp"><img src="https://ko-fi.com/img/githubbutton_sm.svg" alt="Support Polarity on Ko-fi"></a>
</p>

<p align="center">
  <a href="https://github.com/unzoid/polarity/actions/workflows/ci.yml"><img src="https://github.com/unzoid/polarity/actions/workflows/ci.yml/badge.svg?branch=master" alt="CI status"></a>
  <a href="https://github.com/unzoid/polarity/releases/latest"><img src="https://img.shields.io/github/v/release/unzoid/polarity?label=release" alt="Latest release"></a>
  <a href="https://github.com/unzoid/polarity/releases"><img src="https://img.shields.io/github/downloads/unzoid/polarity/total?label=downloads" alt="Total downloads"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-555" alt="Platforms: Windows, macOS, Linux">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-555" alt="Licence: MIT"></a>
</p>

<p align="center">
  <img src="readme-images/home.webp" alt="Polarity's home screen, with the open movie Sintel featured" width="900">
  <br>
  <sub>Pictures from the Blender Foundation's open movies, under <a href="https://creativecommons.org/licenses/by/3.0/">CC BY 3.0</a>:
  <i>Sintel</i>, © copyright Blender Foundation | durian.blender.org;
  <i>Tears of Steel</i>, (CC) Blender Foundation | mango.blender.org;
  <i>Big Buck Bunny</i>, (c) copyright 2008, Blender Foundation / www.bigbuckbunny.org.
  Every other title on screen is made up.</sub>
</p>

Polarity is a player for media you're entitled to watch. It doesn't host, provide, index or recommend
content, and it comes with nothing to play from: you choose the add-ons you install.

**Contents:** [Download](#download) · [What's in it](#whats-in-it) · [Getting started](#getting-started) ·
[Your data](#your-data) · [FAQ](#faq) · [Building from source](#building-from-source) · [Contributing](#contributing) ·
[Licence](#licence) · [Donate](#donate) · [Data sources](#data-sources)

## Download

Installers are on the [releases page](https://github.com/unzoid/polarity/releases/latest). On Windows and macOS,
and on Linux as an AppImage, the app updates itself when a new version is out.

| Platform | File | Needs |
|---|---|---|
| Windows | `Polarity-<version>-Windows-x64-setup.exe` | Windows 10 or 11, 64-bit |
| macOS | `Polarity-<version>-macOS-arm64.dmg` | macOS 26 or later on Apple Silicon |
| Linux | `Polarity-<version>-Linux-x64.AppImage`, `.deb` or `.rpm` | 64-bit, with glibc as new as Ubuntu 22.04's. The `.deb` and `.rpm` install libmpv. For the AppImage, install libmpv with your package manager. |
| Android (preview) | `Polarity-<version>-Android-arm64-debug.apk` | A debug build for 64-bit phones; doesn't update itself yet |
| iOS (preview) | `Polarity-<version>-iOS-arm64-unsigned.ipa` | Unsigned: installs only once you sign it yourself |

> [!NOTE]
> Not every release carries every platform yet: the releases page lists what each one has. The Windows
> installer isn't code-signed yet, so SmartScreen may warn before it runs. The macOS app isn't notarized:
> if macOS won't open it, choose **Open Anyway** in System Settings → Privacy & Security.

## What's in it

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="readme-images/show.webp" alt="A made-up show's page: its picture, what it is about, and a list of episodes with the next one marked">
      <h3>Browse</h3>
      <ul>
        <li>Home with featured titles, Continue Watching and trending rows</li>
        <li>Pages for movies, shows and anime, sorted into categories</li>
        <li>Search by name or by what a title is about, with recent searches</li>
        <li>Badges for new seasons, the most popular titles and great awards</li>
        <li>IMDb ratings; scores from Rotten Tomatoes, Metacritic and others with your own MDBList or OMDb key</li>
        <li>A show's episode ratings season by season, as a table or a line</li>
        <li>Trailers, and pages for cast and crew with their other titles</li>
        <li>An age limit for a profile that hides titles rated above it (with a TMDB key)</li>
        <li>A calendar of the shows you follow, and notifications when an episode comes out or a download finishes (off until you turn them on)</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <img src="readme-images/player.webp" alt="The player: a frame of Sintel with the title above it and a glass bar with the timeline and the buttons below">
      <br>
      <sub><i>Sintel</i>, © copyright Blender Foundation | durian.blender.org, <a href="https://creativecommons.org/licenses/by/3.0/">CC BY 3.0</a></sub>
      <h3>Watch</h3>
      <ul>
        <li>Plays most files with mpv, HDR and Dolby Vision included</li>
        <li>Sources, episodes, subtitles, sound and speed from the player bar, and a Next Episode button</li>
        <li>Picks the best source by your rules, or shows the list with filters and what each source carries</li>
        <li>Skips intros and recaps, and filler episodes in anime</li>
        <li>Pictures of the film as you point at the timeline</li>
        <li>Two subtitles at once, subtitle timing and look, dialogue boost, and black bars cropped away</li>
        <li>Can match the screen's refresh rate to the film</li>
        <li>Casts to TVs with Chromecast or AirPlay, and says so first when a TV is likely to have no sound for a source</li>
        <li>Video files on your computer: open one, or drop it on the window</li>
        <li>Resume where you left off, on this computer or another</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="readme-images/library.webp" alt="The library: tabs for the list, the calendar, playlists, history and downloads above a grid of made-up titles">
      <h3>Library</h3>
      <ul>
        <li>Your list, history and playlists, with your own ratings and notes</li>
        <li>Sort and filter them, and change many titles at once</li>
        <li>Downloads to watch later, a single episode or a whole season, in the folder you choose; new episodes of a show can follow by themselves (while the app is open)</li>
        <li>Import from Stremio and Letterboxd, and a backup of your list, history and playlists as a file</li>
        <li>AniList, MyAnimeList, Trakt and Simkl kept up to date with what you watch</li>
        <li>A right-click menu on every title for quick actions</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <img src="readme-images/settings.webp" alt="Settings open on Shortcuts: the parts on the left, and every shortcut with its keys on the right">
      <h3>Make it yours</h3>
      <ul>
        <li>Other keys for every shortcut, and other work for every button of a controller</li>
        <li>TV mode for the couch, with a controller, a remote or the arrow keys</li>
        <li>Light, dark or like your system, cards in three sizes, and less motion if you want it calm</li>
        <li>Pictures and descriptions of episodes hidden until you've watched them</li>
        <li>Font, size, colour and place of the subtitles</li>
        <li>Rules for sources: which come first, how large they may be, and which words rule one out</li>
        <li>25 languages, right-to-left ones included</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <h3>Together</h3>
      <ul>
        <li>Optional accounts and profiles with their own pictures, synced between your devices</li>
        <li>A PIN on a profile, and an age limit for those who should have one</li>
        <li>Watch parties that keep everyone's player in step, with a code to join, a chat and rules for the host</li>
        <li>Friends, who can see that you're here and join your party if you let them</li>
        <li>Show on Discord that you're watching (the default), what you're watching, or nothing</li>
      </ul>
    </td>
  </tr>
</table>

<sub>Apart from the player's, the pictures above show made-up titles with drawn art.</sub>

<details>
<summary><b>TV mode and controllers</b></summary>

TV mode makes everything larger and reachable with a controller, a remote or the arrow keys. Switch to it and back with
<kbd>F10</kbd>, or in the menu of your profile. Controllers work outside of it too, and every button can be given other work
in Settings → Shortcuts.

<img src="readme-images/tvmode.webp" alt="TV mode's home screen, with Sintel, Tears of Steel and Big Buck Bunny in Continue Watching" width="900">

<sub>Pictures from the Blender Foundation's open movies, under <a href="https://creativecommons.org/licenses/by/3.0/">CC BY 3.0</a>:
<i>Sintel</i>, © copyright Blender Foundation | durian.blender.org;
<i>Tears of Steel</i>, (CC) Blender Foundation | mango.blender.org;
<i>Big Buck Bunny</i>, (c) copyright 2008, Blender Foundation / www.bigbuckbunny.org.
Every other title on screen is made up.</sub>

</details>

<details>
<summary><b>Keyboard shortcuts</b></summary>

Every shortcut can be changed in Settings → Shortcuts. <kbd>Ctrl</kbd> is <kbd>⌘</kbd> on a Mac.

| While watching | Keys |
|---|---|
| Play / pause | <kbd>Space</kbd>, <kbd>K</kbd> |
| Skip back / forward | <kbd>←</kbd> <kbd>→</kbd>, <kbd>J</kbd> <kbd>L</kbd> |
| Go to the start | <kbd>Home</kbd> |
| Volume up / down | <kbd>↑</kbd> <kbd>↓</kbd> |
| Mute | <kbd>M</kbd> |
| Full screen | <kbd>F</kbd> |
| Skip an intro or a recap | <kbd>S</kbd> |
| Previous / next episode | <kbd>P</kbd> <kbd>N</kbd> |
| Episodes | <kbd>E</kbd> |
| Change source | <kbd>O</kbd> |
| Subtitles | <kbd>C</kbd> |
| Audio | <kbd>A</kbd> |
| Slower / faster | <kbd>[</kbd> <kbd>]</kbd> |
| Crop black bars | <kbd>Z</kbd> |
| Say again | <kbd>R</kbd> |
| Repeat the line | <kbd>Shift</kbd>+<kbd>R</kbd> |
| Find a line | <kbd>/</kbd>, <kbd>Ctrl</kbd>+<kbd>F</kbd> |

| Anywhere | Keys |
|---|---|
| Search | <kbd>/</kbd>, <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Open a file | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| Settings | <kbd>Ctrl</kbd>+<kbd>,</kbd> |
| Home, Movies, Shows, Anime, Library | <kbd>Ctrl</kbd>+<kbd>1</kbd> to <kbd>5</kbd> |
| TV mode | <kbd>F10</kbd> |

</details>

<details>
<summary><b>Torrent streams from your own add-ons</b></summary>

> [!IMPORTANT]
> When one of your own add-ons returns a torrent stream, the desktop and Android apps play it with a built-in engine, after a
> one-time notice of what that does: while it plays, Polarity downloads the file from other people who share it, and
> they can see your IP address. You're responsible for what you play.

The desktop app uploads nothing.

On Android, the parts it has are uploaded to the others while it plays, up to a limit you can change, and nothing is
shared after playback unless you turn that on.
Torrent streams from your add-ons wait for Wi-Fi there unless "Play torrent streams on mobile data" is on, and the engine
stops when Polarity has been in the background for half a minute. iPhone and iPad don't play them.

</details>

## Getting started

1. Open Settings → Add-ons and add the link of an add-on you use (one that follows the Stremio add-on protocol).
2. Optionally add a free TMDB API key in Settings → Catalog, for artwork, descriptions and a catalog in your language.

> [!TIP]
> You don't need an account. Polarity works fully signed out, an account only adds sync between your devices,
> profiles and watch parties.

## Your data

> [!IMPORTANT]
> Signed in, your API keys and add-on URLs sync between your devices and are stored readable on the server,
> protected by your sign-in. Set a passphrase in Settings → Account and they travel encrypted instead; each device
> asks for the passphrase once.

<details>
<summary><b>Where settings, keys and the library are kept</b></summary>

Settings, the library and history are kept in `polarity.json` in the app's data folder:
`%APPDATA%\app.getpolar.desktop` on Windows, `~/Library/Application Support/app.getpolar.desktop` on macOS,
`~/.local/share/app.getpolar.desktop` on Linux. API keys, add-on links and your sign-in are kept in the system's
keychain (Keychain on macOS, Credential Manager on Windows, the Secret Service such as GNOME Keyring or KWallet on
Linux), under `app.getpolar.desktop`. Where there is none (phones for now, a Linux desktop without a Secret Service)
they stay in a file in that folder: on Linux and macOS only your user account can read it, and Windows keeps app data
per user, but it isn't encrypted, so other programs running as you can read your keys.

When updating from 0.25 or earlier, close Polarity and install the new version over the old one.
Open it with the same system account. On first launch it imports profiles, the library, history, downloads,
playlists, settings, shortcuts and linked services. You may need to sign in again.

If the old storage is busy, close the old app and restart Polarity. It retries on launch for up to three days.
After a successful import, Polarity keeps the old web storage and a copy of the library
(`polarity.before.json`) for 30 days. Keep a separate backup if you plan to go back to an older version.

What the project's own services keep, and why: [PRIVACY.md](PRIVACY.md). The terms of using them: [TERMS.md](TERMS.md).

</details>

<details>
<summary><b>Logs</b></summary>

When something goes wrong, `polarity.log` says what (`polar.log` on Android): `%LOCALAPPDATA%\app.getpolar.desktop\logs` on Windows,
`~/Library/Logs/app.getpolar.desktop` on macOS, `~/.local/share/app.getpolar.desktop/logs` on Linux. It
names hosts and reasons, never keys, links or what you watch, and stays under about 2 MB. Settings → About shows it too.

</details>

## FAQ

<details>
<summary><b>Does Polarity come with anything to watch?</b></summary>

No. It ships with no add-ons and suggests none. It plays what the add-ons you install return, and files on your
own computer.

</details>

<details>
<summary><b>Which add-ons work with it?</b></summary>

Add-ons that follow the Stremio add-on protocol: you add one by its URL in Settings → Add-ons. The project doesn't
list, recommend or check any of them.

</details>

<details>
<summary><b>Does it cost anything?</b></summary>

No. Polarity is MIT-licensed, every feature is in the free app, and donations unlock nothing.

</details>

<details>
<summary><b>What happened to the app I had before version 0.26?</b></summary>

The desktop app was rewritten: it is a program of its own now, drawn by the graphics card, and no longer a web page in a
window. It updates like any other version and brings your data along. Some things of the old one aren't in it yet;
[desktop/TODO.md](desktop/TODO.md) lists them.

</details>

<details>
<summary><b>Something doesn't work. Where do I report it?</b></summary>

[Open an issue](https://github.com/unzoid/polarity/issues/new/choose) with the form that fits (bug, playback,
title data, performance, look and feel, accessibility, documentation, feature). The log above helps. Security
problems go privately, as [SECURITY.md](SECURITY.md) says, never in a public issue.

</details>

## Building from source

The desktop app is in `desktop/`. You'll need [Rust](https://rustup.rs) (it fetches the version it wants by itself), and
for your platform:

- **Windows:** the MSVC C++ Build Tools with a Windows SDK, and [mpv](https://mpv.io). An installed Polarity or an
  `mpv.exe` in your `PATH` will do.
- **macOS:** Xcode's command line tools, and libmpv (`brew install mpv`).
- **Linux:** libmpv for playback (`libmpv2` on recent Debian and Ubuntu, `libmpv1` on Ubuntu 22.04).
  On Debian or Ubuntu, install `libfontconfig-dev libudev-dev libwayland-dev libxkbcommon-x11-dev pkg-config` to build.

```sh
cd desktop
cargo build
cargo run -p polarity
```

What you build this way calls itself Polarity Native and keeps its data apart from an installed Polarity.
`--data <folder>` starts it with a folder of its own.

To build an installer, disk image or Linux package, run these commands from the repository root with [Bun](https://bun.sh).

```sh
bun install
bun scripts/desktopBundle.ts local
```

The Android app is a web page in a window: React in `src/`, and Tauri around it in `src-tauri/`. `bun run app` starts it on
a computer. On Windows it fetches the mpv build the app bundles: CI's copy through the GitHub CLI (`gh`, signed in),
or else the one the newest release attaches. Linux needs Tauri's packages for it, on Debian or Ubuntu
`libwebkit2gtk-4.1-dev libsoup-3.0-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libudev-dev`.
The apps for iPhone, iPad and Apple TV are written in Swift, in `apple/` and `apple-tv/`.

Accounts and watch parties need a Supabase project: copy `.env.example` to `.env` and fill it in. Leave it out and the app runs without accounts.

Try the [self-hosted catalog](docs/catalog.md) with a small fictional collection. Open the root page on port 7000 to explore titles by runtime, genre, decade and shared credits.

```sh
bun run index:demo
```

The optional live catalog add-on still runs with the following command.

```sh
bun run index
```

## Contributing

```mermaid
flowchart LR
  Desktop["Windows, macOS, Linux<br>Rust, GPUI<br>desktop/"] --> Core["Core crates<br>add-on protocol, library,<br>anime ids, player rules<br>crates/"]
  Android["Android<br>React, Tauri<br>src/, src-tauri/"] --> Core
  Apple["iPhone, iPad, Apple TV<br>SwiftUI<br>apple/, apple-tv/"] --> Core
  Desktop & Android & Apple --> Player["mpv"]
  Core -->|HTTP| Addons["Add-ons the user installed"]
  Core -->|HTTP| Meta["Metadata services<br>TMDB and others"]
  Core -->|sign-in, sync,<br>watch parties| Supabase["Supabase<br>optional"]
```

Checks to run before a pull request: in `desktop/`, `cargo test --workspace --features polarity/picture`; in the root,
`bun run typecheck`, `bun run test` and `cargo test --workspace`. CI runs these, Clippy and the Playwright tests of the
web interface (`bun run e2e`) on every push, and a smoke test of the desktop app nightly.
How the desktop app moves and plays: [desktop/docs/motion.md](desktop/docs/motion.md),
[desktop/docs/player.md](desktop/docs/player.md).

To take an issue, comment `/assign` on it (no access to the repository needed); `/unassign` gives it back.
What the project won't accept, and the rules coding agents follow: [CONTRIBUTING.md](CONTRIBUTING.md),
[AGENTS.md](AGENTS.md). Security research and reports: [SECURITY.md](SECURITY.md).

Screenshots and recordings for the README use openly licensed films or made-up titles only:
[docs/screenshots.md](docs/screenshots.md) explains how to credit a film and how `scripts/readme-shots.ts` makes the
pictures above.

## Licence

MIT, see [LICENSE](LICENSE). Bundled fonts, avatars and mpv keep their own licences: [docs/licensing.md](docs/licensing.md).

## Donate

[Donate on Ko-fi](https://ko-fi.com/polarityapp). One-off donations only, to the project's owner: no tiers, no perks, and nothing in the app depends on
them. They pay for running costs: the Supabase plan behind accounts and sync, Apple's developer
programme for an iOS release, and a Windows code-signing certificate.

## Data sources

<a href="https://www.themoviedb.org/"><img src="https://www.themoviedb.org/assets/v4/logos/v2/blue_short-8e7b30f73a4020692ccca9c88bafe5dcb6f8a62a4c6bc55cd9ba82bb2cd95f6c.svg" alt="TMDB" height="12"></a>
This product uses the TMDB API but is not endorsed or certified by TMDB.

Polarity uses Trakt but is not endorsed or certified by Trakt

Titles, artwork and other metadata shown in the app come from third-party services and belong to their
owners. Which services, and on what terms: [docs/data-sources.md](docs/data-sources.md).

## Built with

[GPUI](https://github.com/zed-industries/gpui) and Rust for the desktop app, with controls that began as a port of
[UiUi](https://github.com/ktiays/UiUi), and [mpv](https://mpv.io) for playback. React and [Tauri](https://tauri.app) for Android, and SwiftUI for
iPhone, iPad and Apple TV.
