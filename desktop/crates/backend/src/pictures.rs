//! Pictures, from the web or the disk to pixels of just the size they are drawn at.

use crate::frames::RawFrame;
use crate::keep;
use anyhow::{Context, bail, ensure};
use bytes::Bytes;
use fast_image_resize as fir;
use fir::images::Image;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageReader, Limits, RgbImage, RgbaImage};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Semaphore, broadcast};

mod opening;
pub use opening::{Opening, Prepared};

/// Premultiplied BGRA pixels, top row first.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// How a picture gets to its size, in pixels. It is never made bigger than it came.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Fit {
    /// Fills the size and loses what sticks out. Portraits keep more of their upper part, where faces are.
    Cover { width: u32, height: u32 },
    /// The same, but out of focus towards its lower edge, where words stand on it.
    Veiled { width: u32, height: u32 },
    /// As big as fits, without empty borders. One that is too dark for dark pictures becomes white.
    Logo { width: u32, height: u32 },
    /// As it is.
    Whole,
    /// All of it in the middle of a square, with nothing where it isn't square.
    Icon { side: u32 },
    /// The colours of the picture without its shapes, fading out downwards. For a light background they are light.
    Wash { is_light: bool },
    /// All of it out of focus and with stronger colours, to be stretched below something else.
    Blurred,
}

/// What the address of a picture out of a film on this computer begins with.
pub(crate) const FILM: &str = "film:";
/// The sky that subtitles are tried on. It is "Stormy sunset clouds over Rome, Italy" by Jebulon, CC0,
/// from commons.wikimedia.org.
pub const CLOUDS: &str = "own:clouds";
/// The icon of the app.
pub const ICON: &str = "own:icon";
const LARGEST_FILE: usize = 24 << 20;
const DISK_LIMIT: u64 = 768 << 20;
const AT_ONCE: usize = 16;
const STALE_TEMP_AGE: Duration = Duration::from_secs(60);
const MAX_DECODE_ALLOC: u64 = if cfg!(target_os = "macos") { 64 << 20 } else { 192 << 20 };
/// Cap on speculative Preheat backdrop width on all platforms (`w1280`, <= 3.7 MiB BGRA).
pub const SPECULATIVE_MAX_WIDTH: u32 = 1280;
/// Bounded in-memory disk-presence cache so hot-path `is_cached_on_disk` avoids repeated `stat()` syscalls.
const DISK_PRESENCE_CAP: usize = 4096;

// Keep the allocation from the file or response when sharing it with the decoder and disk cache.
type InFlight = Mutex<HashMap<String, broadcast::Sender<Result<Bytes, String>>>>;

struct LeaderGuard<'a> {
    map: &'a InFlight,
    key: String,
    active: bool,
}

impl LeaderGuard<'_> {
    fn finish(&mut self) {
        if self.active {
            self.active = false;
            self.map.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
        }
    }
}

impl Drop for LeaderGuard<'_> {
    fn drop(&mut self) {
        self.finish();
    }
}

enum Ticket<'a> {
    Lead(broadcast::Sender<Result<Bytes, String>>, LeaderGuard<'a>),
    Wait(broadcast::Receiver<Result<Bytes, String>>),
}

fn claim<'a>(map: &'a InFlight, key: &str) -> Ticket<'a> {
    let mut locked = map.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(sender) = locked.get(key) {
        return Ticket::Wait(sender.subscribe());
    }
    let (sender, _) = broadcast::channel(1);
    locked.insert(key.to_owned(), sender.clone());
    Ticket::Lead(sender, LeaderGuard { map, key: key.to_owned(), active: true })
}

pub struct Pictures {
    http: reqwest::Client,
    folder: PathBuf,
    downloads: Semaphore,
    decoders: Arc<Semaphore>,
    film_jobs: Semaphore,
    in_flight_http: InFlight,
    in_flight_films: InFlight,
    disk_presence: Mutex<HashMap<u64, bool>>,
    written_since_tidy: AtomicU64,
    tidying: Arc<AtomicBool>,
}

/// The sizes a picture can be had in, by their widths, the smallest first.
pub fn sizes(url: &str) -> Vec<(u32, String)> {
    if let Some((server, path)) = url.split_once("/t/p/").filter(|(server, _)| server.ends_with("image.tmdb.org"))
        && let Some(("w780" | "w1280", file)) = path.split_once('/')
    {
        let sizes = [(780, "w780"), (1280, "w1280"), (3840, "original")];
        return sizes.map(|(width, name)| (width, format!("{server}/t/p/{name}/{file}"))).into();
    }
    if url.contains("images.metahub.space/background/") {
        let named = |name: &str| url.replace("/medium/", name).replace("/large/", name).replace("/small/", name);
        return vec![(480, named("/small/")), (1920, named("/medium/"))];
    }
    vec![(u32::MAX, url.to_owned())]
}

/// Caps `Cover` / `Veiled` target dimensions proportionally so width never exceeds `max_width`.
pub fn capped_fit(fit: Fit, max_width: u32) -> Fit {
    let max_width = max_width.max(1);
    let scale_pair = |width: u32, height: u32| {
        if width <= max_width {
            (width.max(1), height.max(1))
        } else {
            let scaled_h = (f64::from(height.max(1)) * f64::from(max_width) / f64::from(width)).round().max(1.0) as u32;
            (max_width, scaled_h)
        }
    };
    match fit {
        Fit::Cover { width, height } => {
            let (width, height) = scale_pair(width, height);
            Fit::Cover { width, height }
        }
        Fit::Veiled { width, height } => {
            let (width, height) = scale_pair(width, height);
            Fit::Veiled { width, height }
        }
        other => other,
    }
}

/// Picks the smallest available server variant covering `wanted_width` (capped by `max_width`).
pub fn capped_size_url(url: &str, wanted_width: u32, max_width: Option<u32>) -> String {
    let wanted = max_width.map_or(wanted_width, |cap| wanted_width.min(cap));
    let variants = sizes(url);
    variants
        .iter()
        .find(|(width, _)| f64::from(*width) >= 0.86 * f64::from(wanted))
        .or_else(|| variants.last())
        .map_or_else(|| url.to_owned(), |(_, chosen)| chosen.clone())
}

