# Building from source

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

Try the [self-hosted catalog](catalog.md) with a small fictional collection. Open the root page on port 7000 to explore titles by runtime, genre, decade and shared credits.

```sh
bun run index:demo
```

The optional live catalog add-on still runs with the following command.

```sh
bun run index
```

## How it fits together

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

## Checks

Checks to run before a pull request: in `desktop/`, `cargo test --workspace --features polarity/picture`; in the root,
`bun run typecheck`, `bun run test` and `cargo test --workspace`. CI runs these, Clippy and the Playwright tests of the
web interface (`bun run e2e`) on every push, and a smoke test of the desktop app nightly.
How the desktop app moves and plays: [desktop/docs/motion.md](../desktop/docs/motion.md),
[desktop/docs/player.md](../desktop/docs/player.md).
