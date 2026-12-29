//! Subtitles from elsewhere often belong to another release of a film: they are early, too fast, or go on
//! through a scene that was cut. Most films have subtitles of their own in some language, and the index of
//! the file says when those are seen. That is enough to put others in time.

use crate::backend::Backend;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
use tokio::sync::OnceCell;

/// How long somebody waits for their subtitles to be put in time.
const PATIENCE: Duration = Duration::from_secs(4);
const LARGEST_FILE: usize = 4 << 20;
const LARGEST_INDEX: u64 = 24 << 20;
/// Fewer lines than this say too little; more than this is pathological.
const FEWEST: usize = 20;
const MOST_LINES: usize = 6000;

/// From when to when something is said, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub from: f64,
    pub to: f64,
}

/// Where the film is that plays, and when its own subtitles are seen, once somebody asked.
#[derive(Clone)]
pub struct Film {
    pub(crate) url: String,
    /// As `Name: value`.
    pub(crate) headers: Vec<String>,
    pub(crate) is_file: bool,
    /// Since when its parts are known (`youtube.rs`), if it has some. mpv asks for each a piece at a time.
    pub(crate) in_pieces: Option<std::time::Instant>,
    lines: Arc<OnceCell<Arc<[Line]>>>,
}

impl Film {
    pub fn new(url: String, headers: Vec<String>, is_file: bool) -> Self {
        Self { url, headers, is_file, in_pieces: None, lines: Arc::default() }
    }

    pub(crate) fn in_pieces(url: String) -> Self {
        Self { in_pieces: Some(std::time::Instant::now()), ..Self::new(url, Vec::new(), false) }
    }

    async fn read(&self, http: &reqwest::Client, at: u64, length: u64) -> anyhow::Result<Vec<u8>> {
        let cap = usize::try_from(length).unwrap_or(0).min(LARGEST_INDEX as usize);
        if self.is_file {
            let mut file = tokio::fs::File::open(&self.url).await?;
            file.seek(std::io::SeekFrom::Start(at)).await?;
            let mut bytes = Vec::with_capacity(cap);
            file.take(length).read_to_end(&mut bytes).await?;
            return Ok(bytes);
        }
        let mut asked = http.get(&self.url).header("range", format!("bytes={at}-{}", at + length - 1));
        for (name, value) in self.headers.iter().filter_map(|header| header.split_once(": ")) {
            asked = asked.header(name, value);
        }
        let hide = reqwest::Error::without_url;
        let mut answer = asked.send().await.and_then(reqwest::Response::error_for_status).map_err(hide)?;
        // Who sends all of the film instead does not know about parts.
        anyhow::ensure!(
            answer.status() == reqwest::StatusCode::PARTIAL_CONTENT || at == 0,
            "no part of the film was sent"
        );
        let mut bytes = Vec::with_capacity(cap);
        while let Some(part) = answer.chunk().await.map_err(hide)? {
            bytes.extend_from_slice(&part);
            if bytes.len() as u64 >= length {
                bytes.truncate(length as usize);
                break;
            }
        }
        Ok(bytes)
    }

    /// The whole content of the element at a place.
    async fn element(&self, http: &reqwest::Client, at: u64) -> anyhow::Result<Vec<u8>> {
        let head = self.read(http, at, 16).await?;
        let (_, id) = number(&head, true).ok_or_else(|| anyhow::anyhow!("the index is damaged"))?;
        let (length, size) = number(&head[id..], false).ok_or_else(|| anyhow::anyhow!("the index is damaged"))?;
        anyhow::ensure!(length <= LARGEST_INDEX, "the index is too large");
        self.read(http, at + (id + size) as u64, length).await
    }

    /// When the subtitles in the film are seen. Empty if there are none, or the file doesn't tell.
    async fn own_lines(&self, http: &reqwest::Client) -> anyhow::Result<Vec<Line>> {
        let head = self.read(http, 0, 64 << 10).await?;
        if head.get(4..8) == Some(b"ftyp") {
            let index = self.movie(http, &head).await?;
            return Ok(movie_lines(&index));
        }
        let Some((segment, mut parts)) = Parts::of_film(&head) else { return Ok(Vec::new()) };
        for part in [TRACKS, INFO, CUES] {
            if parts.get(part).is_none()
                && let Some(at) = parts.places.iter().find(|(id, _)| *id == part).map(|(_, at)| segment + at)
            {
                parts.found.push((part, self.element(http, at).await?));
            }
        }
        Ok(parts.lines())
    }

    /// The index of an MP4, which is at its beginning or behind all of the film.
    async fn movie(&self, http: &reqwest::Client, head: &[u8]) -> anyhow::Result<Vec<u8>> {
        let mut at = 0;
        // What comes before it are few and large parts.
        for _ in 0..16 {
            let far = usize::try_from(at).ok().and_then(|at| head.get(at..at + 16)).map(<[u8]>::to_vec);
            let part = match far {
                Some(part) => part,
                None => self.read(http, at, 16).await?,
            };
            let Some((name, begins, length)) = boxed(&part) else { break };
            if name == *b"moov" {
                anyhow::ensure!(length - begins as u64 <= LARGEST_INDEX, "the index is too large");
                return self.read(http, at + begins as u64, length - begins as u64).await;
            }
            at += length;
        }
        anyhow::bail!("there is no index")
    }
}

