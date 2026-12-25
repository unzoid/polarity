//! Small pictures of the film that plays, for the places of its timeline. A second mpv makes them. It plays nothing:
//! it goes from one picture to the next that can be had quickly, and ends once nobody points at the timeline any more.

use crate::backend::Backend;
use crate::line;
use crate::pictures::Picture;
use crate::player::{Process, Ready, connect, launch, program};
use crate::timing::Film;
use anyhow::{Context as _, bail, ensure};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, ReadHalf, WriteHalf};
use tokio::sync::watch;

/// How wide they are, in pixels.
const WIDE: u32 = 384;
/// The second mpv ends when nobody wanted anything for this long.
const RESTS: Duration = Duration::from_secs(20);
/// A film that takes longer to open, or to show a picture, is left alone. Its link has enough to do.
const OPENS: Duration = Duration::from_secs(12);
const SHOWS: Duration = Duration::from_secs(5);

const OPTIONS: &[&str] = &[
    "--config=no",
    "--idle=yes",
    "--pause=yes",
    "--keep-open=yes",
    "--vo=null",
    "--ao=null",
    "--force-window=no",
    "--aid=no",
    "--sid=no",
    "--audio-display=no",
    "--ytdl=no",
    "--load-scripts=no",
    "--autoload-files=no",
    "--tls-verify=yes",
    "--network-timeout=10",
    "--hr-seek=no",
    // Only what one picture needs is read and decoded, and not as carefully as for the film.
    "--cache=no",
    "--demuxer-readahead-secs=0",
    "--demuxer-max-bytes=16MiB",
    "--demuxer-max-back-bytes=0",
    "--hwdec=no",
    "--vd-lavc-threads=4",
    "--vd-lavc-fast=yes",
    "--vd-lavc-skiploopfilter=all",
    "--screenshot-high-bit-depth=no",
    "--screenshot-png-compression=1",
];

/// A place in the film, in seconds, and what is seen there or shortly before.
pub struct Still {
    pub at: f64,
    pub picture: Picture,
}

/// Asks for pictures of one film. They stop with it.
pub struct Stills {
    wanted: watch::Sender<Option<f64>>,
}

impl Stills {
    /// The next picture is of this place. What was wanted before and is not there yet is left out.
    pub fn want(&self, at: f64) {
        self.wanted.send_if_modified(|wanted| wanted.replace(at) != Some(at));
    }
}

impl Backend {
    /// Pictures of a film, unless they would cost it something. A torrent has better things to fetch.
    pub fn stills(self: &Arc<Self>, ready: &Ready) -> Option<(Stills, UnboundedReceiver<Still>)> {
        if ready.is_torrent() {
            return None;
        }
        let (wanted, wishes) = watch::channel(None);
        let (told, pictures) = unbounded();
        let (film, folder) = (ready.film.clone(), self.folders.cache.join("stills"));
        self.spawn(async move {
            if let Err(error) = make(&film, folder, wishes, told).await {
                tracing::info!("no pictures of the film for its timeline: {error:#}");
            }
        });
        Some((Stills { wanted }, pictures))
    }
}

async fn make(
    film: &Film,
    folder: PathBuf,
    mut wishes: watch::Receiver<Option<f64>>,
    told: UnboundedSender<Still>,
) -> anyhow::Result<()> {
    let mut maker = None;
    loop {
        let wish = match tokio::time::timeout(RESTS, wishes.changed()).await {
            Ok(wish) => wish,
            Err(_) => {
                maker = None;
                wishes.changed().await
            }
        };
        if wish.is_err() {
            return Ok(());
        }
        let Some(at) = *wishes.borrow_and_update() else { continue };
        let own = match &mut maker {
            Some(own) => own,
            None => {
                let new = tokio::time::timeout(OPENS, Maker::new(film, folder.clone())).await;
                maker.insert(new.context("it opens too slowly")??)
            }
        };
        let picture = tokio::time::timeout(SHOWS, own.still(at)).await.context("it is too slow")??;
        if told.unbounded_send(Still { at, picture }).is_err() {
            return Ok(());
        }
    }
}

/// The mpv that makes them.
struct Maker {
    process: Process,
    #[cfg(any(not(windows), feature = "inside"))]
    _core: Option<Arc<polarity_film::inside::Core>>,
    lines: BufReader<ReadHalf<line::Connection>>,
    writer: WriteHalf<line::Connection>,
    /// Where it writes a picture.
    file: PathBuf,
    /// The film has the light of HDR, which only makes sense on such a screen.
    is_hdr: bool,
    asked: u64,
}

