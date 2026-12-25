# What is left

Build and run the [desktop app](../README.md) from this directory with `cargo run -p polarity`.
Use `--data <folder>` with a fresh folder to try an isolated profile. Run the tests here with
`cargo test --workspace --features polarity/picture --locked`. From the repository root,
`bun scripts/desktopBundle.ts local` makes an installer for the current system.

## Before publishing 0.26

- Check the three desktop jobs on a clean checkout. Test an upgrade from 0.25 with a disposable profile on each system. Verify that the second launch leaves the imported data alone.
- Check Windows shortcuts and pins after an upgrade from both setup and MSI. Try the macOS update in Applications and the Linux AppImage with the system's libmpv installed.
- Verify sign-in, passkeys and sync against the release account service. Release builds read `VITE_SUPABASE_URL` and `VITE_SUPABASE_PUBLISHABLE_KEY` at build time. Dev builds use their own configuration.
- Inspect the draft release for the signed installers, the old updater entries in `latest.json` and the matching mpv source archives. Tell users about the missing features below before they update.

## To solve

1. **Scrolling stuttered three times on 23 December 2026, on the first visit to the lower shelves.** It has not come back since, also not with empty profiles, and the cause was not found. If it does, look at the log first. `--seconds 17` closes the window by itself and prints when each frame was drawn.
2. **Torrents from a real swarm have not been played in this app.** So far only a simulated swarm on this computer has. The engine with the faster skips was tried on a real one by itself: 15 jumps in a 26.9 GB file took 2.3 s in the middle and 5.2 s at worst, against 9.1 s and more than 20 s before.
3. **HDR on a screen in HDR mode is untested.** On a normal screen HDR films are converted correctly. Check that the picture stays HDR while the controls are above it.
4. **Slow laptops are untested.** When a film leaves out 20 pictures within 5 seconds, the player changes mpv to its `fast` profile. The rule has a test, but no slow computer has run it.
5. **The TMDB key has only been tried against a local copy of TMDB.** Enter a real one and look at all four pages.
6. **Written and tested in parts, but never seen at work.** Each needs something this computer or its owner has to do once.
   - A notification that really appears, and a click on it. Windows accepted, replaced and gave back planned ones
   - The screen changing its rate for a film. At 480 Hz every common film already fits, so a 60 Hz screen is needed
   - Sound left to a receiver
   - A film handed from a second start to the open window. Only the pipe between them has a test
   - HDR shown as SDR, and decoding without the graphics card. A film plays with both, but no screen in HDR mode was there
   - A real controller. `pad:` in `picture.rs` presses the same buttons without one
   - TV mode on a real television
   - What goes to MyAnimeList, AniList, Trakt and Simkl, and an import that brings something. Signing in works with the first two, and so does an import with nothing new. The client IDs are in `.cargo/config.toml`
   - Accounts, sync between two devices, friends and watch parties, also with a pasted link. All of it ran against stand-ins on this computer. No code was mailed, and nothing was written to the real server
   - Signing in with a passkey. The server has them turned on, but for another address, most likely `localhost`. For that one the app now brings a page of its own (`passkey.html`, port 1420), which was never used with a real passkey. Before a release the RP ID in Supabase has to be `getpolar.app` and the origin `https://getpolar.app`, and the page `POLARITY_PASSKEYS` in `.cargo/config.toml` has to be online there. Two-step sign-in was added once to a real account, all else was answered by a stand-in
   - Age limits with real ages. They need a real TMDB key. With an invented one everything was hidden, as it should be
   - The status at Discord. The messages were read by a stand-in
   - What’s New for somebody who had the older app. It was seen with invented data, never with a real folder of that app
   - Badges on titles from real data for a new season or one that comes soon. Places and awards were seen, the seasons only with invented ones (`POLARITY_BADGES=<file>` in a debug build). Awards are only told of English titles that IMDb knows
   - A list from Letterboxd in the new dialog. Its steps were seen, but no real list was asked for
   - The names and signs of the buttons of a PlayStation and a Nintendo controller. They were only seen in pictures
   - The restart after another language was chosen
   - Another source in place of one that fails, with real add-ons. The choice of the next one has tests
   - The right-click menu of the icon beside the clock, and the icon after Explorer was restarted
   - Staying open on a Mac after the window is closed. The code was only checked by the compiler
   - The setup on a computer that never had Polarity
   - Everything on macOS and Linux. The code was only checked by the compiler. The player that is part of the program there, and the glass drawn by wgpu, ran on Windows. The disk image and the packages were never made
   - Ratings of MDBList and OMDb, and the pictures of Seekr for the timeline. They need keys of their own. A stand-in answered
   - The film seen through the glass while the screen is in HDR mode
   - The pictures for the timeline with a film from a link, with HLG and with Dolby Vision. Files in SDR and HDR10 work. Opening a 4K film took 0.15 s and a picture about 0.05 s, measured with a small test film while a game ran. Real ones have larger pictures and take longer
   - The buttons of the window under a real mouse. They were only seen in pictures. Windows no longer draws its own label below Close and Minimize, as they are ordinary buttons now