/// The name of a part of an MP4, where its content begins, and how long all of it is.
fn boxed(bytes: &[u8]) -> Option<([u8; 4], usize, u64)> {
    let name = bytes.get(4..8)?.try_into().ok()?;
    let (begins, length) = match whole(&bytes[..4]) {
        1 => (16, whole(bytes.get(8..16)?)),
        length => (8, length),
    };
    // One without a length goes on to the end of the file.
    (length >= begins as u64).then_some((name, begins, length))
}

fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (name, begins, length) = boxed(bytes)?;
        let (own, rest) = bytes.split_at_checked(usize::try_from(length).ok()?)?;
        bytes = rest;
        Some((name, &own[begins..]))
    })
}

fn boxed_in<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter()
        .try_fold(bytes, |bytes, wanted| boxes(bytes).find(|(name, _)| name == *wanted).map(|(_, content)| content))
}

/// When the subtitles of an MP4 are seen, from its index.
fn movie_lines(index: &[u8]) -> Vec<Line> {
    let word = |bytes: &[u8], at: usize| bytes.get(at..at + 4).map(whole);
    let track = |track: &[u8]| -> Option<Vec<Line>> {
        let media = boxed_in(track, &[b"mdia"])?;
        let kind = boxed_in(media, &[b"hdlr"])?.get(8..12)?;
        if !matches!(kind, b"sbtl" | b"text" | b"subt") {
            return None;
        }
        let head = boxed_in(media, &[b"mdhd"])?;
        let scale = word(head, if head.first() == Some(&1) { 20 } else { 12 })?.max(1) as f64;
        let table = boxed_in(media, &[b"minf", b"stbl"])?;
        let (lengths, sizes) = (boxed_in(table, &[b"stts"])?, boxed_in(table, &[b"stsz"])?);
        let same = word(sizes, 4)?;
        let (mut lines, mut at, mut sample) = (Vec::new(), 0, 0);
        for run in lengths.get(8..)?.as_chunks::<8>().0 {
            let (count, length) = (whole(&run[..4]), whole(&run[4..]));
            for _ in 0..count {
                let size = if same > 0 { same } else { word(sizes, 12 + 4 * sample)? };
                // What says nothing fills the time between two lines.
                if size > 2 {
                    lines.push(Line { from: at as f64 / scale, to: (at + length) as f64 / scale });
                }
                at += length;
                sample += 1;
            }
        }
        Some(lines)
    };
    let tracks = boxes(index).filter(|(name, _)| name == b"trak");
    tracks.filter_map(|(_, content)| track(content)).max_by_key(Vec::len).unwrap_or_default()
}

/// Where the lines are when all that is known is when something changed on the screen. Most of the time that
/// is a line that comes and then goes, but the next one can also take its place at once.
fn guessed(changes: &[f64]) -> Vec<Line> {
    // How likely such a time is around another one, which it is so many times longer or shorter than.
    let near = |time: f64, usual: f64, times: f64| {
        let far = (time.max(0.01) / usual).ln() / times.ln();
        -0.5 * far * far - times.ln().ln()
    };
    let line = |time: f64| near(time, 2.3, 1.8);
    let gap = |time: f64| near(time, 1.2, 5.0);
    // The best way there that ends with a line on the screen, and that which ends without one.
    let mut scores = [0.0, f64::NEG_INFINITY];
    let mut came = Vec::with_capacity(changes.len());
    for pair in changes.windows(2) {
        let time = pair[1] - pair[0];
        let [stays, returns] = [scores[0] + line(time) - 2.3, scores[1] + gap(time)];
        came.push(stays >= returns);
        scores = [stays.max(returns), scores[0] + line(time) - 0.1];
    }
    // The last thing that happens is that one goes.
    let (mut is_seen, mut lines) = (false, Vec::new());
    for (pair, had_line) in changes.windows(2).zip(came).rev() {
        let was_seen = !is_seen || had_line;
        if was_seen {
            lines.push(Line { from: pair[0], to: pair[1] });
        }
        is_seen = was_seen;
    }
    lines.reverse();
    lines
}

const SEEK_HEAD: u64 = 0x114D_9B74;
const INFO: u64 = 0x1549_A966;
const TRACKS: u64 = 0x1654_AE6B;
const CUES: u64 = 0x1C53_BB6B;
const CLUSTER: u64 = 0x1F43_B675;

/// A number of Matroska and how many bytes it takes. Ids keep the bit that tells their length.
fn number(bytes: &[u8], is_id: bool) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    let size = first.leading_zeros() as usize + 1;
    let rest = bytes.get(1..size.min(9)).filter(|_| size <= 8)?;
    let start = if is_id { first } else { first & (0xFF_u16 >> size) as u8 };
    Some((rest.iter().fold(u64::from(start), |value, byte| value << 8 | u64::from(*byte)), size))
}

fn whole(bytes: &[u8]) -> u64 {
    bytes.iter().take(8).fold(0, |value, byte| value << 8 | u64::from(*byte))
}

