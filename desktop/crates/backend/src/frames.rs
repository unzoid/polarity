//! Pictures out of films on this computer, as Windows shows them in its folders. What Windows can't decode
//! is left to mpv.

use anyhow::{Context as _, ensure};
#[cfg(test)]
use image::RgbImage;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long mpv may take to open a film and to find a place in it.
const PATIENCE: Duration = Duration::from_secs(20);
const POLL_START: Duration = Duration::from_millis(10);
const POLL_MAX: Duration = Duration::from_millis(80);

/// Raw BGRA pixels from a film frame, top row first.
pub(crate) struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

fn mpv_command(mpv: &Path, film: &Path, folder: &Path) -> Command {
    let mut order = Command::new(mpv);
    order.args(["--config=no", "--ytdl=no", "--load-scripts=no", "--autoload-files=no", "--msg-level=all=no"]);
    order.args(["--vo=image", "--vo-image-format=jpg", "--vo-image-jpeg-quality=92", "--vf=scale=1280:-2"]);
    order.args(["--frames=1", "--start=20%", "--hr-seek=no", "--audio=no", "--sub=no", "--hwdec=no"]);
    let mut into = std::ffi::OsString::from("--vo-image-outdir=");
    into.push(folder);
    order.arg(into).arg("--").arg(film).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
        order.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
    }
    order
}

/// Kills and reaps mpv and removes its temporary output folder if dropped before finishing.
struct ChildGuard {
    child: Option<Child>,
    folder: Option<PathBuf>,
    async_cleanup: bool,
}

impl ChildGuard {
    fn new(child: Child, folder: PathBuf, async_cleanup: bool) -> Self {
        Self { child: Some(child), folder: Some(folder), async_cleanup }
    }

    fn disarm(&mut self) {
        self.child = None;
        self.folder = None;
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let child = self.child.take();
        let folder = self.folder.take();
        if let Some(mut child) = child {
            let _ = child.kill();
            if self.async_cleanup
                && let Ok(handle) = tokio::runtime::Handle::try_current()
            {
                handle.spawn_blocking(move || {
                    let _ = child.wait();
                    if let Some(folder) = folder {
                        let _ = std::fs::remove_dir_all(folder);
                    }
                });
                return;
            }
            let _ = child.wait();
        }
        if let Some(folder) = folder {
            if self.async_cleanup
                && let Ok(handle) = tokio::runtime::Handle::try_current()
            {
                handle.spawn_blocking(move || {
                    let _ = std::fs::remove_dir_all(folder);
                });
                return;
            }
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// A picture from somewhere in a film, as a JPEG. mpv writes it into `folder` first.
#[cfg(test)]
pub fn frame_by_mpv(film: &Path, folder: &Path) -> anyhow::Result<Vec<u8>> {
    let mpv = crate::player::program().context("there is no mpv")?;
    std::fs::create_dir_all(folder)?;
    let mut guard = ChildGuard::new(mpv_command(&mpv, film, folder).spawn()?, folder.to_path_buf(), false);
    let begun = Instant::now();
    let mut wait = POLL_START;
    let done = loop {
        let child = guard.child.as_mut().expect("child is present");
        if let Some(done) = child.try_wait()? {
            guard.child = None;
            break done;
        }
        if begun.elapsed() > PATIENCE {
            drop(guard);
            anyhow::bail!("mpv took too long to show the film");
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(POLL_MAX);
    };
    let picture = std::fs::read(folder.join("00000001.jpg"));
    std::fs::remove_dir_all(folder).ok();
    guard.disarm();
    ensure!(done.success(), "mpv could not show the film: {done}");
    picture.context("mpv showed nothing")
}

/// Async version of [`frame_by_mpv`] that holds no blocking thread while waiting and kills mpv on drop.
pub(crate) async fn frame_by_mpv_async(film: PathBuf, folder: PathBuf) -> anyhow::Result<Vec<u8>> {
    let mpv = crate::player::program().context("there is no mpv")?;
    tokio::fs::create_dir_all(&folder).await?;
    let mut guard = ChildGuard::new(mpv_command(&mpv, &film, &folder).spawn()?, folder.clone(), true);
    let begun = Instant::now();
    let mut wait = POLL_START;
    let done = loop {
        let child = guard.child.as_mut().expect("child is present");
        if let Some(done) = child.try_wait()? {
            guard.child = None;
            break done;
        }
        if begun.elapsed() > PATIENCE {
            drop(guard);
            anyhow::bail!("mpv took too long to show the film");
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(POLL_MAX);
    };
    let picture = tokio::fs::read(folder.join("00000001.jpg")).await;
    let _ = tokio::fs::remove_dir_all(&folder).await;
    guard.disarm();
    ensure!(done.success(), "mpv could not show the film: {done}");
    picture.context("mpv showed nothing")
}

/// How big a picture is asked for, in pixels.
#[cfg(windows)]
const SIZE: (i32, i32) = (1280, 720);

/// Can take as long as Windows needs to open the film. Only films Windows can decode have one.
#[cfg(test)]
pub fn frame_of(film: &Path) -> anyhow::Result<RgbImage> {
    let frame = raw_frame_of(film)?;
    let mut rgb = vec![0_u8; frame.bgra.len() / 4 * 3];
    for (dst, src) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(frame.bgra.as_chunks::<4>().0) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
    }
    RgbImage::from_raw(frame.width, frame.height, rgb).context("a picture with too few pixels")
}

/// Same as [`frame_of`], keeping Windows' native BGRA layout to avoid a BGRA->RGB->BGRA round-trip.
#[cfg(windows)]
pub(crate) fn raw_frame_of(film: &Path) -> anyhow::Result<RawFrame> {
    use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, SIZE as Size};
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GetDIBits, GetObjectW, HBITMAP, HDC,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
    };
    use windows::core::HSTRING;

    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: made only after a successful start on this thread.
            unsafe { CoUninitialize() };
        }
    }
    struct Bitmap(HBITMAP);
    impl Drop for Bitmap {
        fn drop(&mut self) {
            // SAFETY: the shell gives it away, and nothing else has it.
            let _ = unsafe { DeleteObject(self.0.into()) };
        }
    }
    struct Dc(HDC);
    impl Drop for Dc {
        fn drop(&mut self) {
            // SAFETY: created for this call only.
            let _ = unsafe { DeleteDC(self.0) };
        }
    }