impl Pictures {
    pub fn new(http: reqwest::Client, folder: PathBuf) -> Self {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        let max_decoders = (cores / 2).clamp(2, if cfg!(target_os = "macos") { 4 } else { 6 });
        Self {
            http,
            folder,
            downloads: Semaphore::new(AT_ONCE),
            decoders: Arc::new(Semaphore::new(max_decoders)),
            film_jobs: Semaphore::new((cores / 2).clamp(1, 3)),
            in_flight_http: Mutex::default(),
            in_flight_films: Mutex::default(),
            disk_presence: Mutex::default(),
            written_since_tidy: AtomicU64::new(0),
            tidying: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Number of currently available CPU decode permits, used to keep speculative decodes below visible work.
    pub fn decoder_headroom(&self) -> usize {
        self.decoders.available_permits()
    }

    fn note_disk_present(&self, url: &str) {
        let id = keep::file_id(url);
        let mut cache = self.disk_presence.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= DISK_PRESENCE_CAP && !cache.contains_key(&id) {
            cache.clear();
        }
        cache.insert(id, true);
    }

    /// Fast cached check for whether an HTTP image's raw bytes are already stored in `cache/pictures/`.
    pub fn is_cached_on_disk(&self, url: &str) -> bool {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return false;
        }
        let id = keep::file_id(url);
        if let Some(&present) = self.disk_presence.lock().unwrap_or_else(PoisonError::into_inner).get(&id) {
            return present;
        }
        let present = self.folder.join(format!("{id:016x}")).is_file();
        let mut cache = self.disk_presence.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= DISK_PRESENCE_CAP && !cache.contains_key(&id) {
            cache.clear();
        }
        cache.insert(id, present);
        present
    }

    /// Downloads and disk-caches raw image bytes with zero CPU decode and zero BGRA RAM allocation.
    /// Aborting the returned future cancels any in-flight HTTP download cleanly.
    pub async fn warm_bytes(&self, url: &str) -> anyhow::Result<bool> {
        if url.starts_with(FILM) || url.starts_with("file:") || matches!(url, CLOUDS | ICON) {
            return Ok(false);
        }
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Ok(false);
        }
        let key = keep::file_name(url);
        let path = self.folder.join(&key);
        if tokio::fs::try_exists(&path).await.unwrap_or(false) {
            self.note_disk_present(url);
            return Ok(true);
        }
        self.bytes(url).await?;
        self.note_disk_present(url);
        Ok(true)
    }

    /// Fetches and decodes `url` with width capped at `max_width` (e.g. `SPECULATIVE_MAX_WIDTH = 1280`).
    pub async fn fetch_capped(&self, url: &str, fit: Fit, max_width: u32) -> anyhow::Result<Picture> {
        let fit = capped_fit(fit, max_width);
        let wanted = match fit {
            Fit::Cover { width, .. } | Fit::Veiled { width, .. } => width,
            _ => 0,
        };
        let target = capped_size_url(url, wanted, Some(max_width));
        self.load(&target, fit).await
    }

    /// Makes room for new files and removes stale temporary extraction folders.
    pub fn tidy(&self) {
        clean_stale_dirs(&self.folder);
        keep::shrink(&self.folder, DISK_LIMIT);
        self.disk_presence.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.written_since_tidy.store(0, Ordering::Relaxed);
    }