/// The elements in some bytes, the last one as far as it is there.
fn elements(mut bytes: &[u8]) -> impl Iterator<Item = (u64, &[u8], bool)> {
    std::iter::from_fn(move || {
        let (id, first) = number(bytes, true)?;
        let (length, second) = number(&bytes[first..], false)?;
        let rest = &bytes[first + second..];
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        let content = &rest[..length.min(rest.len())];
        bytes = &rest[content.len()..];
        Some((id, content, content.len() == length))
    })
}

fn child(bytes: &[u8], wanted: u64) -> Option<&[u8]> {
    elements(bytes).find(|(id, ..)| *id == wanted).map(|(_, content, _)| content)
}

/// What the beginning of a file tells about it.
#[derive(Default)]
struct Parts {
    found: Vec<(u64, Vec<u8>)>,
    /// Where the others are, counted from where the segment begins.
    places: Vec<(u64, u64)>,
}

impl Parts {
    fn of_film(head: &[u8]) -> Option<(u64, Self)> {
        let mut top = elements(head);
        top.next().filter(|(id, ..)| *id == 0x1A45_DFA3)?;
        let (_, segment, _) = top.next().filter(|(id, ..)| *id == 0x1853_8067)?;
        let begins = segment.as_ptr() as usize - head.as_ptr() as usize;
        let mut parts = Self::default();
        for (id, content, is_whole) in elements(segment).take_while(|(id, ..)| *id != CLUSTER) {
            if id == SEEK_HEAD {
                let places = elements(content)
                    .filter_map(|(_, seek, _)| Some((whole(child(seek, 0x53AB)?), whole(child(seek, 0x53AC)?))));
                parts.places.extend(places);
            } else if is_whole {
                parts.found.push((id, content.to_vec()));
            }
        }
        Some((begins as u64, parts))
    }

    fn get(&self, wanted: u64) -> Option<&[u8]> {
        self.found.iter().find(|(id, _)| *id == wanted).map(|(_, content)| content.as_slice())
    }

    /// The lines of the track that has the most of them. The others may only translate signs.
    fn lines(&self) -> Vec<Line> {
        let (Some(tracks), Some(cues)) = (self.get(TRACKS), self.get(CUES)) else { return Vec::new() };
        let scale = self.get(INFO).and_then(|info| child(info, 0x2AD7B1)).map_or(1_000_000, whole) as f64 / 1e9;
        let mut all: Vec<Track> = elements(tracks)
            .filter_map(|(_, track, _)| {
                let codec = child(track, 0x86).filter(|codec| codec.starts_with(b"S_"))?;
                Some(Track {
                    number: whole(child(track, 0xD7)?),
                    is_blu_ray: codec.starts_with(b"S_HDMV"),
                    lines: Vec::new(),
                })
            })
            .collect();
        for (_, cue, _) in elements(cues) {
            let Some(at) = child(cue, 0xB3).map(|at| whole(at) as f64 * scale) else { continue };
            for (_, place, _) in elements(cue).filter(|(id, ..)| *id == 0xB7) {
                let track = child(place, 0xF7).map(whole);
                if let Some(track) = all.iter_mut().find(|own| Some(own.number) == track) {
                    let length = child(place, 0xB2).map(|length| whole(length) as f64 * scale);
                    track.lines.push((at, length.filter(|length| *length > 0.0)));
                }
            }
        }
        all.into_iter().map(Track::told).max_by_key(Vec::len).unwrap_or_default()
    }
}

/// Subtitles in a film, by their entries in its index.
struct Track {
    number: u64,
    is_blu_ray: bool,
    /// When each begins, and for how long it is seen.
    lines: Vec<(f64, Option<f64>)>,
}

impl Track {
    fn told(self) -> Vec<Line> {
        // Those of a Blu-ray are pictures, and have an entry for each that comes and for each that goes.
        if self.is_blu_ray && !self.lines.iter().any(|(_, length)| length.is_some()) {
            return guessed(&self.lines.iter().map(|(at, _)| *at).collect::<Vec<_>>());
        }
        self.lines.into_iter().map(|(from, length)| Line { from, to: from + length.unwrap_or(2.5) }).collect()
    }
}

/// `01:02:03,456` or `02:03.456`, in seconds.
fn time(text: &[u8]) -> Option<f64> {
    let text = std::str::from_utf8(text).ok()?.trim().replace(',', ".");
    text.split(':').try_fold(0.0, |all, part| Some(all * 60.0 + part.parse::<f64>().ok().filter(|part| *part >= 0.0)?))
}

/// The two times in a row of a file of subtitles, and what stands behind them.
fn times(row: &[u8]) -> Option<(Line, &[u8])> {
    let arrow = row.windows(3).position(|part| part == b"-->")?;
    let after = &row[arrow + 3..];
    let begins = after.iter().position(|byte| !byte.is_ascii_whitespace())?;
    let ends = after[begins..].iter().position(u8::is_ascii_whitespace).map_or(after.len(), |end| begins + end);
    let line = Line { from: time(&row[..arrow])?, to: time(&after[begins..ends])? };
    Some((line, &after[ends..]))
}

