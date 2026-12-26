//! The sound of a film on a TV. Many TVs are silent if they don't know a kind of sound, and nobody can tell them to
//! take another one of the film. They begin with the first one, or the one the film says is meant. So what the TV
//! fetches is told to begin with another sound, in as many bytes as before, which moves nothing in the film.

use crate::http;
use crate::player::{Track, TrackKind, format_name};
use bytes::Bytes;
use polar_torrent::serve::{Files, OpenFuture, Opened};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, HeaderMap, RANGE};
use std::io::{self, SeekFrom};
use std::ops::Range;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::Duration;
use tokio::io::{
    AsyncRead, AsyncReadExt as _, AsyncSeek, AsyncSeekExt as _, AsyncWriteExt as _, DuplexStream, ReadBuf,
};
use tokio::task::JoinHandle;

/// Nothing at the start of a film that is read at once is larger, unless it is broken.
const MOST: u64 = 64 * 1024 * 1024;
const PIECE: usize = 64 * 1024;
/// How often a connection that breaks is made again, if nothing comes in between.
const TRIES: u32 = 4;

/// Which sound of a film a TV is to play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Whichever it takes by itself.
    Any,
    /// The one with this number in the film. Without that there may be `silence`.
    Only { number: i64, silence: bool },
}

impl Sound {
    /// The one that is on, or the best in its language that a TV can play. If there is none, it tells what kind of
    /// sound it is instead.
    pub fn of(tracks: &[Track]) -> Result<Self, String> {
        let all: Vec<_> = tracks.iter().filter(|track| track.kind == TrackKind::Sound && !track.is_added).collect();
        let first = all.iter().find(|track| track.is_default).or(all.first());
        let Some(on) = all.iter().find(|track| track.is_on).or(first) else { return Ok(Self::Any) };
        let kind = || format_name(on.codec.as_deref().unwrap_or_default());
        let silence = !is_known(on);
        let wanted = if silence {
            let others = all.iter().filter(|track| is_known(track) && track.language == on.language && !track.is_aside);
            // Of two that are as good the first one is meant.
            others.rev().max_by_key(|track| track.channels).ok_or_else(kind)?
        } else {
            on
        };
        // TVs take the first one, or the one the film says.
        if all[0] == *wanted && first == Some(wanted) {
            return Ok(Self::Any);
        }
        match wanted.number {
            Some(number) => Ok(Self::Only { number, silence }),
            None if silence => Err(kind()),
            None => Ok(Self::Any),
        }
    }
}

/// Whether TVs can play it. Hardly any takes the sound of discs from an app, though some do from a cable.
fn is_known(track: &Track) -> bool {
    !matches!(track.codec.as_deref(), Some("dts" | "truehd" | "mlp"))
}

/// Where a film is.
#[derive(Clone)]
pub enum Place {
    File(PathBuf),
    Web { http: reqwest::Client, url: String, headers: HeaderMap },
}

impl Place {
    pub fn web(url: &str, headers: &[(String, String)]) -> io::Result<Self> {
        let http = http::builder().no_gzip().timeout(super::LENT).read_timeout(super::SILENT).build();
        let headers = headers.iter().filter_map(|(name, value)| Some((name.parse().ok()?, value.parse().ok()?)));
        Ok(Self::Web { http: http.map_err(io::Error::other)?, url: url.to_owned(), headers: headers.collect() })
    }

    async fn len(&self) -> io::Result<u64> {
        match self {
            Self::File(path) => Ok(tokio::fs::metadata(path).await?.len()),
            Self::Web { http, url, headers } => {
                let asked = http.get(url).headers(headers.clone()).header(RANGE, "bytes=0-0");
                let answer = asked.send().await.map_err(lost)?;
                let range = answer.headers().get(CONTENT_RANGE).and_then(|range| range.to_str().ok());
                let len = range.and_then(|range| range.rsplit_once('/')?.1.parse().ok());
                len.ok_or_else(|| io::Error::other("it gives no part of the film"))
            }
        }
    }

    async fn open(&self, len: u64) -> io::Result<Box<dyn Reads>> {
        Ok(match self {
            Self::File(path) => Box::new(tokio::fs::File::open(path).await?),
            Self::Web { .. } => Box::new(Web { place: self.clone(), at: 0, len, coming: None }),
        })
    }
}

/// An address may hold a key, which belongs in no log.
fn lost(error: reqwest::Error) -> io::Error {
    io::Error::other(error.without_url())
}