    fn note_write(&self, len: usize) {
        let total = self.written_since_tidy.fetch_add(len as u64, Ordering::Relaxed) + len as u64;
        if total > DISK_LIMIT / 2 && !self.tidying.swap(true, Ordering::AcqRel) {
            struct Reset(Arc<AtomicBool>);
            impl Drop for Reset {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let reset = Reset(Arc::clone(&self.tidying));
            let folder = self.folder.clone();
            self.written_since_tidy.store(0, Ordering::Relaxed);
            tokio::task::spawn_blocking(move || {
                let _reset = reset;
                clean_stale_dirs(&folder);
                keep::shrink(&folder, DISK_LIMIT);
            });
        }
    }

    pub async fn load(&self, url: &str, fit: Fit) -> anyhow::Result<Picture> {
        if let Some(film) = url.strip_prefix(FILM) {
            return self.load_film(url, PathBuf::from(film), fit).await;
        }
        let bytes = match url {
            CLOUDS => Bytes::from_static(include_bytes!("../art/clouds.jpg")),
            ICON => Bytes::from_static(include_bytes!("../../app/icons/polarity.png")),
            _ => self.bytes(url).await?,
        };
        self.decode(bytes, fit).await
    }

    async fn decode(&self, bytes: Bytes, fit: Fit) -> anyhow::Result<Picture> {
        // A started blocking job outlives a cancelled card. Keep its slot until the work actually ends.
        let turn = self.decoders.clone().acquire_owned().await?;
        tokio::task::spawn_blocking(move || {
            let _turn = turn;
            draw(&bytes, fit)
        })
        .await?
    }

    async fn load_film(&self, url: &str, film: PathBuf, fit: Fit) -> anyhow::Result<Picture> {
        // Another film can be given the same name.
        let meta = tokio::fs::metadata(&film).await?;
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let key = keep::file_name(&format!("{url} {modified} {}", meta.len()));
        let kept = self.folder.join(&key);

        if let Ok(bytes) = tokio::fs::read(&kept).await {
            return self.decode(bytes.into(), fit).await;
        }

        for _ in 0..3 {
            let (tx, mut guard) = match claim(&self.in_flight_films, &key) {
                Ticket::Wait(mut rx) => match rx.recv().await {
                    Ok(Ok(bytes)) => return self.decode(bytes, fit).await,
                    Ok(Err(error)) => bail!("{error}"),
                    Err(_) => continue,
                },
                Ticket::Lead(tx, guard) => (tx, guard),
            };

            let result = self.extract_film(&film, &key, &kept, fit).await;
            match result {
                Ok((picture, bytes)) => {
                    guard.finish();
                    let _ = match bytes {
                        Some(bytes) => tx.send(Ok(bytes)),
                        None => tx.send(Err("could not cache film picture".to_owned())),
                    };
                    return Ok(picture);
                }
                Err(error) => {
                    guard.finish();
                    let _ = tx.send(Err(format!("{error:#}")));
                    return Err(error);
                }
            }
        }
        bail!("film picture extraction cancelled")
    }

    async fn extract_film(
        &self,
        film: &Path,
        key: &str,
        kept: &Path,
        fit: Fit,
    ) -> anyhow::Result<(Picture, Option<Bytes>)> {
        let _film_turn = self.film_jobs.acquire().await?;
        if let Ok(bytes) = tokio::fs::read(kept).await {
            let bytes = Bytes::from(bytes);
            let picture = self.decode(bytes.clone(), fit).await?;
            return Ok((picture, Some(bytes)));
        }

        let film_for_shell = film.to_path_buf();
        let shell_frame = tokio::task::spawn_blocking(move || crate::frames::raw_frame_of(&film_for_shell)).await?;
        if let Ok(raw) = shell_frame {
            let kept_path = kept.to_path_buf();
            let turn = self.decoders.clone().acquire_owned().await?;
            let (picture, jpeg) = tokio::task::spawn_blocking(move || -> anyhow::Result<(Picture, Option<Bytes>)> {
                let _turn = turn;
                let encoded = encode_jpeg(&raw).ok().map(Bytes::from);
                if let Some(bytes) = encoded.as_ref()
                    && let Err(error) = keep::write(&kept_path, bytes)
                {
                    tracing::debug!("could not keep a film picture: {error}");
                }
                let picture = shaped_raw(raw, fit)?;
                Ok((picture, encoded))
            })
            .await??;
            if let Some(bytes) = jpeg.as_ref() {
                self.note_write(bytes.len());
            }
            return Ok((picture, jpeg));
        }

        // Keep mpv temp folders under `tmp/` so `tidy()` can sweep any left behind by crashes.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let own = self.folder.join("tmp").join(format!(
            "{key}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let bytes = Bytes::from(crate::frames::frame_by_mpv_async(film.to_path_buf(), own).await?);
        self.save_bg(kept.to_path_buf(), bytes.clone());
        let picture = self.decode(bytes.clone(), fit).await?;
        Ok((picture, Some(bytes)))
    }

    fn save_bg(&self, path: PathBuf, bytes: Bytes) {
        self.note_write(bytes.len());
        tokio::task::spawn_blocking(move || {
            if let Err(error) = keep::write(&path, &bytes) {
                tracing::debug!("could not keep a picture: {error}");
            }
        });
    }

    async fn bytes(&self, url: &str) -> anyhow::Result<Bytes> {
        if let Some(path) = url.strip_prefix("file:") {
            return Ok(Bytes::from(tokio::fs::read(path).await?));
        }
        let key = keep::file_name(url);
        let path = self.folder.join(&key);
        if let Ok(bytes) = tokio::fs::read(&path).await {
            self.note_disk_present(url);
            return Ok(Bytes::from(bytes));
        }

        for _ in 0..3 {
            let (tx, mut guard) = match claim(&self.in_flight_http, &key) {
                Ticket::Wait(mut rx) => match rx.recv().await {
                    Ok(Ok(bytes)) => return Ok(bytes),
                    Ok(Err(error)) => bail!("{error}"),
                    Err(_) => continue,
                },
                Ticket::Lead(tx, guard) => (tx, guard),
            };

            let fetched = self.download(url).await;
            match fetched {
                Ok(bytes) => {
                    self.note_disk_present(url);
                    self.save_bg(path, bytes.clone());
                    guard.finish();
                    let _ = tx.send(Ok(bytes.clone()));
                    return Ok(bytes);
                }
                Err(error) => {
                    guard.finish();
                    let _ = tx.send(Err(format!("{error:#}")));
                    return Err(error);
                }
            }
        }
        bail!("picture download cancelled")
    }

    async fn download(&self, url: &str) -> anyhow::Result<Bytes> {
        let _turn = self.downloads.acquire().await?;
        let mut answer = self.http.get(url).send().await?.error_for_status()?;
        let mut bytes = Vec::with_capacity(answer.content_length().unwrap_or(0).min(LARGEST_FILE as u64) as usize);
        while let Some(part) = answer.chunk().await? {
            ensure!(bytes.len() + part.len() <= LARGEST_FILE, "a picture of more than {LARGEST_FILE} bytes");
            bytes.extend_from_slice(&part);
        }
        ensure!(!bytes.is_empty(), "an empty picture");
        Ok(Bytes::from(bytes))
    }
}

fn clean_stale_dirs(folder: &Path) {
    let now = SystemTime::now();
    let is_stale = |path: &Path| {
        std::fs::metadata(path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > STALE_TEMP_AGE)
    };
    let sweep = |dir: &Path| {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|ty| ty.is_dir()) && is_stale(&path) {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    };
    sweep(&folder.join("tmp"));
    // Also sweep any legacy extraction dirs created directly under `folder`.
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|ty| ty.is_dir())
            && path.file_name().is_some_and(|name| name != "tmp")
            && is_stale(&path)
        {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

fn encode_jpeg(raw: &RawFrame) -> anyhow::Result<Vec<u8>> {
    let mut rgb = vec![0_u8; raw.bgra.len() / 4 * 3];
    for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(raw.bgra.as_chunks::<4>().0) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    let mut jpeg = Vec::with_capacity(raw.bgra.len() / 16);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90);
    encoder.encode(&rgb, raw.width, raw.height, ExtendedColorType::Rgb8)?;
    Ok(jpeg)
}

fn draw(bytes: &[u8], fit: Fit) -> anyhow::Result<Picture> {
    if let Fit::Icon { side } = fit
        && is_drawing(bytes)
    {
        return drawing(bytes, side);
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("not a picture")?;
    let turned = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(turned);
    shaped(image, fit)
}

fn shaped(image: DynamicImage, fit: Fit) -> anyhow::Result<Picture> {
    match fit {
        Fit::Cover { width, height } => cover_picture(image, width, height),
        Fit::Veiled { width, height } => Ok(picture(&veiled(cover_rgb(image, width, height)?))),
        Fit::Logo { width, height } => logo(image, width, height),
        Fit::Icon { side } => icon(image, side),
        Fit::Whole => Ok(picture(&image.into_rgb8())),
        Fit::Wash { is_light } => wash(image, is_light),
        Fit::Blurred => out_of_focus(image),
    }
}

fn shaped_raw(raw: RawFrame, fit: Fit) -> anyhow::Result<Picture> {
    match fit {
        Fit::Cover { width, height } => raw_cover_picture(raw, width, height),
        Fit::Veiled { width, height } => Ok(picture(&veiled(raw_cover_rgb(raw, width, height)?))),
        Fit::Blurred => {
            let small = raw_cover_rgb(raw, 192, 108)?;
            blur_vivid(small)
        }
        other => {
            let mut rgb = vec![0_u8; raw.bgra.len() / 4 * 3];
            for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(raw.bgra.as_chunks::<4>().0) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            let image = RgbImage::from_raw(raw.width, raw.height, rgb).context("a picture of another size")?;
            shaped(image.into(), other)
        }
    }
}

fn with_resizer<R>(f: impl FnOnce(&mut fir::Resizer) -> R) -> R {
    thread_local! {
        static RESIZER: RefCell<fir::Resizer> = RefCell::new(fir::Resizer::new());
    }
    RESIZER.with(|resizer| f(&mut resizer.borrow_mut()))
}

fn resized(image: &Image, crop: [f64; 4], width: u32, height: u32) -> anyhow::Result<Vec<u8>> {
    let mut smaller = Image::new(width.max(1), height.max(1), image.pixel_type());
    let [left, top, wide, high] = crop;
    let how = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::Lanczos3))
        .crop(left, top, wide, high)
        .use_alpha(false);
    with_resizer(|resizer| resizer.resize(image, &mut smaller, &how))?;
    Ok(smaller.into_vec())
}

fn picture(rgb: &RgbImage) -> Picture {
    let (width, height) = rgb.dimensions();
    let raw = rgb.as_raw();
    let mut pixels = vec![255_u8; raw.len() / 3 * 4];
    for (dst, src) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(raw.as_chunks::<3>().0) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    Picture { width, height, pixels }
}