/// The lines of a file with SubRip or WebVTT in it.
pub fn lines(file: &[u8]) -> Vec<Line> {
    file.split(|byte| *byte == b'\n').filter_map(times).map(|(line, _)| line).collect()
}

/// The same file with other times. Everything else stays byte for byte, whatever its letters are kept as.
fn with_lines(file: &[u8], lines: &[Line]) -> Vec<u8> {
    let point = if file.starts_with(b"WEBVTT") || file.starts_with(b"\xEF\xBB\xBFWEBVTT") { '.' } else { ',' };
    let write_time = |out: &mut Vec<u8>, time: f64| {
        let all = (time.max(0.0) * 1000.0).round() as u64;
        let [hours, minutes, seconds] = [all / 3_600_000, all / 60_000 % 60, all / 1000 % 60];
        let _ = write!(out, "{hours:02}:{minutes:02}:{seconds:02}{point}{:03}", all % 1000);
    };
    let (mut lines, mut out) = (lines.iter(), Vec::with_capacity(file.len()));
    for row in file.split_inclusive(|byte| *byte == b'\n') {
        match times(row).and_then(|(_, rest)| Some((lines.next()?, rest))) {
            Some((line, rest)) => {
                write_time(&mut out, line.from);
                out.extend_from_slice(b" --> ");
                write_time(&mut out, line.to);
                out.extend_from_slice(rest);
            }
            None => out.extend_from_slice(row),
        }
    }
    out
}

/// When an event of Advanced SubStation is seen, what stands before its two times and what behind.
fn event(row: &[u8]) -> Option<(Line, &[u8], &[u8])> {
    if !row.starts_with(b"Dialogue:") {
        return None;
    }
    let mut commas = row.iter().enumerate().filter(|(_, byte)| **byte == b',').map(|(at, _)| at);
    let [first, second, third] = [commas.next()?, commas.next()?, commas.next()?];
    let line = Line { from: time(&row[first + 1..second])?, to: time(&row[second + 1..third])? };
    Some((line, &row[..=first], &row[third..]))
}

/// What is said in such a file, in order. Songs and signs would only confuse what is in time with what.
fn said(file: &[u8]) -> Vec<Line> {
    let is_sign = |text: &[u8]| {
        [&b"\\pos"[..], b"\\move", b"\\k", b"\\K"].iter().any(|own| text.windows(own.len()).any(|part| part == *own))
    };
    let events = file.split(|byte| *byte == b'\n').filter_map(event);
    let mut said: Vec<Line> =
        events.filter(|(line, _, text)| line.to > line.from && !is_sign(text)).map(|(line, ..)| line).collect();
    said.sort_by(|one, other| one.from.total_cmp(&other.from));
    said.dedup();
    said
}

/// The same file with every event moved as what is said around it was, from `own` to `fitted`.
fn with_said(file: &[u8], own: &[Line], fitted: &[Line]) -> Vec<u8> {
    let write_time = |out: &mut Vec<u8>, time: f64| {
        let all = (time.max(0.0) * 100.0).round() as u64;
        let _ = write!(out, "{}:{:02}:{:02}.{:02}", all / 360_000, all / 6000 % 60, all / 100 % 60, all % 100);
    };
    let mut out = Vec::with_capacity(file.len());
    for row in file.split_inclusive(|byte| *byte == b'\n') {
        let near = |line: &Line| own.partition_point(|own| own.from <= line.from).saturating_sub(1);
        match event(row)
            .and_then(|(line, head, rest)| Some((line, own.get(near(&line))?, fitted.get(near(&line))?, head, rest)))
        {
            Some((line, own, fitted, head, rest)) => {
                let speed = (fitted.to - fitted.from) / (own.to - own.from);
                out.extend_from_slice(head);
                write_time(&mut out, fitted.from + (line.from - own.from) * speed);
                out.push(b',');
                write_time(&mut out, fitted.from + (line.to - own.from) * speed);
                out.extend_from_slice(rest);
            }
            None => out.extend_from_slice(row),
        }
    }
    out
}

/// A file of subtitles in time with the film, unless it is already or belongs to another one.
fn in_time(file: &[u8], film: &[Line]) -> Option<Vec<u8>> {
    if ending(file) == "ass" {
        let own = said(file);
        return Some(with_said(file, &own, &fit(&own, film)?));
    }
    Some(with_lines(file, &fit(&lines(file), film)?))
}

/// How fine it is looked, and how far, in seconds.
const STEP: f64 = 0.05;
const REACH: f64 = 90.0;
const WAYS: usize = (2.0 * REACH / STEP) as usize + 1;
/// How many lines have to be better off for a scene to have been cut there.
const CUT: f32 = 5.0;
/// From one speed of film and television to another.
const SPEEDS: [f64; 7] = [1.0, 25.0 / 23.976, 23.976 / 25.0, 24.0 / 23.976, 23.976 / 24.0, 25.0 / 24.0, 24.0 / 25.0];
/// How much of the lines has to be seen together with those of the film, and how much more than before.
const LEAST: f32 = 0.6;
const GAIN: f32 = 0.08;