impl Drop for Maker {
    fn drop(&mut self) {
        let child = self.process.lock().unwrap_or_else(PoisonError::into_inner).take();
        #[cfg(any(not(windows), feature = "inside"))]
        let core = self._core.take();
        let file = std::mem::take(&mut self.file);
        let end = move || {
            #[cfg(any(not(windows), feature = "inside"))]
            if let Some(core) = core {
                drop(core);
                crate::release_unused_memory();
            }
            if let Some(mut child) = child {
                child.kill().ok();
                child.wait().ok();
            }
            std::fs::remove_file(file).ok();
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(end)),
            Err(_) => end(),
        }
    }
}

/// Makes the picture small, and has mpv take its colours for ordinary ones, as it would only cut what is brighter.
fn filter(matrix: Option<&str>) -> String {
    let matrix = matrix.map_or(String::new(), |matrix| format!(":colormatrix={matrix}"));
    format!(
        "lavfi=[scale=w={WIDE}:h=trunc(ow/dar/2)*2:flags=bilinear,setsar=1],format=gamma=bt.1886:primaries=bt.709{matrix}"
    )
}

impl Maker {
    async fn new(film: &Film, folder: PathBuf) -> anyhow::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let own = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let pipe = line::name(&format!("polarity-stills-{own}"));
        tokio::fs::create_dir_all(&folder).await?;
        let mut options: Vec<String> = OPTIONS.iter().map(|&option| option.to_owned()).collect();
        options.push(format!("--input-ipc-server={pipe}"));
        options.push(format!("--vf={}", filter(None)));
        let child = program().map(|program| launch(&program, &options, &[], None, true)).transpose()?;
        #[cfg(any(not(windows), feature = "inside"))]
        let core = match &child {
            Some(_) => None,
            None => {
                Some(polarity_film::inside::Core::new(&options, |unknown| tracing::info!("mpv leaves out {unknown}"))?)
            }
        };
        #[cfg(all(windows, not(feature = "inside")))]
        ensure!(child.is_some(), "there is no mpv");
        let has_process = child.is_some();
        let process: Process = Arc::new(Mutex::new(child));
        let connection = connect(has_process.then_some(&process), &AtomicBool::new(false), &pipe).await?;
        let (lines, writer) = tokio::io::split(connection.context("mpv ended before it listened")?);
        let mut maker = Self {
            process,
            #[cfg(any(not(windows), feature = "inside"))]
            _core: core,
            lines: BufReader::new(lines),
            writer,
            file: folder.join(format!("{own}.png")),
            is_hdr: false,
            asked: 0,
        };
        maker.ask(json!(["set_property", "http-header-fields", film.headers])).await?;
        maker.ask(json!(["loadfile", film.url])).await?;
        maker.is_there().await?;
        let light = maker.ask(json!(["get_property", "video-dec-params"])).await?;
        let about = |name: &str| light.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        maker.is_hdr = about("gamma") == "pq";
        if about("colormatrix") == "dolbyvision" {
            // One kind has colours nothing but Dolby Vision knows. All others are HDR below it.
            let profile = maker.ask(json!(["get_property", "current-tracks/video/dolby-vision-profile"])).await;
            ensure!(profile.is_ok_and(|profile| profile.as_i64() != Some(5)), "its colours are not known");
            maker.ask(json!(["vf", "set", filter(Some("bt.2020-ncl"))])).await?;
        }
        Ok(maker)
    }

    async fn hear(&mut self) -> anyhow::Result<Value> {
        let mut line = Vec::new();
        ensure!(self.lines.read_until(b'\n', &mut line).await? > 0, "mpv ended");
        Ok(serde_json::from_slice(&line)?)
    }

    async fn ask(&mut self, command: Value) -> anyhow::Result<Value> {
        self.asked += 1;
        let mut line = serde_json::to_vec(&json!({ "command": command, "request_id": self.asked }))?;
        line.push(b'\n');
        self.writer.write_all(&line).await?;
        loop {
            let mut answer = self.hear().await?;
            if answer["request_id"] == self.asked && answer.get("event").is_none() {
                ensure!(answer["error"] == "success", "mpv said {}", answer["error"]);
                return Ok(answer["data"].take());
            }
        }
    }

    /// Waits until the picture is there that was asked for.
    async fn is_there(&mut self) -> anyhow::Result<()> {
        loop {
            match self.hear().await?["event"].as_str() {
                Some("playback-restart") => return Ok(()),
                Some("end-file") => bail!("it can't be opened"),
                _ => {}
            }
        }
    }

    async fn still(&mut self, at: f64) -> anyhow::Result<Picture> {
        self.ask(json!(["seek", at, "absolute+keyframes"])).await?;
        self.is_there().await?;
        let file = self.file.to_str().context("a folder without a name")?.to_owned();
        self.ask(json!(["screenshot-to-file", file, "video"])).await?;
        let bytes = tokio::fs::read(&self.file).await?;
        let is_hdr = self.is_hdr;
        tokio::task::spawn_blocking(move || {
            let read = image::load_from_memory(&bytes)?.into_rgb8();
            let (width, height) = read.dimensions();
            let mut pixels = Vec::with_capacity(4 * read.len() / 3);
            for pixel in read.pixels() {
                let [red, green, blue] = if is_hdr { on_an_ordinary_screen(pixel.0) } else { pixel.0 };
                pixels.extend([blue, green, red, 255]);
            }
            Ok(Picture { width, height, pixels })
        })
        .await?
    }
}