/// Where the blur begins, and where it is as strong as it gets.
const VEIL: std::ops::Range<f32> = 0.46..0.9;
/// How far the strongest blur reaches, in parts of the height.
const VEIL_BLUR: f32 = 0.085;

/// Each row is blurred a little more than the one above it. In between a few blurs, two of them are mixed.
fn veiled(mut rgb: RgbImage) -> RgbImage {
    const STEPS: usize = 4;
    let (width, height) = rgb.dimensions();
    if width == 0 || height == 0 {
        return rgb;
    }
    let strongest = VEIL_BLUR * height as f32;
    // With what is above it, so that nothing is missing where the blur begins.
    let top = ((VEIL.start * height as f32 - strongest).max(0.0) as u32).min(height - 1);
    let sharp = image::imageops::crop_imm(&rgb, 0, top, width, height - top).to_image();
    let row_bytes = width as usize * 3;

    // Process rows monotonically so at most two blur buffers stay alive alongside `sharp`.
    let mut sharp = Some(sharp);
    let mut active_step: Option<usize> = None;
    let mut prev_blur: Option<RgbImage> = None;
    let mut curr_blur: Option<RgbImage> = None;
    let start_y = (VEIL.start * height as f32) as u32;
    let dst_raw: &mut [u8] = rgb.as_mut();

    for y in start_y..height {
        let way = ((y as f32 / height as f32 - VEIL.start) / (VEIL.end - VEIL.start)).clamp(0.0, 1.0);
        let at = way * way * (3.0 - 2.0 * way) * STEPS as f32;
        let step = (at as usize).min(STEPS - 1);
        let part = at - step as f32;

        if active_step != Some(step) {
            let from_step = active_step.map_or(0, |s| s + 1);
            for next in from_step..=step {
                let sharp_ref = sharp.as_ref().expect("sharp kept until last blur");
                let built = image::imageops::fast_blur(sharp_ref, strongest / (1 << (STEPS - 1 - next)) as f32);
                prev_blur = curr_blur.take();
                curr_blur = Some(built);
                if next + 1 == STEPS {
                    // Last blur is built; `sharp` is no longer needed.
                    sharp = None;
                }
            }
            active_step = Some(step);
        }

        let src_row = (y - top) as usize * row_bytes;
        let dst_row = &mut dst_raw[y as usize * row_bytes..][..row_bytes];
        let less_img = if step == 0 {
            sharp.as_ref().expect("sharp present for step 0")
        } else {
            prev_blur.as_ref().expect("prev blur present")
        };
        let more_img = curr_blur.as_ref().expect("curr blur present");
        let less_row = &less_img.as_raw()[src_row..][..row_bytes];
        let more_row = &more_img.as_raw()[src_row..][..row_bytes];
        let weight = (part * 256.0).round() as u32;
        let inv = 256 - weight;
        for ((dst, from), to) in
            dst_row.as_chunks_mut::<3>().0.iter_mut().zip(less_row.as_chunks::<3>().0).zip(more_row.as_chunks::<3>().0)
        {
            dst[0] = ((u32::from(from[0]) * inv + u32::from(to[0]) * weight + 128) >> 8) as u8;
            dst[1] = ((u32::from(from[1]) * inv + u32::from(to[1]) * weight + 128) >> 8) as u8;
            dst[2] = ((u32::from(from[2]) * inv + u32::from(to[2]) * weight + 128) >> 8) as u8;
        }
    }
    rgb
}

fn crop_rect(src_w: u32, src_h: u32, width: u32, height: u32) -> ([f64; 4], u32, u32) {
    let (own_width, own_height) = (f64::from(src_w), f64::from(src_h));
    let wanted = f64::from(width) / f64::from(height.max(1));
    let (wide, high) = if own_width / own_height > wanted {
        (own_height * wanted, own_height)
    } else {
        (own_width, own_width / wanted)
    };
    let left = (own_width - wide) / 2.0;
    // Heads are in the upper part of most pictures.
    let top = (own_height - high) * if own_height > own_width { 0.22 } else { 0.3 };
    // Not bigger than the pixels that are there.
    let part = (wide / f64::from(width)).min(1.0);
    let (out_w, out_h) =
        ((f64::from(width) * part).round().max(1.0) as u32, (f64::from(height) * part).round().max(1.0) as u32);
    ([left, top, wide, high], out_w, out_h)
}

fn raw_cover_picture(raw: RawFrame, width: u32, height: u32) -> anyhow::Result<Picture> {
    let (crop, out_w, out_h) = crop_rect(raw.width, raw.height, width, height);
    let source = Image::from_vec_u8(raw.width, raw.height, raw.bgra, fir::PixelType::U8x4)?;
    let mut pixels = resized(&source, crop, out_w, out_h)?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Ok(Picture { width: out_w, height: out_h, pixels })
}

fn raw_cover_rgb(raw: RawFrame, width: u32, height: u32) -> anyhow::Result<RgbImage> {
    let (crop, out_w, out_h) = crop_rect(raw.width, raw.height, width, height);
    let source = Image::from_vec_u8(raw.width, raw.height, raw.bgra, fir::PixelType::U8x4)?;
    let small = resized(&source, crop, out_w, out_h)?;
    let mut rgb = vec![0_u8; small.len() / 4 * 3];
    for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(small.as_chunks::<4>().0) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    RgbImage::from_raw(out_w, out_h, rgb).context("a picture of another size")
}

fn cover_picture(image: DynamicImage, width: u32, height: u32) -> anyhow::Result<Picture> {
    match image {
        DynamicImage::ImageRgb8(rgb) => {
            let (src_w, src_h) = rgb.dimensions();
            let (crop, out_w, out_h) = crop_rect(src_w, src_h, width, height);
            let source = Image::from_vec_u8(src_w, src_h, rgb.into_raw(), fir::PixelType::U8x3)?;
            let small = resized(&source, crop, out_w, out_h)?;
            let mut pixels = vec![255_u8; small.len() / 3 * 4];
            for (dst, src) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(small.as_chunks::<3>().0) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            Ok(Picture { width: out_w, height: out_h, pixels })
        }
        DynamicImage::ImageRgba8(rgba) => {
            let (src_w, src_h) = rgba.dimensions();
            let (crop, out_w, out_h) = crop_rect(src_w, src_h, width, height);
            let source = Image::from_vec_u8(src_w, src_h, rgba.into_raw(), fir::PixelType::U8x4)?;
            let mut pixels = resized(&source, crop, out_w, out_h)?;
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            Ok(Picture { width: out_w, height: out_h, pixels })
        }
        DynamicImage::ImageLuma8(luma) => {
            let (src_w, src_h) = luma.dimensions();
            let (crop, out_w, out_h) = crop_rect(src_w, src_h, width, height);
            let source = Image::from_vec_u8(src_w, src_h, luma.into_raw(), fir::PixelType::U8)?;
            let small = resized(&source, crop, out_w, out_h)?;
            let mut pixels = vec![255_u8; small.len() * 4];
            for (dst, &v) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(small.iter()) {
                dst[0] = v;
                dst[1] = v;
                dst[2] = v;
            }
            Ok(Picture { width: out_w, height: out_h, pixels })
        }
        DynamicImage::ImageLumaA8(luma_a) => {
            let (src_w, src_h) = luma_a.dimensions();
            let (crop, out_w, out_h) = crop_rect(src_w, src_h, width, height);
            let source = Image::from_vec_u8(src_w, src_h, luma_a.into_raw(), fir::PixelType::U8x2)?;
            let small = resized(&source, crop, out_w, out_h)?;
            let mut pixels = vec![255_u8; small.len() / 2 * 4];
            for (dst, src) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(small.as_chunks::<2>().0) {
                dst[0] = src[0];
                dst[1] = src[0];
                dst[2] = src[0];
            }
            Ok(Picture { width: out_w, height: out_h, pixels })
        }
        other => Ok(picture(&cover_rgb(other, width, height)?)),
    }
}