trait Reads: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> Reads for T {}

/// A film that begins with one of its sounds.
pub struct Led {
    place: Place,
    len: u64,
    marks: Arc<[Mark]>,
    pub content_type: &'static str,
}

/// What is in a film from some byte on instead.
type Mark = (u64, Vec<u8>);

impl Led {
    /// `None` if this is no film whose sounds can be told apart, or none of them has this number.
    pub async fn new(place: Place, number: i64) -> io::Result<Option<Self>> {
        let len = place.len().await?;
        let mut film = Window { from: place.open(len).await?, at: 0, bytes: Vec::new() };
        let number = number as u64;
        let (marks, content_type) = match film.get(0, 8).await? {
            [0x1a, 0x45, 0xdf, 0xa3, ..] => (matroska(&mut film, number).await?, "video/x-matroska"),
            [_, _, _, _, b'f', b't', b'y', b'p'] => (mp4(&mut film, len, number).await?, "video/mp4"),
            _ => (None, ""),
        };
        Ok(marks.map(|marks| Self { place, len, marks: marks.into(), content_type }))
    }
}

impl Files for Led {
    fn open(&self, _: u64) -> OpenFuture {
        let (place, len, marks) = (self.place.clone(), self.len, self.marks.clone());
        Box::pin(async move {
            let from = place.open(len).await.inspect_err(|error| tracing::info!("no film for the TV: {error}")).ok()?;
            Some(Opened { body: Box::new(Marked { from, at: 0, marks }), len, cancel: None })
        })
    }

    fn len(&self, _: u64) -> Option<u64> {
        Some(self.len)
    }
}

/// A film with some bytes that are others.
struct Marked {
    from: Box<dyn Reads>,
    at: u64,
    marks: Arc<[Mark]>,
}

