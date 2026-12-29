# Self-hosting Polarity Index

Polarity Index serves movie and series metadata from a local JSON Lines file. It builds its search index, ranked lists and connections in memory at startup. Snapshot mode makes no upstream catalog requests and needs no metadata API key. The server carries no video files.

## Try it locally

Run `bun run index:demo` from the repository root, then open [Explore](http://127.0.0.1:7000/) on the same machine. The [example collection](../crates/index/examples/catalog.jsonl) uses fictional titles, credits and IDs. Use it for testing discovery only.

Choose a title, then follow a shared credit, genre or release year. **Back** retraces the choices in this tab. **Another pick** returns to the selected collection. The collection and genre filters narrow the starting list. A connection can lead outside it, within the same format. The browser sends the current title ID to the host and keeps the trail in memory.

## Run your own collection

Build the binary once from the repository root. The browser interface is embedded.

```sh
cargo build --locked --release -p polar-index --features server --bin polar-index
POLAR_CATALOG_FILE=./titles.jsonl ./target/release/polar-index
```

In PowerShell, set the variable before starting the process.

```powershell
$env:POLAR_CATALOG_FILE = './titles.jsonl'
./target/release/polar-index.exe
```

The default listener is loopback on port 7000. Set `PORT` to change the port or `POLAR_BIND` to choose another bind address. An unreadable or entirely invalid snapshot stops startup. Leaving `POLAR_CATALOG_FILE` unset runs the original live add-on with its usual providers and no Explore page.

### Container

Build from the repository root. Mount the directory containing a readable `titles.jsonl` file. The image runs as an unprivileged user.

```sh
docker build -f crates/index/Dockerfile -t polarity-index .
docker run --rm --read-only -p 127.0.0.1:7000:7000 -v "$PWD/catalog:/catalog:ro" polarity-index
```

`GET /healthz` reports the mode and accepted title count. To update the catalog, replace the file and restart the process. Check the count and skipped-row log before switching traffic. The server has no built-in authentication. For public hosting, terminate TLS at a reverse proxy, limit request rates and disable request-path logging if searches and title IDs should stay out of logs. Preserve encoded paths when forwarding requests. The browser and add-on API are public to anyone with access to the listener.

## Supply metadata

Each UTF-8 line represents one title. Use metadata and artwork you can share with your audience. The first valid row per IMDb ID wins, so put richer rows before the base catalog. Blank lines are ignored. Invalid records, duplicate IDs and lines over 8 MiB are skipped.

- **Existing Smart Search export.** Point `POLAR_CATALOG_FILE` at a local `scripts/smart-search/work/catalog_v2.jsonl` export. The reader uses title and alias fields, IMDb IDs, year, runtime, genres, credits, countries and available ranking signals. Rows without an IMDb ID are skipped. The export has no episode guide or IMDb scores. Clients may load the derived artwork URLs from Metahub.
- **Your own metadata.** Use the flat [Meta shape](../crates/addon/src/types.rs) with `id`, `type` (`movie` or `series`) and `name`. Useful optional fields include `releaseInfo`, `runtime`, `genres`, `description`, `director`, `cast`, `certification`, `imdbRating` and `details`. Runtime can be minutes or a duration such as `1h 35min`. For series, supply the episode runtime and include `videos` with `season`, `episode` and `title`. Use IMDb numbering. The reader constructs episode IDs from these numbers.

The explorer accepts backdrop images from the same origin and the approved TMDB and Metahub image hosts. The example uses no remote artwork.

## Connect Polarity

- In a client with catalog add-on support, install the host's `/manifest.json` through the add-on settings to get extra lists and search results.
- To use the host as the primary index, set `POLAR_CATALOG_URL` to the host's base URL or manifest URL in the **app process** before launch. Use the snapshot server. The URL must use HTTP or HTTPS without credentials, query or fragment. With no TMDB key configured, the shared Rust client uses that host for catalogs, title search, details and related titles. It does not silently forward a missing title to Cinemeta. Unset the variable to restore the normal fallback. A configured TMDB key still takes precedence.
- On the native desktop app, the **Order** menu adds short picks, genre blends and a mix of decades in hosted mode. Cards can show runtime or a shared credit. The interactive trail lives on the host's Explore page. The app's other features, including Smart Search and artwork, retain their own [data sources](data-sources.md).

## Catalog behavior

| Collection | Selection |
| --- | --- |
| `short` | Movies up to 100 minutes and series up to 30 minutes per episode. Unknown runtimes are excluded. |
| `crossovers` | Titles with at least two genres, mixed by primary genre. |
| `timecapsule` | Alternating decades after the genre filter. |
| `trending`, `popular`, `new` | Recent attention, reach and release dates from the snapshot. Refresh the input to reflect new events. |
| `top_rated`, `gems`, `classics` | Ratings or acclaim, less prominent well-regarded titles and pre-2010 titles. Ranking estimates never appear as IMDb ratings. |

Requests follow the standard add-on paths. The manifest advertises nonempty lists, available genres and one search per format. Encode each argument separately, including ampersands in title names. Pages have up to 20 results and `skip` counts titles up to an offset of 1,000. Mixed collections rotate daily in UTC.

```text
/catalog/movie/short/genre=Mystery&skip=0.json
/catalog/movie/search/search=Wind%20%26%20Willow.json
/catalog/movie/connections/seed=tt0000000000000001.json
/meta/movie/tt0000000000000001.json
```

Catalog responses contain `metas` and optional `runtimes` keyed by title ID. Connections add a `reasons` map with a `kind` and `value` for each result. A connection uses matching credit names, genres or years, so people with identical names may be conflated. The server does not need a profile or watch history.