fn cover_rgb(image: DynamicImage, width: u32, height: u32) -> anyhow::Result<RgbImage> {
    let (src_w, src_h) = (image.width(), image.height());
    let (crop, out_w, out_h) = crop_rect(src_w, src_h, width, height);
    let small = match image {
        DynamicImage::ImageRgb8(rgb) => {
            let source = Image::from_vec_u8(src_w, src_h, rgb.into_raw(), fir::PixelType::U8x3)?;
            resized(&source, crop, out_w, out_h)?
        }
        DynamicImage::ImageRgba8(rgba) => {
            let source = Image::from_vec_u8(src_w, src_h, rgba.into_raw(), fir::PixelType::U8x4)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() / 4 * 3];
            for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.as_chunks::<4>().0) {
                dst[0] = src[0];
                dst[1] = src[1];
                dst[2] = src[2];
            }
            rgb
        }
        DynamicImage::ImageLuma8(luma) => {
            let source = Image::from_vec_u8(src_w, src_h, luma.into_raw(), fir::PixelType::U8)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() * 3];
            for (dst, &v) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.iter()) {
                dst[0] = v;
                dst[1] = v;
                dst[2] = v;
            }
            rgb
        }
        DynamicImage::ImageLumaA8(luma_a) => {
            let source = Image::from_vec_u8(src_w, src_h, luma_a.into_raw(), fir::PixelType::U8x2)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() / 2 * 3];
            for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.as_chunks::<2>().0) {
                dst[0] = src[0];
                dst[1] = src[0];
                dst[2] = src[0];
            }
            rgb
        }
        other => {
            let rgb = other.into_rgb8();
            let source = Image::from_vec_u8(rgb.width(), rgb.height(), rgb.into_raw(), fir::PixelType::U8x3)?;
            resized(&source, crop, out_w, out_h)?
        }
    };
    RgbImage::from_raw(out_w, out_h, small).context("a picture of another size")
}

/// Whether it is an SVG, which has no signature of its own.
fn is_drawing(bytes: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    start.trim_start_matches('\u{feff}').trim_start().starts_with('<') && start.contains("<svg")
}

fn drawing(bytes: &[u8], side: u32) -> anyhow::Result<Picture> {
    use resvg::{tiny_skia, usvg};
    // It comes from somebody else, so it gets nothing that is outside of it.
    let nothing =
        usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) };
    let tree = usvg::Tree::from_data(
        bytes,
        &usvg::Options::default(),
        &usvg::Resolvers { image_href: nothing, ..Default::default() },
    )?;
    let mut canvas = tiny_skia::Pixmap::new(side, side).context("an icon without a size")?;
    let (own, side) = (tree.size(), side as f32);
    let part = side / own.width().max(own.height());
    let middle = [own.width(), own.height()].map(|own| (side - own * part) / 2.0);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_row(part, 0.0, 0.0, part, middle[0], middle[1]),
        &mut canvas.as_mut(),
    );
    let (width, height) = (canvas.width(), canvas.height());
    let mut pixels = canvas.take();
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Ok(Picture { width, height, pixels })
}

fn icon(image: DynamicImage, side: u32) -> anyhow::Result<Picture> {
    let mut rgba = image.into_rgba8();
    for pixel in rgba.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        let [red, green, blue] = [0, 1, 2].map(|at| (u16::from(pixel[at]) * alpha).div_ceil(255) as u8);
        (pixel[0], pixel[1], pixel[2]) = (blue, green, red);
    }
    let (own_width, own_height) = rgba.dimensions();
    let (wide, high) = (f64::from(own_width), f64::from(own_height));
    let part = (f64::from(side) / wide.max(high)).min(1.0);
    let (width, height) = (((wide * part).round() as u32).max(1), ((high * part).round() as u32).max(1));
    let source = Image::from_vec_u8(own_width, own_height, rgba.into_raw(), fir::PixelType::U8x4)?;
    let small = resized(&source, [0.0, 0.0, wide, high], width, height)?;
    let whole = width.max(height);
    let mut pixels = vec![0_u8; (whole * whole * 4) as usize];
    let (left, top) = ((whole - width) / 2, (whole - height) / 2);
    for (y, row) in small.chunks_exact(width as usize * 4).enumerate() {
        let to = ((top as usize + y) * whole as usize + left as usize) * 4;
        pixels[to..][..row.len()].copy_from_slice(row);
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        pixel[..3].iter_mut().for_each(|part| *part = (*part).min(alpha));
    }
    Ok(Picture { width: whole, height: whole, pixels })
}