impl AsyncRead for Marked {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.from).poll_read(cx, buf))?;
        let new = &mut buf.filled_mut()[before..];
        let ends = self.at + new.len() as u64;
        for (starts, bytes) in self.marks.iter() {
            let (from, to) = (self.at.max(*starts), ends.min(starts + bytes.len() as u64));
            if from < to {
                let own = &bytes[(from - starts) as usize..(to - starts) as usize];
                new[(from - self.at) as usize..(to - self.at) as usize].copy_from_slice(own);
            }
        }
        self.at = ends;
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for Marked {
    fn start_seek(mut self: Pin<&mut Self>, to: SeekFrom) -> io::Result<()> {
        Pin::new(&mut self.from).start_seek(to)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<u64>> {
        self.at = ready!(Pin::new(&mut self.from).poll_complete(cx))?;
        Poll::Ready(Ok(self.at))
    }
}

/// A film at an address, which is asked for again from wherever it is read.
struct Web {
    place: Place,
    at: u64,
    len: u64,
    coming: Option<Coming>,
}

struct Coming(DuplexStream, JoinHandle<()>);

impl Drop for Coming {
    fn drop(&mut self) {
        self.1.abort();
    }
}

impl AsyncRead for Web {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.at >= self.len || buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let (at, len) = (self.at, self.len);
        if self.coming.is_none() {
            let (give, take) = tokio::io::duplex(super::PIECE);
            self.coming = Some(Coming(take, tokio::spawn(fetch(self.place.clone(), at, len, give))));
        }
        let Some(Coming(take, _)) = &mut self.coming else { unreachable!("it was just asked for") };
        let before = buf.filled().len();
        ready!(Pin::new(take).poll_read(cx, buf))?;
        let more = buf.filled().len() - before;
        if more == 0 {
            return Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into()));
        }
        self.at += more as u64;
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for Web {
    fn start_seek(mut self: Pin<&mut Self>, to: SeekFrom) -> io::Result<()> {
        let to = match to {
            SeekFrom::Start(to) => Some(to),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
        };
        let to = to.ok_or(io::ErrorKind::InvalidInput)?;
        if to != self.at {
            (self.at, self.coming) = (to, None);
        }
        Ok(())
    }

    fn poll_complete(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<u64>> {
        Poll::Ready(Ok(self.at))
    }
}

/// Gives what comes from an address, from one byte to the end, and goes on where it was if the connection breaks.
async fn fetch(place: Place, mut at: u64, len: u64, mut give: DuplexStream) {
    let Place::Web { http, url, headers } = place else { return };
    let mut tries = 0;
    while at < len && tries < TRIES {
        if tries > 0 {
            tokio::time::sleep(Duration::from_millis(250) * tries).await;
        }
        tries += 1;
        let asked = http.get(&url).headers(headers.clone()).header(RANGE, format!("bytes={at}-"));
        let mut answer = match asked.send().await {
            Ok(answer) if answer.status() == StatusCode::PARTIAL_CONTENT => answer,
            Ok(answer) => {
                tracing::info!("no more of the film for the TV: {}", answer.status());
                continue;
            }
            Err(error) => {
                tracing::info!("no more of the film for the TV: {}", lost(error));
                continue;
            }
        };
        while let Ok(Some(piece)) = answer.chunk().await {
            let piece: Bytes = piece;
            if give.write_all(&piece).await.is_err() {
                return;
            }
            at += piece.len() as u64;
            tries = 0;
        }
    }
}

/// A part of a film, so that it is not asked for every few bytes.
struct Window {
    from: Box<dyn Reads>,
    at: u64,
    bytes: Vec<u8>,
}

impl Window {
    /// So many bytes from there, or fewer where the film ends.
    async fn get(&mut self, at: u64, count: usize) -> io::Result<&[u8]> {
        if at < self.at || at + count as u64 > self.at + self.bytes.len() as u64 {
            self.from.seek(SeekFrom::Start(at)).await?;
            (self.at, self.bytes) = (at, Vec::new());
            let most = count.max(PIECE) as u64;
            (&mut self.from).take(most).read_to_end(&mut self.bytes).await?;
        }
        let own = &self.bytes[(at - self.at) as usize..];
        Ok(&own[..count.min(own.len())])
    }

    /// All of a part, if it is there and no larger than such a part should be.
    async fn whole(&mut self, at: u64, size: u64) -> io::Result<Option<&[u8]>> {
        if size > MOST {
            return Ok(None);
        }
        let bytes = self.get(at, size as usize).await?;
        Ok((bytes.len() as u64 == size).then_some(bytes))
    }
}

const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1f43_b675;
const TRACKS: u32 = 0x1654_ae6b;
const TRACK: u32 = 0xae;
const TRACK_NUMBER: u32 = 0xd7;
const TRACK_TYPE: u32 = 0x83;
const TRACK_ID: u32 = 0x73c5;
const IS_MEANT: u32 = 0x88;
const CHECKSUM: u32 = 0xbf;
const EMPTY: u8 = 0xec;
const SOUND: &[u8] = &[2];
/// All of an element that says a track is not the one that is meant. A track without it is.
const NOT_MEANT: [u8; 3] = [0x88, 0x81, 0];

/// What an element of a Matroska film is, how long, and after how many bytes that begins. It may not know how long.
fn element(bytes: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let first = *bytes.first()?;
    let id = first.leading_zeros() as usize + 1;
    let kind = bytes.get(..id).filter(|_| id <= 4)?.iter().fold(0, |all, byte| all << 8 | u32::from(*byte));
    let first = *bytes.get(id)?;
    let size = first.leading_zeros() as usize + 1;
    let rest = bytes.get(id + 1..id + size).filter(|_| size <= 8)?;
    let most = (1u64 << (7 * size)) - 1;
    let long = rest.iter().fold(u64::from(first), |all, byte| all << 8 | u64::from(*byte)) & most;
    Some((kind, (long != most).then_some(long), id + size))
}

/// The elements in another one: what each is, where what is in it begins and ends.
fn elements(bytes: &[u8]) -> impl Iterator<Item = (u32, Range<usize>)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (kind, size, start) = element(bytes.get(at..)?)?;
        let begins = at + start;
        at = begins.checked_add(usize::try_from(size?).ok()?).filter(|ends| *ends <= bytes.len())?;
        Some((kind, begins..at))
    })
}

async fn matroska(film: &mut Window, keep: u64) -> io::Result<Option<Vec<Mark>>> {
    let mut at = 0;
    loop {
        let Some((kind, size, start)) = element(film.get(at, 12).await?) else { return Ok(None) };
        let body = at + start as u64;
        at = match (kind, size) {
            (SEGMENT, _) => body,
            (TRACKS, Some(size)) => {
                return Ok(film.whole(body, size).await?.and_then(|bytes| Some(vec![(body, led(bytes, keep)?)])));
            }
            (CLUSTER, _) | (_, None) => return Ok(None),
            (_, Some(size)) => match body.checked_add(size) {
                Some(next) => next,
                None => return Ok(None),
            },
        };
    }
}