    // SAFETY: every handle is used before the guard that ends it is dropped, and the buffer has room for all rows.
    unsafe {
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _com = if com == RPC_E_CHANGED_MODE {
            None
        } else {
            com.ok()?;
            Some(Com)
        };
        let film: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(film), None)?;
        let bitmap =
            Bitmap(film.GetImage(Size { cx: SIZE.0, cy: SIZE.1 }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)?);
        let mut about = BITMAP::default();
        let read = GetObjectW(bitmap.0.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast()));
        ensure!(read != 0 && about.bmWidth > 0 && about.bmHeight > 0, "a picture without a size");
        let (width, height) = (about.bmWidth as u32, about.bmHeight as u32);
        let mut form = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: about.bmWidth,
                // The upper row first.
                biHeight: -about.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .context("a picture that is too large")?;
        let mut bgra: Vec<u8> = Vec::with_capacity(len);
        let screen = CreateCompatibleDC(None);
        ensure!(!screen.is_invalid(), "could not create a compatible DC");
        let _screen = Dc(screen);
        let rows = GetDIBits(screen, bitmap.0, 0, height, Some(bgra.as_mut_ptr().cast()), &mut form, DIB_RGB_COLORS);
        ensure!(rows == about.bmHeight, "only {rows} rows of a picture");
        bgra.set_len(len);
        Ok(RawFrame { width, height, bgra })
    }
}

#[cfg(not(windows))]
pub(crate) fn raw_frame_of(_: &Path) -> anyhow::Result<RawFrame> {
    anyhow::bail!("only Windows is asked for pictures of films")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `POLARITY_FILM=<file> cargo test -p polarity-backend frame -- --ignored`
    #[test]
    #[ignore = "needs a film"]
    fn a_film_has_a_picture() {
        let frame = frame_of(std::env::var_os("POLARITY_FILM").expect("a film").as_ref()).unwrap();
        assert!(frame.width() > frame.height() && frame.pixels().any(|pixel| pixel.0.iter().any(|value| *value > 40)));
    }

    /// The same, for a film Windows can't decode.
    #[test]
    #[ignore = "needs a film and mpv"]
    fn a_film_has_a_picture_in_mpv() {
        let folder = std::env::temp_dir().join(format!("polarity-frame-{}", std::process::id()));
        let picture = frame_by_mpv(std::env::var_os("POLARITY_FILM").expect("a film").as_ref(), &folder).unwrap();
        assert_eq!(image::load_from_memory(&picture).unwrap().width(), 1280);
        assert!(!folder.exists());
    }

    #[test]
    fn what_is_not_a_film_has_no_picture() {
        let nowhere = Path::new(r"C:\nowhere\at all.mkv");
        assert!(frame_of(nowhere).is_err());
        assert!(frame_by_mpv(nowhere, &std::env::temp_dir().join("polarity-no-frame")).is_err());
    }
}