fn logo(image: DynamicImage, width: u32, height: u32) -> anyhow::Result<Picture> {
    let mut rgba: RgbaImage = image.into_rgba8();
    let (own_width, own_height) = rgba.dimensions();
    let stride = own_width as usize * 4;
    let raw = rgba.as_raw();
    let (mut left, mut top, mut right, mut bottom) = (own_width, own_height, 0_u32, 0_u32);
    let (mut light, mut weight, mut colour) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (y, row) in raw.chunks_exact(stride).enumerate() {
        let y = y as u32;
        for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] <= 12 {
                continue;
            }
            let x = x as u32;
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
            let red = f64::from(pixel[0]);
            let green = f64::from(pixel[1]);
            let blue = f64::from(pixel[2]);
            let alpha = f64::from(pixel[3]);
            light += (0.2126 * red + 0.7152 * green + 0.0722 * blue) * alpha;
            colour += (red.max(green).max(blue) - red.min(green).min(blue)) * alpha;
            weight += alpha;
        }
    }
    if weight == 0.0 {
        bail!("a logo with nothing on it");
    }
    let crop_w = right - left;
    let crop_h = bottom - top;
    let (wide, high) = (f64::from(crop_w), f64::from(crop_h));
    let part = (f64::from(width) / wide).min(f64::from(height) / high).min(1.0);
    let (out_w, out_h) = (((wide * part).round() as u32).max(1), ((high * part).round() as u32).max(1));

    // Dark monochrome logos become solid white: resize only their cropped alpha channel.
    if light / weight < 56.0 && colour / weight < 40.0 {
        let mut alpha = Vec::with_capacity(crop_w as usize * crop_h as usize);
        for y in top..bottom {
            let row = &raw[y as usize * stride..][left as usize * 4..right as usize * 4];
            alpha.extend(row.as_chunks::<4>().0.iter().map(|pixel| pixel[3]));
        }
        let source = Image::from_vec_u8(crop_w, crop_h, alpha, fir::PixelType::U8)?;
        let small = resized(&source, [0.0, 0.0, wide, high], out_w, out_h)?;
        let mut pixels = vec![0_u8; small.len() * 4];
        for (dst, &a) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(small.iter()) {
            dst[0] = a;
            dst[1] = a;
            dst[2] = a;
            dst[3] = a;
        }
        return Ok(Picture { width: out_w, height: out_h, pixels });
    }

    // Premultiply and swap R/B only inside the cropped bounding box.
    let raw_mut: &mut [u8] = rgba.as_mut();
    for y in top..bottom {
        let row = &mut raw_mut[y as usize * stride..][left as usize * 4..right as usize * 4];
        for pixel in row.as_chunks_mut::<4>().0 {
            let alpha = pixel[3];
            if alpha == 0 {
                pixel[0] = 0;
                pixel[1] = 0;
                pixel[2] = 0;
            } else if alpha == 255 {
                pixel.swap(0, 2);
            } else {
                let red = pixel[0];
                let green = pixel[1];
                let blue = pixel[2];
                let a = u16::from(alpha);
                pixel[0] = (u16::from(blue) * a).div_ceil(255) as u8;
                pixel[1] = (u16::from(green) * a).div_ceil(255) as u8;
                pixel[2] = (u16::from(red) * a).div_ceil(255) as u8;
            }
        }
    }
    // The pixels are premultiplied already, so every channel is averaged on its own.
    let source = Image::from_vec_u8(own_width, own_height, rgba.into_raw(), fir::PixelType::U8x4)?;
    let mut pixels = resized(&source, [f64::from(left), f64::from(top), wide, high], out_w, out_h)?;
    // Overshoot at sharp edges must not make a colour stronger than its alpha.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = pixel[3];
        pixel[0] = pixel[0].min(alpha);
        pixel[1] = pixel[1].min(alpha);
        pixel[2] = pixel[2].min(alpha);
    }
    Ok(Picture { width: out_w, height: out_h, pixels })
}

fn out_of_focus(image: DynamicImage) -> anyhow::Result<Picture> {
    let small = cover_rgb(image, 192, 108)?;
    blur_vivid(small)
}

fn blur_vivid(small: RgbImage) -> anyhow::Result<Picture> {
    let mut soft = image::imageops::fast_blur(&small, small.height() as f32 / 14.0);
    for pixel in soft.pixels_mut() {
        pixel.0 = vivid(pixel.0.map(f32::from)).map(|value| value.round() as u8);
    }
    Ok(picture(&soft))
}

/// Small enough that only colours are left, big enough to be stretched over a window.
const WASH: (u32, u32) = (256, 144);

fn resize_whole_rgb(image: DynamicImage, out_w: u32, out_h: u32) -> anyhow::Result<Vec<u8>> {
    let (src_w, src_h) = (image.width(), image.height());
    let crop = [0.0, 0.0, f64::from(src_w), f64::from(src_h)];
    match image {
        DynamicImage::ImageRgb8(rgb) => {
            let source = Image::from_vec_u8(src_w, src_h, rgb.into_raw(), fir::PixelType::U8x3)?;
            resized(&source, crop, out_w, out_h)
        }
        DynamicImage::ImageRgba8(rgba) => {
            let source = Image::from_vec_u8(src_w, src_h, rgba.into_raw(), fir::PixelType::U8x4)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() / 4 * 3];
            for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.as_chunks::<4>().0) {
                dst[0] = src[0];
                dst[1] = src[1];
                dst[2] = src[2];
            }
            Ok(rgb)
        }
        DynamicImage::ImageLuma8(luma) => {
            let source = Image::from_vec_u8(src_w, src_h, luma.into_raw(), fir::PixelType::U8)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() * 3];
            for (dst, &v) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.iter()) {
                dst[0] = v;
                dst[1] = v;
                dst[2] = v;
            }
            Ok(rgb)
        }
        DynamicImage::ImageLumaA8(luma_a) => {
            let source = Image::from_vec_u8(src_w, src_h, luma_a.into_raw(), fir::PixelType::U8x2)?;
            let out = resized(&source, crop, out_w, out_h)?;
            let mut rgb = vec![0_u8; out.len() / 2 * 3];
            for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(out.as_chunks::<2>().0) {
                dst[0] = src[0];
                dst[1] = src[0];
                dst[2] = src[0];
            }
            Ok(rgb)
        }
        other => {
            let rgb = other.into_rgb8();
            let source = Image::from_vec_u8(rgb.width(), rgb.height(), rgb.into_raw(), fir::PixelType::U8x3)?;
            resized(&source, crop, out_w, out_h)
        }
    }
}

fn wash(image: DynamicImage, is_light: bool) -> anyhow::Result<Picture> {
    let (few_x, few_y) = (24_u32, 14_u32);
    let small = resize_whole_rgb(image, few_x, few_y)?;
    let mut few: Vec<[f32; 3]> =
        small.as_chunks::<3>().0.iter().map(|rgb| [rgb[0], rgb[1], rgb[2]].map(f32::from)).collect();
    let mut scratch = vec![[0.0; 3]; few.len()];
    for _ in 0..3 {
        blurred_into(&few, &mut scratch, few_x as usize, few_y as usize);
        std::mem::swap(&mut few, &mut scratch);
    }
    even_out(&mut few);
    let (width, height) = WASH;
    let xs = spline_axis(width, few_x as usize);
    let ys = spline_axis(height, few_y as usize);
    let mut pixels = Vec::with_capacity((4 * width * height) as usize);
    for (y, (y_idx, along)) in ys.iter().enumerate() {
        let down = (y as f32 + 0.5) / height as f32;
        // Whole behind the bar and most of the hero, gone at the lower edge.
        let rest = ((1.0 - down) / 0.55).clamp(0.0, 1.0);
        let strength = rest * rest * (3.0 - 2.0 * rest);
        let row_offsets = y_idx.map(|yi| yi * few_x as usize);
        for (x, (x_idx, across)) in xs.iter().enumerate() {
            let color = smooth_precomputed(&few, &row_offsets, along, x_idx, across);
            let color = if is_light { lightened(color) } else { vivid(color) };
            // Without a little noise, a slow gradient shows its steps.
            let noise = grain(x as u32, y as u32);
            let channel = |value: f32| (value * strength + noise).clamp(0.0, 255.0 * strength) as u8;
            let alpha = (255.0 * strength + noise).clamp(0.0, 255.0) as u8;
            pixels.extend([
                channel(color[2]).min(alpha),
                channel(color[1]).min(alpha),
                channel(color[0]).min(alpha),
                alpha,
            ]);
        }
    }
    Ok(Picture { width, height, pixels })
}