/// The list of tracks with one of the sounds before the others. All of them stay, as what belongs to them later on is
/// a mistake without them, and many then skip the picture along with it.
fn led(tracks: &[u8], keep: u64) -> Option<Vec<u8>> {
    let mut parts = Vec::new();
    let (mut first, mut own, mut at) = (None, None, 0);
    for (kind, inside) in elements(tracks) {
        let mut part = tracks[at..inside.end].to_vec();
        let body = &tracks[inside.clone()];
        let find = |wanted| elements(body).find(|(kind, _)| *kind == wanted).map(|(_, inside)| &body[inside]);
        if kind == CHECKSUM {
            // It would not be right any more.
            part[0] = EMPTY;
        } else if kind == TRACK && find(TRACK_TYPE) == Some(SOUND) {
            let number = find(TRACK_NUMBER)?.iter().fold(0, |all, byte| all << 8 | u64::from(*byte));
            first = first.or(Some(parts.len()));
            own = own.or((number == keep).then_some(parts.len()));
            mean(&mut part[inside.start - at..], number == keep);
        }
        parts.push(part);
        at = inside.end;
    }
    parts[first?..=own?].rotate_right(1);
    let led = parts.concat();
    (led.len() == tracks.len()).then_some(led)
}

/// Has a track say whether it is the one that is meant.
fn mean(track: &mut [u8], is_meant: bool) {
    let find = |wanted| elements(track).find(|(kind, inside)| *kind == wanted && !inside.is_empty());
    if let Some((_, said)) = find(IS_MEANT) {
        track[said.end - 1] = u8::from(is_meant);
    } else if let Some((_, id)) = find(TRACK_ID).filter(|(_, id)| !is_meant && id.len() > NOT_MEANT.len()) {
        // There is room for it if the number nobody sees is shorter.
        let (starts, short) = (id.start - 3, id.len() - NOT_MEANT.len());
        if track[starts..id.start] == [0x73, 0xc5, 0x80 | id.len() as u8] {
            track[starts..id.start].copy_from_slice(&NOT_MEANT);
            track[id.start..id.start + 3].copy_from_slice(&[0x73, 0xc5, 0x80 | short as u8]);
        }
    }
}

/// What a box of an MP4 film is, how long with its head, and how long that is. `rest` is what is left of the film.
fn head(bytes: &[u8], rest: u64) -> Option<([u8; 4], u64, usize)> {
    let short = u32::from_be_bytes(*bytes.first_chunk()?);
    let kind = *bytes.get(4..)?.first_chunk()?;
    let (size, head) = match short {
        0 => (rest, 8),
        1 => (u64::from_be_bytes(*bytes.get(8..)?.first_chunk()?), 16),
        _ => (u64::from(short), 8),
    };
    (size >= head as u64).then_some((kind, size, head))
}

fn boxes(bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], usize, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = bytes.get(at..)?;
        let (kind, size, head) = head(rest, rest.len() as u64)?;
        let begins = at;
        let body = rest.get(head..usize::try_from(size).ok()?)?;
        at += head + body.len();
        Some((kind, begins, body))
    })
}

async fn mp4(film: &mut Window, len: u64, keep: u64) -> io::Result<Option<Vec<Mark>>> {
    let mut at = 0;
    while at < len {
        let Some((kind, size, head)) = head(film.get(at, 16).await?, len - at) else { return Ok(None) };
        let body = at + head as u64;
        if &kind == b"moov" {
            let bytes = film.whole(body, size - head as u64).await?;
            return Ok(bytes.and_then(|bytes| others_in_mp4(bytes, body, keep)));
        }
        let Some(next) = at.checked_add(size) else { return Ok(None) };
        at = next;
    }
    Ok(None)
}