7. **A torrent needs as much free disk space as the whole file.** Larger ones are marked in the source list. A cache that forgets what was watched would solve it.
8. **A title opened on top of another one is too slow for 480 Hz.** Scrolling it takes 2.6 ms on the processor and 2.1 ms on the graphics card per frame, so it runs at about 385 pictures a second. Scrolling a single title takes 1.9 and 1.3 ms, and a frame has 2.1. Measured at 2368 × 1332 on a quiet computer. The sheet below is drawn and blurred again in every frame. Hiding it is no way out, as its blurred edge is seen around the one on top. The ratings of a long show as a grid take 2.2 ms, about 450 pictures a second, as each of up to 200 episodes can be clicked and reached with the keys.
9. **The first frame of a change is late.** Opening a title, turning a page or a tab costs 0.5 to 1.4 ms per frame, but the first one takes 1.1 to 3.8 ms, which is one lost frame at 480 Hz. Not measured yet are the glass lens of the tabs while it is dragged, the page to sign in and the room of a party. Measure with `cost:` in a build with the feature `cost`.
10. **Cropping changes little on a 16:9 screen.** A wide film already fills its width there. It helps on wider screens and windows, and for films with bars on all sides.
11. **Translations need review by speakers of each language.** The 24 besides English are in `crates/backend/words`. Tests check for missing words and plural forms. The History tab uses the genre name in Japanese, Korean and Thai.

## To decide

- **Uploading.** It is off until somebody turns it on in Settings, Torrents. The current app uploads up to 4 Mbit/s from the start. That choice is not taken over.
- **What’s New.** It names what is better, not what is missing. Those who cast or use the sleep timer will look for them, see the last part of this list. Its words are in `news.rs`, go over them before the release.
- **The current app.** By its code it refuses torrents above its cache limit, 20 GB unless changed, so larger films fail there. The faster skips are only in `vendor/librqbit` here. Both could go into the current app.

## To build

- Captcha for signing in. It needs a web page inside the app
- A film on macOS and Linux goes through the memory, about 33 MB for each picture in 4K. Sharing the texture (IOSurface, dma-buf) spares that. It has to be built and measured on such a computer

## Features from desktop 0.25 still missing in 0.26

Compared on 24 December 2026. The first of each list is worth the most.

- **Player.** A sleep timer. A play queue and shuffle. Bookmarks and a part that repeats. A small window that stays on top. Brightness and colours. A page about the film while it is paused. Numbers about the playback. Casting to Chromecast and AirPlay
- **Browsing.** The catalogs of add-ons, and a place to find add-ons. Filters for years, ratings and more than one genre. When anime airs, its seasons, characters and voice actors. Hiding titles. Films that belong together. A choice made for you. A window for commands
- **Library.** More about what was watched

These settings were left out on purpose: sounds of the interface, accent colours, the dead zone of controller sticks, options for mpv as text, and where ratings are on cards.