fn luminance([red, green, blue]: [f32; 3]) -> f32 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn vivid(color: [f32; 3]) -> [f32; 3] {
    let gray = luminance(color);
    color.map(|value| (gray + 1.35 * (value - gray)).clamp(0.0, 255.0))
}

/// The same hue, light and soft like tinted paper. What has no hue becomes white.
fn lightened(color: [f32; 3]) -> [f32; 3] {
    /// How light it is at least, as a whole and in its darkest channel.
    const LEAST: (f32, f32) = (208.0, 164.0);
    let most = color.into_iter().fold(1.0, f32::max);
    let full = color.map(|value| value * 255.0 / most);
    let missing = |from: f32, to: f32| (to - from) / (255.0 - from).max(1.0);
    let darkest = full.into_iter().fold(255.0, f32::min);
    let white = missing(luminance(full), LEAST.0).max(missing(darkest, LEAST.1)).clamp(0.0, 1.0);
    full.map(|value| value + white * (255.0 - value))
}

/// Dark pictures give as much light as bright ones, and no part of a picture gives nothing.
fn even_out(few: &mut [[f32; 3]]) {
    const LIGHT: std::ops::Range<f32> = 72.0..116.0;
    let mut average = [0.0; 3];
    let inv = 1.0 / few.len() as f32;
    for color in few.iter() {
        (0..3).for_each(|channel| average[channel] += color[channel] * inv);
    }
    let light = luminance(average);
    let by = (light.clamp(LIGHT.start, LIGHT.end) / light.max(1.0)).min(4.0);
    for color in few {
        (0..3).for_each(|channel| color[channel] = by * (0.7 * color[channel] + 0.3 * average[channel]));
    }
}

fn blurred_into(from: &[[f32; 3]], to: &mut [[f32; 3]], width: usize, height: usize) {
    let at = |x: isize, y: isize| {
        from[y.clamp(0, height as isize - 1) as usize * width + x.clamp(0, width as isize - 1) as usize]
    };
    const K: [f32; 3] = [0.25, 0.5, 0.25];
    for y in 0..height as isize {
        for x in 0..width as isize {
            let mut sum = [0.0; 3];
            for dy in -1..=1_isize {
                let wy = K[(dy + 1) as usize];
                for dx in -1..=1_isize {
                    let weight = K[(dx + 1) as usize] * wy;
                    let color = at(x + dx, y + dy);
                    sum[0] += weight * color[0];
                    sum[1] += weight * color[1];
                    sum[2] += weight * color[2];
                }
            }
            to[y as usize * width + x as usize] = sum;
        }
    }
}