fn others_in_mp4(moov: &[u8], starts: u64, keep: u64) -> Option<Vec<Mark>> {
    let inside = |bytes, wanted: &[u8; 4]| boxes(bytes).find(|(kind, ..)| kind == wanted).map(|(.., body)| body);
    let mut is_there = false;
    let mut marks = Vec::new();
    for (_, at, track) in boxes(moov).filter(|(kind, ..)| kind == b"trak") {
        let about = inside(track, b"tkhd")?;
        // Newer ones have longer times before it.
        let number = about.get(if *about.first()? == 1 { 20.. } else { 12.. })?.first_chunk()?;
        let is_kept = u64::from(u32::from_be_bytes(*number)) == keep;
        let is_sound = inside(track, b"mdia").and_then(|media| inside(media, b"hdlr"))?.get(8..12)? == b"soun";
        is_there |= is_sound && is_kept;
        if is_sound && !is_kept {
            // Here what belongs to it stands in the track itself, so nothing misses it.
            marks.push((starts + at as u64 + 4, b"free".to_vec()));
        }
    }
    is_there.then_some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(id: i64, language: &str, codec: &str) -> Track {
        Track {
            id,
            kind: TrackKind::Sound,
            language: Some(language.into()),
            name: language.into(),
            about: None,
            is_on: id == 1,
            is_second: false,
            channels: Some(6),
            is_added: false,
            is_forced: false,
            tells_sounds: false,
            number: Some(id + 1),
            codec: Some(codec.into()),
            is_default: id == 1,
            is_aside: false,
        }
    }

    #[test]
    fn a_tv_gets_a_sound_it_knows() {
        let only = |number, silence| Ok(Sound::Only { number, silence });
        assert_eq!(Sound::of(&[]), Ok(Sound::Any));
        assert_eq!(Sound::of(&[sound(1, "en", "eac3"), sound(2, "nl", "aac")]), Ok(Sound::Any));
        assert_eq!(Sound::of(&[sound(1, "en", "dts")]), Err("DTS".into()));
        assert_eq!(Sound::of(&[sound(1, "en", "truehd"), sound(2, "en", "ac3")]), only(3, true));

        let stereo = Track { channels: Some(2), ..sound(2, "en", "aac") };
        assert_eq!(
            Sound::of(&[sound(1, "en", "dts"), stereo, sound(3, "en", "ac3"), sound(4, "en", "ac3")]),
            only(4, true)
        );
    }

    #[test]
    fn a_tv_gets_no_other_language_and_no_commentary() {
        let commentary = Track { is_aside: true, ..sound(2, "en", "ac3") };
        assert_eq!(Sound::of(&[sound(1, "en", "dts"), commentary, sound(3, "de", "ac3")]), Err("DTS".into()));
    }

    #[test]
    fn a_tv_gets_the_sound_that_was_chosen() {
        let first = Track { is_on: false, ..sound(1, "en", "dts") };
        let chosen = Track { is_on: true, ..sound(2, "nl", "ac3") };
        assert_eq!(Sound::of(&[first, chosen]), Ok(Sound::Only { number: 3, silence: false }));
    }

    fn part(id: &[u8], body: &[u8]) -> Vec<u8> {
        [id, &[0x40 | (body.len() >> 8) as u8, body.len() as u8], body].concat()
    }

    fn track(number: u8, kind: u8, more: &[u8]) -> Vec<u8> {
        part(&[0xae], &[&[0xd7, 0x81, number, 0x83, 0x81, kind], more, b"\x86\x85A_DTS"].concat())
    }

    fn sounds(all: [(u8, &[u8]); 3]) -> Vec<u8> {
        all.map(|(number, more)| track(number, 2, more)).concat()
    }

    const ID: &[u8] = &[0x73, 0xc5, 0x85, 1, 2, 3, 4, 5];
    const ID_NOT_MEANT: &[u8] = &[0x88, 0x81, 0, 0x73, 0xc5, 0x82, 4, 5];

    fn mkv() -> Vec<u8> {
        let sounds = sounds([(2, ID), (3, &[0x88, 0x81, 1]), (4, &[0x88, 0x81, 0])]);
        let tracks = [part(&[0xbf], &[1, 2, 3, 4]), track(1, 1, ID), sounds, track(5, 17, ID)].concat();
        let segment = [part(&[0xec], &[0; 300]), part(&[0x16, 0x54, 0xae, 0x6b], &tracks), vec![9; 5000]].concat();
        let unknown = [0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
        [part(&[0x1a, 0x45, 0xdf, 0xa3], b"matroska"), unknown.to_vec(), segment].concat()
    }

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes(), &kind[..], body].concat()
    }

    fn mp4() -> Vec<u8> {
        let trak = |number: u8, kind: &[u8; 4]| {
            let about = atom(b"tkhd", &[&[0; 15][..], &[number], &[0; 60]].concat());
            let media = atom(b"mdia", &atom(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat()));
            atom(b"trak", &[about, media].concat())
        };
        let moov = [atom(b"mvhd", &[0; 100]), trak(1, b"vide"), trak(2, b"soun"), trak(3, b"soun")].concat();
        [atom(b"ftyp", b"isom"), atom(b"mdat", &[7; 200_000]), atom(b"moov", &moov)].concat()
    }

    /// What a TV sees of a film, all at once and from the middle on.
    async fn seen(film: &[u8], number: i64) -> Option<Vec<u8>> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("polarity-sound-{}-{count}", std::process::id()));
        tokio::fs::write(&path, film).await.unwrap();
        let led = Led::new(Place::File(path.clone()), number).await.unwrap();
        if led.is_none() {
            tokio::fs::remove_file(&path).await.unwrap();
        }
        let led = led?;
        let mut body = led.open(0).await.unwrap().body;
        let mut all = Vec::new();
        body.read_to_end(&mut all).await.unwrap();
        for from in [film.len() / 3, film.len() - 100] {
            body.seek(SeekFrom::Start(from as u64)).await.unwrap();
            let mut rest = Vec::new();
            body.read_to_end(&mut rest).await.unwrap();
            assert_eq!(rest, all[from..]);
        }
        drop(body);
        tokio::fs::remove_file(path).await.unwrap();
        Some(all)
    }

    #[tokio::test]
    async fn one_sound_is_before_the_others_in_matroska() {
        let film = mkv();
        let shown = seen(&film, 4).await.unwrap();
        assert_eq!(shown.len(), film.len());
        let expected = sounds([(4, &[0x88, 0x81, 1]), (2, ID_NOT_MEANT), (3, &[0x88, 0x81, 0])]);
        let starts = film.windows(4).position(|bytes| bytes == [0xae, 0x40, 21, 0xd7]).unwrap() + track(1, 1, ID).len();
        let sum = film.windows(3).position(|bytes| bytes == [0xbf, 0x40, 4]).unwrap();
        let mut wanted = film.clone();
        wanted[sum] = EMPTY;
        wanted[starts..starts + expected.len()].copy_from_slice(&expected);
        assert!(shown == wanted);
        assert_eq!(seen(&film, 1).await, None, "that is the picture");
        assert_eq!(seen(&film, 9).await, None);
        assert_eq!(seen(&film[..340], 3).await, None, "it ends before that");
    }

    #[tokio::test]
    async fn the_others_are_empty_room_in_mp4() {
        let film = mp4();
        let shown = seen(&film, 2).await.unwrap();
        assert_eq!(shown.len(), film.len());
        assert_eq!(shown.windows(4).filter(|kind| kind == b"trak").count(), 2);
        assert_eq!(shown.windows(4).filter(|kind| kind == b"free").count(), 1);
        assert_eq!(seen(&film, 1).await, None);
        assert_eq!(seen(b"no film at all", 2).await, None);
    }

    /// Gives parts of a film, and hangs up after some of each.
    async fn stand_in(film: Vec<u8>, most: usize) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/film", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut line, _)) = listener.accept().await {
                let film = film.clone();
                tokio::spawn(async move {
                    let mut asked = Vec::new();
                    while !asked.ends_with(b"\r\n\r\n") {
                        asked.push(line.read_u8().await.unwrap());
                    }
                    let asked = String::from_utf8(asked).unwrap().to_lowercase();
                    assert!(asked.contains("x-key: 1"));
                    let range = asked.split("bytes=").nth(1).unwrap().lines().next().unwrap();
                    let (from, to) = range.split_once('-').unwrap();
                    let from: usize = from.parse().unwrap();
                    let to = to.parse().unwrap_or(film.len() - 1);
                    let (long, all) = (to + 1 - from, film.len());
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {long}\r\nContent-Range: bytes {from}-{to}/{all}\r\nConnection: close\r\n\r\n"
                    );
                    line.write_all(head.as_bytes()).await.unwrap();
                    line.write_all(&film[from..from + long.min(most)]).await.ok();
                });
            }
        });
        url
    }

    #[tokio::test]
    async fn a_film_from_an_address_goes_on_when_the_line_breaks() {
        let film = mp4();
        let place = Place::web(&stand_in(film.clone(), 90_000).await, &[("X-Key".into(), "1".into())]).unwrap();
        let led = Led::new(place, 3).await.unwrap().unwrap();
        let mut body = led.open(0).await.unwrap().body;
        let mut all = Vec::new();
        body.read_to_end(&mut all).await.unwrap();
        assert_eq!(all, seen(&film, 3).await.unwrap());
    }
}