/// Puts lines in time with those of the film. `None` if they are already, or if they are not alike.
pub fn fit(own: &[Line], film: &[Line]) -> Option<Vec<Line>> {
    if own.len() < FEWEST || own.len() > MOST_LINES || film.len() < FEWEST {
        return None;
    }
    let index = |time: f64| ((time + REACH) / STEP).max(0.0) as usize;
    let last = film.iter().map(|line| line.to).fold(0.0, f64::max);
    let end = index(last + REACH);
    let mut said = vec![0.0_f32; end + 1];
    for line in film {
        said[index(line.from).min(end)..index(line.to).min(end)].fill(1.0);
    }
    // How much is said up to each moment.
    let mut sum = 0.0;
    for part in &mut said {
        let own = std::mem::replace(part, sum);
        sum += own;
    }
    // How much of a line is seen while the film says something, for each offset.
    let half = WAYS / 2;
    let together = |line: &Line, speed: f64| {
        let [from, to] = [line.from, line.to].map(|time| index(time * speed));
        let inv_length = 1.0 / (to.saturating_sub(from) as f32).max(1.0);
        let said = &said;
        move |way: usize| {
            let to_i = (to + way).saturating_sub(half).min(end);
            let from_i = (from + way).saturating_sub(half).min(end);
            (said[to_i] - said[from_i]) * inv_length
        }
    };
    let count = own.len() as f32;
    let before = own.iter().map(|line| together(line, 1.0)(half)).sum::<f32>() / count;
    // Since every overlap score is <= 1.0, no shift can beat `before + GAIN`.
    if before > 1.0 - GAIN + 1e-4 {
        return None;
    }

    // For each line the best way there that ends with each offset, where changing the offset costs something.
    let mut best: Option<(f32, f64, Vec<usize>)> = None;
    let mut came = vec![u16::MAX; WAYS * own.len()];
    let mut scores = vec![0.0_f32; WAYS];
    for speed in SPEEDS {
        scores.fill(0.0);
        for (line, came) in own.iter().zip(came.as_chunks_mut::<WAYS>().0) {
            let top = (0..WAYS).max_by(|one, other| scores[*one].total_cmp(&scores[*other])).unwrap_or(0);
            let jump = scores[top] - CUT;
            let together = together(line, speed);
            for (way, (score, came)) in scores.iter_mut().zip(came).enumerate() {
                let stays = *score >= jump;
                *came = if stays { way } else { top } as u16;
                *score = score.max(jump) + together(way);
            }
        }
        let mut way = (0..WAYS).max_by(|one, other| scores[*one].total_cmp(&scores[*other])).unwrap_or(0);
        let score = scores[way];
        if best.as_ref().is_none_or(|(most, ..)| score > most + 0.5) {
            let mut ways: Vec<usize> = came
                .as_chunks::<WAYS>()
                .0
                .iter()
                .rev()
                .map(|came| {
                    let next = usize::from(came[way]);
                    std::mem::replace(&mut way, next)
                })
                .collect();
            ways.reverse();
            best = Some((score, speed, ways));
        }
    }
    let (score, speed, ways) = best?;
    if score / count < LEAST || score / count < before + GAIN {
        return None;
    }
    let mut film_starts: Vec<f64> = film.iter().map(|line| line.from).collect();
    film_starts.sort_by(f64::total_cmp);
    let mut fitted = Vec::with_capacity(own.len());
    let mut start = 0;
    while start < ways.len() {
        let chosen = ways[start];
        let mut run_end = start + 1;
        while run_end < ways.len() && ways[run_end] == chosen {
            run_end += 1;
        }
        let offset = (chosen as f64 - half as f64) * STEP;
        // The last bit goes by where lines begin.
        let mut left: Vec<f64> = own[start..run_end]
            .iter()
            .filter_map(|line| {
                let from = line.from * speed + offset;
                let pos = film_starts.partition_point(|&start_time| start_time < from);
                let prev = pos.checked_sub(1).map(|i| film_starts[i] - from);
                let next = film_starts.get(pos).map(|&start_time| start_time - from);
                let nearest = match (prev, next) {
                    (Some(a), Some(b)) => Some(if a.abs() <= b.abs() { a } else { b }),
                    (a, b) => a.or(b),
                };
                nearest.filter(|delta| delta.abs() < 1.0)
            })
            .collect();
        left.sort_by(f64::total_cmp);
        let offset = offset + left.get(left.len() / 2).copied().unwrap_or(0.0);
        fitted.extend(
            own[start..run_end]
                .iter()
                .map(|line| Line { from: line.from * speed + offset, to: line.to * speed + offset }),
        );
        start = run_end;
    }
    Some(fitted)
}

/// Subtitles on this computer.
pub struct Fetched {
    pub path: PathBuf,
    /// Whether they were put in time with the film.
    pub is_timed: bool,
}