fn spline_axis(dst_len: u32, src_len: usize) -> Vec<([usize; 4], [f32; 4])> {
    let weights = |t: f32| {
        let s = 1.0 - t;
        let ends = [s * s * s, t * t * t];
        [
            ends[0] / 6.0,
            (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0,
            (3.0 * s * s * s - 6.0 * s * s + 4.0) / 6.0,
            ends[1] / 6.0,
        ]
    };
    let max = src_len as isize - 1;
    (0..dst_len)
        .map(|i| {
            let pos = (i as f32 + 0.5) / dst_len as f32 * src_len as f32 - 0.5;
            let floor = pos.floor();
            let base = floor as isize;
            let idx = [0_isize, 1, 2, 3].map(|step| (base + step - 1).clamp(0, max) as usize);
            (idx, weights(pos - floor))
        })
        .collect()
}

/// Between the few colours along a curve without corners, a cubic B-spline.
fn smooth_precomputed(
    from: &[[f32; 3]],
    row_offsets: &[usize; 4],
    along: &[f32; 4],
    x_idx: &[usize; 4],
    across: &[f32; 4],
) -> [f32; 3] {
    let mut sum = [0.0; 3];
    for (row, &high) in row_offsets.iter().zip(along.iter()) {
        for (&col, &wide) in x_idx.iter().zip(across.iter()) {
            let w = wide * high;
            let color = from[row + col];
            sum[0] += w * color[0];
            sum[1] += w * color[1];
            sum[2] += w * color[2];
        }
    }
    sum
}

/// Between 0 and 1, evenly spread and the same every time.
fn grain(x: u32, y: u32) -> f32 {
    (52.982_918 * (0.067_110_56 * x as f32 + 0.005_837_15 * y as f32).fract()).fract()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::time::Instant;

    fn file(image: &RgbaImage) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[tokio::test]
    async fn cached_and_bundled_artwork_decode_to_the_same_pixels() {
        let dir = std::env::temp_dir().join(format!("polarity-pictures-{}", std::process::id()));
        let pictures = Pictures::new(reqwest::Client::new(), dir.clone());
        let key = "test-clouds";
        keep::write(&dir.join(keep::file_name(key)), include_bytes!("../art/clouds.jpg")).unwrap();
        let fit = Fit::Cover { width: 320, height: 180 };
        let (cached, bundled) = tokio::join!(pictures.load(key, fit), pictures.load(CLOUDS, fit));
        assert_eq!(cached.unwrap(), bundled.unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_portrait_fills_a_wide_card_with_its_upper_part() {
        // Red above, blue below.
        let portrait =
            RgbaImage::from_fn(200, 300, |_, y| if y < 150 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 255, 255]) });
        let card = draw(&file(&portrait), Fit::Cover { width: 160, height: 90 }).unwrap();
        assert_eq!((card.width, card.height), (160, 90));
        let pixel = |x: usize, y: usize| &card.pixels[4 * (y * 160 + x)..][..4];
        assert_eq!(pixel(80, 45), [0, 0, 255, 255], "the middle of the card is red");
    }

    #[test]
    fn a_veil_is_sharp_above_and_ever_softer_below() {
        // Stripes, whose contrast tells how sharp a row is.
        let stripes =
            RgbaImage::from_fn(640, 360, |x, _| if x / 8 % 2 == 0 { Rgba([255; 4]) } else { Rgba([0, 0, 0, 255]) });
        let since = Instant::now();
        let card = draw(&file(&stripes), Fit::Veiled { width: 640, height: 360 }).unwrap();
        eprintln!("a veil took {:?}", since.elapsed());
        let contrast = |y: usize| {
            let row = card.pixels[4 * 640 * y..][..4 * 640].iter().step_by(4).skip(100).take(400);
            i32::from(*row.clone().max().unwrap()) - i32::from(*row.min().unwrap())
        };
        assert_eq!(contrast(100), 255);
        let all: Vec<_> = (170..360).step_by(10).map(contrast).collect();
        assert!(all.windows(2).all(|pair| pair[1] <= pair[0] + 2), "{all:?}");
        assert!(contrast(355) < 12, "{all:?}");
    }

    #[test]
    fn out_of_focus_only_the_colours_are_left() {
        let stripes = RgbaImage::from_fn(640, 360, |x, _| {
            if x / 8 % 2 == 0 { Rgba([200, 40, 40, 255]) } else { Rgba([100, 20, 20, 255]) }
        });
        let soft = draw(&file(&stripes), Fit::Blurred).unwrap();
        let row: Vec<_> =
            soft.pixels[4 * 192 * 54..][..4 * 192].iter().skip(2).step_by(4).skip(20).take(150).copied().collect();
        assert_eq!((soft.width, soft.height), (192, 108));
        assert!(row.iter().max().unwrap() - row.iter().min().unwrap() < 8, "no stripes any more: {row:?}");
        assert!(row[0] > 150, "and still red");
    }

    #[test]
    fn a_picture_is_never_made_bigger() {
        let small = RgbaImage::from_pixel(64, 36, Rgba([9, 9, 9, 255]));
        let card = draw(&file(&small), Fit::Cover { width: 1280, height: 720 }).unwrap();
        assert_eq!((card.width, card.height), (64, 36));
    }

    #[test]
    fn a_logo_loses_its_borders_and_black_turns_white() {
        let mark = |ink: [u8; 4]| {
            RgbaImage::from_fn(300, 200, |x, y| {
                if (50..250).contains(&x) && (80..120).contains(&y) { Rgba(ink) } else { Rgba([0; 4]) }
            })
        };
        let black = draw(&file(&mark([10, 10, 10, 255])), Fit::Logo { width: 100, height: 100 }).unwrap();
        assert_eq!((black.width, black.height), (100, 20));
        assert_eq!(black.pixels[4 * (10 * 100 + 50)..][..4], [255; 4]);
        let red = draw(&file(&mark([200, 0, 0, 255])), Fit::Logo { width: 100, height: 100 }).unwrap();
        assert_eq!(red.pixels[4 * (10 * 100 + 50)..][..4], [0, 0, 200, 255], "a colour stays");
        assert!(draw(&file(&RgbaImage::new(20, 20)), Fit::Logo { width: 9, height: 9 }).is_err());
    }

    #[test]
    fn a_wash_has_the_colours_and_ends_in_nothing() {
        let green = RgbaImage::from_pixel(160, 90, Rgba([20, 120, 60, 255]));
        let wash = draw(&file(&green), Fit::Wash { is_light: false }).unwrap();
        let row = |y: u32| &wash.pixels[(4 * y * wash.width) as usize..][..4];
        let [blue, green, red, alpha] = row(0) else { panic!() };
        assert!(*alpha > 250 && green > blue && blue > red);
        assert!(row(wash.height - 1)[3] < 3);
        let night = file(&RgbaImage::from_pixel(160, 90, Rgba([12, 6, 24, 255])));
        let on_dark = draw(&night, Fit::Wash { is_light: false }).unwrap();
        assert!(on_dark.pixels[0] > 80, "a dark picture still gives light");
        let on_light = draw(&night, Fit::Wash { is_light: true }).unwrap();
        let [blue, green, red, _] = on_light.pixels[..4] else { panic!() };
        assert!(blue > 240 && green > 150 && red > green, "a light violet instead of a dark one");
        let gray = draw(&file(&RgbaImage::from_pixel(160, 90, Rgba([90, 90, 90, 255]))), Fit::Wash { is_light: true })
            .unwrap();
        assert!(gray.pixels[..4].iter().all(|value| *value > 250), "no hue, no tint");
        assert!(wash.pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[..3].iter().all(|value| *value <= pixel[3])));
    }

    #[test]
    fn servers_with_several_sizes_are_known() {
        let sizes_of = |url: &str| sizes(url).into_iter().map(|(width, _)| width).collect::<Vec<_>>();
        assert_eq!(sizes_of("https://image.tmdb.org/t/p/w780/a.jpg"), [780, 1280, 3840]);
        assert_eq!(sizes_of("https://images.metahub.space/background/large/tt1/img"), [480, 1920]);
        assert_eq!(sizes_of("https://image.tmdb.org/t/p/w342/a.jpg"), [u32::MAX]);
        assert_eq!(sizes_of("https://example.org/a.jpg"), [u32::MAX]);
    }

    #[test]
    fn speculative_capping_bounds_width_and_url_on_all_platforms() {
        assert_eq!(
            capped_fit(Fit::Cover { width: 1920, height: 1080 }, SPECULATIVE_MAX_WIDTH),
            Fit::Cover { width: 1280, height: 720 }
        );
        assert_eq!(
            capped_fit(Fit::Cover { width: 960, height: 540 }, SPECULATIVE_MAX_WIDTH),
            Fit::Cover { width: 960, height: 540 }
        );
        let url = "https://image.tmdb.org/t/p/w780/hero.jpg";
        assert!(capped_size_url(url, 1920, Some(SPECULATIVE_MAX_WIDTH)).contains("/w1280/"));
        assert!(capped_size_url(url, 2400, Some(SPECULATIVE_MAX_WIDTH)).contains("/w1280/"));
        assert!(capped_size_url(url, 570, Some(SPECULATIVE_MAX_WIDTH)).contains("/w780/"));
    }

    #[tokio::test]
    async fn warm_bytes_and_disk_presence_skip_non_http_and_hit_disk_cache() {
        let dir = std::env::temp_dir().join(format!("polarity-pictures-warm-{}", std::process::id()));
        let pictures = Pictures::new(reqwest::Client::new(), dir.clone());
        assert!(pictures.decoder_headroom() >= 2);
        assert!(!pictures.warm_bytes(CLOUDS).await.unwrap());
        assert!(!pictures.warm_bytes("film:/tmp/a.mkv").await.unwrap());
        assert!(!pictures.is_cached_on_disk("file:/tmp/a.jpg"));

        let url = "https://example.invalid/preheat-hero.jpg";
        assert!(!pictures.is_cached_on_disk(url));
        keep::write(&dir.join(keep::file_name(url)), include_bytes!("../art/clouds.jpg")).unwrap();
        assert!(pictures.warm_bytes(url).await.unwrap());
        assert!(pictures.is_cached_on_disk(url));
        pictures.tidy();
        assert!(pictures.is_cached_on_disk(url));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
