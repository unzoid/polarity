//! Plays a film without a window, and says how long its frames take: `inside <film> <width> <height> [picture.bmp]`.

use polarity_film::inside::{Core, Frame, Picture};
use std::io::Write as _;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let all: Vec<_> = std::env::args().skip(1).collect();
    let [film, width, height, rest @ ..] = &*all else { anyhow::bail!("inside <film> <width> <height> [picture]") };
    let line = format!(r"\\.\pipe\polarity-inside-{}", std::process::id());
    let options =
        ["--vo=libmpv", "--ao=null", "--config=no", "--hwdec=auto-safe", "--background-color=#000000", "--idle=yes"];
    let mut options: Vec<_> = options.map(String::from).into();
    options.push(format!("--input-ipc-server={line}"));
    options.extend(std::env::var("OPTIONS").unwrap_or_default().split_whitespace().map(String::from));
    let core = Core::new(&options, |unknown| println!("mpv doesn't know {unknown}"))?;
    let (told, frames) = channel();
    let picture = Picture::new(core, move || told.send(Instant::now()).unwrap_or_default())?;
    picture.resize([width.parse()?, height.parse()?]);
    std::thread::sleep(Duration::from_millis(300));
    let film = film.replace('\\', "/");
    writeln!(std::fs::OpenOptions::new().write(true).open(&line)?, r#"{{"command":["loadfile","{film}"]}}"#)?;
    let (begun, mut times, mut count) = (Instant::now(), Vec::new(), 0);
    while begun.elapsed() < Duration::from_secs(6) {
        let Ok(at) = frames.recv_timeout(Duration::from_secs(1)) else { continue };
        times.push(at);
        picture.take(|frame| count = frame.count.max(count));
        if times.len() == 90
            && let Some(file) = rest.first()
        {
            frames.recv_timeout(Duration::from_secs(1))?;
            picture.take(|frame| save(frame, file)).transpose()?;
        }
    }
    let mut steps: Vec<_> = times.windows(2).skip(20).map(|two| (two[1] - two[0]).as_secs_f64() * 1000.0).collect();
    steps.sort_by(f64::total_cmp);
    let at = |part: f64| steps.get((steps.len() as f64 * part) as usize).copied().unwrap_or_default();
    println!("{} told, {count} drawn, a step takes {:.1} ms, 99 of 100 under {:.1} ms", times.len(), at(0.5), at(0.99));
    Ok(())
}

fn save(frame: &Frame, file: &str) -> std::io::Result<()> {
    let [width, height] = frame.size;
    let mut head = b"BM".to_vec();
    for number in
        [54 + frame.pixels.len() as u32, 0, 54, 40, width, height.wrapping_neg(), 1 | 32 << 16, 0, 0, 0, 0, 0, 0]
    {
        head.extend(number.to_le_bytes());
    }
    head.extend(&frame.pixels);
    std::fs::write(file, head)
}