impl Backend {
    /// Fetches the subtitles behind a link, in time with a film if that makes them better. mpv never fetches
    /// them itself: it does nothing else until it has them, not even pause.
    pub async fn subtitles(self: Arc<Self>, url: String, film: Film) -> Option<Fetched> {
        if !polar_player::allow::is_web_url(&url) {
            return None;
        }
        // The film tells its own meanwhile.
        let own = async {
            let own = film.lines.get_or_try_init(|| async { film.own_lines(&self.http).await.map(Arc::from) });
            match tokio::time::timeout(PATIENCE, own).await {
                Ok(Ok(own)) => own.clone(),
                Ok(Err(error)) => {
                    tracing::info!("subtitles stay as they are: {error:#}");
                    Arc::default()
                }
                Err(_) => {
                    tracing::info!("subtitles stay as they are, the film took too long to tell its own");
                    Arc::default()
                }
            }
        };
        let (file, own) = tokio::join!(self.subtitle_file(&url), own);
        let kept = async {
            let file = file?;
            let (file, is_timed) = tokio::task::spawn_blocking(move || match in_time(&file, &own) {
                Some(timed) => (timed, true),
                None => (file, false),
            })
            .await?;
            let folder = self.folders.cache.join("subtitles");
            tokio::fs::create_dir_all(&folder).await?;
            let cleanup = folder.clone();
            tokio::task::spawn_blocking(move || forget_old(&cleanup));
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
            let path = folder.join(format!("{now}.{}", ending(&file)));
            tokio::fs::write(&path, file).await?;
            anyhow::Ok(Fetched { path, is_timed })
        };
        kept.await.inspect_err(|error| tracing::warn!("no subtitles came: {error:#}")).ok()
    }

    async fn subtitle_file(&self, url: &str) -> anyhow::Result<Vec<u8>> {
        // The address can hold a key, so no error names it.
        let hide = reqwest::Error::without_url;
        let mut answer = self.http.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(hide)?;
        let length = answer.content_length().and_then(|length| usize::try_from(length).ok()).unwrap_or(0);
        let mut file = Vec::with_capacity(length.min(LARGEST_FILE));
        while let Some(part) = answer.chunk().await.map_err(hide)? {
            file.extend_from_slice(&part);
            anyhow::ensure!(file.len() < LARGEST_FILE, "too large for subtitles");
        }
        Ok(file)
    }
}

/// How a file of subtitles is called, by what is in it.
fn ending(file: &[u8]) -> &'static str {
    let text = file.strip_prefix(b"\xef\xbb\xbf").unwrap_or(file).trim_ascii_start();
    if text.starts_with(b"WEBVTT") {
        "vtt"
    } else if text.starts_with(b"[Script Info]") {
        "ass"
    } else {
        "srt"
    }
}