/// How bright white paper is in HDR films, and the brightest that is still told from others, in nits.
const PAPER: f32 = 203.0;
const BRIGHTEST: f32 = 1000.0;
/// From here on what is bright comes nearer to white without getting there at once.
const KNEE: f32 = 0.7;

/// A colour of HDR (BT.2020 with the curve of SMPTE 2084) as an ordinary screen shows it.
fn on_an_ordinary_screen(color: [u8; 3]) -> [u8; 3] {
    static LIGHT: OnceLock<[f32; 256]> = OnceLock::new();
    let light = LIGHT.get_or_init(|| {
        std::array::from_fn(|value| {
            let part = (value as f32 / 255.0).powf(1.0 / 78.84375);
            let part = (part - 0.835_937_5).max(0.0) / (18.851_562 - 18.6875 * part);
            part.powf(1.0 / 0.159_301_76) * 10_000.0 / PAPER
        })
    });
    let color = color.map(|value| light[usize::from(value)]);
    let brightest = color.into_iter().fold(1e-6, f32::max);
    let shown = if brightest <= KNEE {
        brightest
    } else {
        let (over, room) = ((brightest - KNEE) / (1.0 - KNEE), (1.0 - KNEE) / (BRIGHTEST / PAPER - KNEE));
        (KNEE + (1.0 - KNEE) * over / (1.0 + over) * (1.0 + room)).min(1.0)
    };
    let [red, green, blue] = color.map(|value| value * shown / brightest);
    [
        1.6605 * red - 0.5877 * green - 0.0728 * blue,
        -0.1246 * red + 1.1330 * green - 0.0084 * blue,
        -0.0182 * red - 0.1006 * green + 1.1187 * blue,
    ]
    .map(|value| {
        let value = value.clamp(0.0, 1.0);
        let value = if value <= 0.003_130_8 { 12.92 * value } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
        (value * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_is_neither_grey_nor_blown_out() {
        // Black, white paper, and the brightest there is.
        assert_eq!(on_an_ordinary_screen([0; 3]), [0; 3]);
        let paper = on_an_ordinary_screen([148; 3]);
        assert!((215..250).contains(&paper[0]) && paper[0].abs_diff(paper[2]) < 3, "{paper:?}");
        assert!(on_an_ordinary_screen([192; 3])[0] >= 253);
        let mut before = 0;
        for value in 0..=255 {
            let now = on_an_ordinary_screen([value; 3])[1];
            assert!(now >= before, "brighter stays brighter");
            before = now;
        }
        let red = on_an_ordinary_screen([140, 60, 60]);
        assert!(red[0] > 200 && red[1] < 40, "colours stay strong: {red:?}");
    }

    /// `POLARITY_FILM=<file> cargo test -p polarity-backend stills -- --ignored`
    #[tokio::test]
    #[ignore = "needs a film and mpv"]
    async fn a_film_has_a_picture_of_every_place() {
        let url = std::env::var("POLARITY_FILM").expect("a film");
        let folder = std::env::temp_dir().join(format!("polarity-stills-{}", std::process::id()));
        let film = Film::new(url, Vec::new(), true);
        let mut maker = Maker::new(&film, folder.clone()).await.unwrap();
        for at in [1.0, 4.0, 2.0] {
            let picture = maker.still(at).await.unwrap();
            assert_eq!(picture.width, WIDE);
            assert_eq!(picture.pixels.len(), 4 * (picture.width * picture.height) as usize);
        }
        drop(maker);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0, "nothing is left");
        std::fs::remove_dir(folder).ok();
    }
}
