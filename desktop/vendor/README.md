# Code of others, changed

Each folder is a copy of a release with changes the app needs, so it is built from here and not from crates.io.

## `glass`: GPUI Glass, with GPUI 0.3.0 inside

The controls of the app, the glass they are made of, and the [GPUI](https://github.com/zed-industries/gpui) they are
built on. GPUI Glass (MIT) began as a port of [UiUi](https://github.com/ktiays/UiUi) by ktiays (MIT, `LICENSE-UiUi`). GPUI
(Apache-2.0) is that of commit `3a887c8b`, in `glass/vendor/gpui`, and is changed in these ways:

- A scene can hold render passes, which draw the glass together with everything else.
- Windows wait for the display and not for the compositor before they draw.
- The layout of a window can be mirrored for languages that are read from right to left, and lines break where
  Arabic, Hebrew, Korean and Thai need it.
- Hovered elements change at once or fade, and the ring around the one with the focus stays.

Make changes in the repository of GPUI Glass, which also has the tests and a gallery of all controls. Then take it over:

```
bun scripts/vendor-glass.ts <folder of the checkout>
```

Tests, benchmarks, examples and pictures are left out here.

## `librqbit`: librqbit 9.1.0

The torrent engine of [rqbit](https://github.com/ikatson/rqbit) (Apache-2.0). What the player waits for is fetched block by
block from all peers together, where one slow peer could hold up a whole piece before, and a jump takes back the requests
for what is no longer needed. New is `src/torrent_state/live/urgent.rs`. Files that were changed say so in their first
line.

Tests, examples and the web page are left out. `crates/torrent` uses the unchanged release in the other apps, so whatever
is changed here has to keep the interface of 9.1.0. For a newer release, replace the folder with it and apply the changes
again. The tests of `crates/torrent` run with this copy when Cargo is told so in the root of the repository. That changes
`Cargo.lock`, which has to be put back afterwards:

```
cargo test -p polar-torrent --config 'patch.crates-io.librqbit.path="desktop/vendor/librqbit"'
git restore Cargo.lock
```