/// Nothing reads these again once the film is over.
fn forget_old(folder: &std::path::Path) {
    let day = Duration::from_secs(24 * 60 * 60);
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let changed = file.metadata().and_then(|about| about.modified());
        if changed.is_ok_and(|changed| changed.elapsed().is_ok_and(|age| age > day)) {
            std::fs::remove_file(file.path()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A talk of so many lines, the same each time.
    fn talk(count: usize, mut seed: u64) -> Vec<Line> {
        let mut next = move |least: f64, most: f64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            least + (seed >> 40) as f64 / f64::from(1 << 24) * (most - least)
        };
        let mut at = 30.0;
        (0..count)
            .map(|_| {
                at += next(0.2, 9.0);
                let from = at;
                at += next(0.8, 4.5);
                Line { from, to: at }
            })
            .collect()
    }

    /// Another translation of it: some lines are missing, the others begin and end a little beside.
    fn other(film: &[Line], change: impl Fn(f64) -> f64) -> (Vec<Line>, Vec<f64>) {
        let beside = talk(film.len(), 77);
        let kept = film.iter().zip(&beside).enumerate().filter(|(index, _)| index % 7 != 3);
        kept.map(|(_, (line, beside))| {
            let shift = (beside.to - beside.from - 2.6) * 0.08;
            (Line { from: change(line.from) + shift, to: change(line.to) - shift }, line.from)
        })
        .unzip()
    }

    fn worst(fitted: &[Line], right: &[f64]) -> f64 {
        fitted.iter().zip(right).map(|(line, right)| (line.from - right).abs()).fold(0.0, f64::max)
    }

    #[test]
    fn late_fast_and_cut_subtitles_come_back_in_time() {
        let film = talk(300, 5);
        for (name, change) in [
            ("late", (|time| time + 7.3) as fn(f64) -> f64),
            ("early by more than a minute", |time| time - 71.0),
            ("from television", |time| time * 23.976 / 25.0 - 1.2),
            ("without a scene of 12 seconds", |time| if time > 900.0 { time - 10.0 } else { time + 2.0 }),
        ] {
            let (own, right) = other(&film, change);
            let fitted = fit(&own, &film).expect(name);
            let far = fitted.iter().zip(&right).filter(|(line, right)| (line.from - **right).abs() > 0.4).count();
            assert!(far <= 4, "{name}: {far} lines are out of time, the worst by {:.1} s", worst(&fitted, &right));
        }
    }

    #[test]
    fn nothing_is_changed_without_a_reason() {
        let film = talk(300, 5);
        assert_eq!(fit(&other(&film, |time| time).0, &film), None, "it was in time already");
        assert_eq!(fit(&talk(280, 91), &film), None, "it belongs to another film");
        assert_eq!(fit(&film[..FEWEST - 1], &film), None);
    }

    #[test]
    fn lines_are_found_in_what_comes_and_goes() {
        let film = talk(1200, 5);
        // Every ninth line takes the place of the one before it.
        let mut changes = Vec::new();
        for (index, line) in film.iter().enumerate() {
            changes.push(line.from);
            let next = film.get(index + 1).filter(|next| index % 9 == 4 && next.from - line.to < 1.5);
            changes.extend(next.is_none().then_some(line.to));
        }
        let found = guessed(&changes);
        let right = found.iter().filter(|line| film.iter().any(|own| own.from == line.from)).count();
        assert!(
            right * 100 > found.len() * 95 && right * 100 > film.len() * 95,
            "{right} of {} and {}",
            found.len(),
            film.len()
        );
        let (own, right) = other(&film, |time| time * 23.976 / 25.0 - 4.0);
        let fitted = fit(&own, &found).unwrap();
        let far = fitted.iter().zip(&right).filter(|(line, right)| (line.from - **right).abs() > 0.4).count();
        assert!(far * 50 < right.len(), "{far} lines are out of time");
        assert_eq!((guessed(&[]), guessed(&[4.0])), (Vec::new(), Vec::new()));
    }

    #[test]
    fn the_index_of_an_mp4_tells_its_lines() {
        let part =
            |name: &[u8; 4], content: &[u8]| [&(content.len() as u32 + 8).to_be_bytes()[..], name, content].concat();
        let words = |words: &[u32]| words.iter().flat_map(|word| word.to_be_bytes()).collect::<Vec<_>>();
        let track = |kind: &[u8; 4], sizes: &[u32]| {
            let table = [
                part(b"stts", &words(&[0, 2, 1, 1500, 3, 2000])),
                part(b"stsz", &words(&[&[0, 0, sizes.len() as u32], sizes].concat())),
            ];
            let media = [
                part(b"mdhd", &words(&[0, 0, 0, 1000, 7500])),
                part(b"hdlr", &[&words(&[0, 0])[..], kind, &[0; 12]].concat()),
                part(b"minf", &part(b"stbl", &table.concat())),
            ];
            part(b"trak", &part(b"mdia", &media.concat()))
        };
        let index = [part(b"mvhd", &[0; 100]), track(b"vide", &[90; 4]), track(b"sbtl", &[2, 40, 2, 31])].concat();
        assert_eq!(movie_lines(&index), [Line { from: 1.5, to: 3.5 }, Line { from: 5.5, to: 7.5 }]);
        assert_eq!(movie_lines(&index[..index.len() - 9]), []);

        let film = [part(b"ftyp", b"isom0000"), part(b"mdat", &vec![7; 90_000]), part(b"moov", &index)].concat();
        let path = std::env::temp_dir().join(format!("polarity-lines-{}.mp4", std::process::id()));
        std::fs::write(&path, film).unwrap();
        let film = Film::new(path.to_str().unwrap().into(), Vec::new(), true);
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        assert_eq!(runtime.block_on(film.own_lines(&reqwest::Client::new())).unwrap().len(), 2);
        std::fs::remove_file(path).ok();
    }

    /// mpv only gets files from this computer, so a slow or broken server never holds up its orders.
    #[test]
    fn subtitles_come_as_a_file_or_not_at_all() {
        use tokio::io::AsyncWriteExt as _;
        let root = std::env::temp_dir().join(format!("polarity-fetched-{}", std::process::id()));
        let folders = crate::folders::Folders::under(root.clone());
        let backend = Backend::open(folders, polar_app::ArcSecretStore::unavailable()).unwrap();
        let own = backend.clone();
        backend.runtime.block_on(async move {
            let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let link = format!("http://{}", door.local_addr().unwrap());
            tokio::spawn(async move {
                while let Ok((mut socket, _)) = door.accept().await {
                    let mut asked = [0; 1024];
                    let read = socket.read(&mut asked).await.unwrap();
                    let answer: &[u8] = if asked[..read].starts_with(b"GET /good") {
                        b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n\xEF\xBB\xBFWEBVTT\n\n00:01.000 --> 00:02.000\nHello\n"
                    } else {
                        b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    };
                    socket.write_all(answer).await.unwrap();
                }
            });
            // A film that doesn't tell its own lines.
            let film = Film::new(format!("{link}/film.mkv"), Vec::new(), false);
            let fetched = own.clone().subtitles(format!("{link}/good.srt"), film.clone()).await.unwrap();
            assert!(!fetched.is_timed);
            assert_eq!(fetched.path.extension().unwrap(), "vtt");
            assert!(std::fs::read(&fetched.path).unwrap().ends_with(b"Hello\n"));
            assert!(own.clone().subtitles(format!("{link}/busy.srt"), film.clone()).await.is_none());
            assert!(own.subtitles("file:///C:/secret.srt".into(), film).await.is_none());
        });
        drop(backend);
        std::fs::remove_dir_all(root).ok();
        assert_eq!([ending(b"[Script Info]\n"), ending(b"\n1\n00:00:01,000 --> ")], ["ass", "srt"]);
    }

    #[test]
    fn a_file_keeps_all_but_its_times() {
        let file = b"\xEF\xBB\xBF1\r\n00:00:01,500 --> 00:00:03,000 X1:20\r\nCaf\xE9 --> bar\r\n\r\n2\r\n01:00:00,000 --> 01:00:02,250\r\n-Yes.\r\n";
        let own = lines(file);
        assert_eq!(own, [Line { from: 1.5, to: 3.0 }, Line { from: 3600.0, to: 3602.25 }]);
        assert_eq!(with_lines(file, &own), file);
        let later: Vec<_> = own.iter().map(|line| Line { from: line.from - 2.0, to: line.to + 1.0 }).collect();
        let written = with_lines(file, &later);
        assert_eq!(lines(&written), [Line { from: 0.0, to: 4.0 }, Line { from: 3598.0, to: 3603.25 }]);
        assert!(written.windows(12).any(|part| part == b"Caf\xE9 --> bar"));
        let web = b"WEBVTT\n\n00:01.000 --> 00:02.000 align:start\nHi\n";
        assert_eq!(with_lines(web, &lines(web)), b"WEBVTT\n\n00:00:01.000 --> 00:00:02.000 align:start\nHi\n");
    }

    #[test]
    fn songs_and_signs_move_with_what_is_said() {
        let film = talk(60, 5);
        let stamp = |time: f64| {
            let all = (time * 100.0).round() as u64;
            format!("{}:{:02}:{:02}.{:02}", all / 360_000, all / 6000 % 60, all / 100 % 60, all % 100)
        };
        let event = |line: &Line, text: &str| {
            format!("Dialogue: 0,{},{},Default,,0,0,0,,{text}\r\n", stamp(line.from), stamp(line.to))
        };
        let write = |late: f64| {
            let late = |line: &Line| Line { from: line.from + late, to: line.to + late };
            // A sign is written before what is said, though it is seen later.
            let mut file = "[Script Info]\r\nPlayResY: 720\r\n\r\n[Events]\r\n".to_owned();
            file += &event(&late(&film[30]), r"{\pos(10,20)}HARBOUR, OPEN");
            for line in &film {
                file += &event(&late(line), r"Well, {\i1}yes{\i0}");
            }
            file.into_bytes()
        };
        let timed = in_time(&write(7.0), &film).expect("it is late");
        let times = |file: &[u8]| -> Vec<Line> {
            file.split(|byte| *byte == b'\n').filter_map(super::event).map(|(line, ..)| line).collect()
        };
        let (timed_lines, right) = (times(&timed), times(&write(0.0)));
        assert_eq!(timed_lines.len(), right.len());
        for (line, right) in timed_lines.iter().zip(&right) {
            assert!((line.from - right.from).abs() < 0.03 && (line.to - right.to).abs() < 0.03, "{line:?} {right:?}");
        }
        let text = String::from_utf8(timed).unwrap();
        assert!(text.starts_with("[Script Info]\r\nPlayResY: 720\r\n"));
        assert!(text.contains(r",Default,,0,0,0,,{\pos(10,20)}HARBOUR, OPEN"));
        assert_eq!(in_time(&write(0.0), &film), None);
    }

    /// Reads and fits real files: `FILM=film.mkv SUBTITLES=folder cargo test --release real_files -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a film and subtitles"]
    fn real_files() {
        let http = crate::http::builder().build().unwrap();
        let film = Film::new(std::env::var("FILM").unwrap(), Vec::new(), true);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let begun = std::time::Instant::now();
        let film = runtime.block_on(film.own_lines(&http)).unwrap();
        println!("{} lines in the film, read in {:?}", film.len(), begun.elapsed());
        for file in std::fs::read_dir(std::env::var("SUBTITLES").unwrap()).unwrap().flatten() {
            let own = lines(&std::fs::read(file.path()).unwrap());
            for (name, change) in [
                ("as it is", (|time| time) as fn(f64) -> f64),
                ("9.4 s early", |time| time - 9.4),
                ("from television", |time| time * 23.976 / 25.0 + 3.0),
                ("without 12 s", |time| if time > 300.0 { time - 10.0 } else { time + 2.0 }),
                ("backwards", |time| 740.0 - time),
            ] {
                let begun = std::time::Instant::now();
                let mut changed: Vec<_> = own
                    .iter()
                    .map(|line| {
                        let (one, other) = (change(line.from), change(line.to));
                        Line { from: one.min(other), to: one.max(other) }
                    })
                    .collect();
                changed.sort_by(|one, other| one.from.total_cmp(&other.from));
                let fitted = fit(&changed, &film);
                let result = fitted.map(|fitted| {
                    let mut far: Vec<_> =
                        fitted.iter().zip(&own).map(|(line, own)| (line.from - own.from).abs()).collect();
                    far.sort_by(f64::total_cmp);
                    format!("{:.2} s beside in the middle, {:.2} at worst", far[far.len() / 2], far[far.len() - 1])
                });
                println!(
                    "{:?} {} lines, {name}: {} ({:?})",
                    file.file_name(),
                    own.len(),
                    result.unwrap_or("left as it is".into()),
                    begun.elapsed()
                );
            }
        }
    }
}
