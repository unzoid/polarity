//! Where a title can be played from, as the user's add-ons tell it.

use crate::backend::Backend;
use crate::languages;
use crate::say;
use crate::timing::Film;
use crate::title::Kind;
use crate::torrents::free_room;
use crate::words::t;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use futures::channel::oneshot;
use polar_addon::RankedStream;
pub use polar_addon::Stream;
use polar_addon::episode::WantedEpisode;
use polar_app::core::{StreamsResult, collect_streams, fallback_absolute_episode};
use polar_app::playback::{DeviceProfile, MatchContext, ScoreReason, ScoredSource, score_sources};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What is good about a file, in the order it is told.
pub const FEATURES: [&str; 17] = [
    "Dolby Vision",
    "HDR10+",
    "HDR",
    "HEVC",
    "AV1",
    "H.264",
    "10-bit",
    "Remux",
    "BluRay",
    "WEB",
    "Atmos",
    "TrueHD",
    "DTS:X",
    "DTS-HD",
    "7.1",
    "5.1",
    "IMAX",
];

/// One file or link, with what its name tells about it.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub stream: Stream,
    pub addon: String,
    /// Lines of the picture, such as 2160.
    pub lines: Option<u16>,
    /// Those of [`FEATURES`] it has.
    pub features: Vec<&'static str>,
    pub bytes: Option<u64>,
    /// How many share it, if the add-on writes that. It is only shown, nothing is sorted by it.
    pub seeders: Option<u32>,
    /// Who made the file.
    pub group: Option<String>,
    /// Codes of what is spoken, as far as that is told.
    pub languages: Vec<&'static str>,
    /// The same for what is written.
    pub subtitles: Vec<&'static str>,
    /// Why it stands where it does, in a few words each.
    pub reasons: Vec<String>,
    /// All that speaks for it and against it, as the core says it.
    pub points: Vec<(String, f64)>,
    /// The id its add-on was asked for.
    pub asked_by: Option<String>,
    /// The episode its name tells.
    pub says: Option<String>,
    /// The name of the file, or what the add-on writes about it.
    pub name: String,
    /// It says to be another episode than the one asked for.
    pub is_other_episode: bool,
    /// Filmed in a cinema.
    pub is_filmed: bool,
    /// A torrent that is larger than what is free on the disk. All of it stays there while it plays.
    pub is_too_large: bool,
    /// It is on this computer. No add-on can say so, the user opened or downloaded it.
    pub file: Option<PathBuf>,
}

impl Source {
    /// The source something was played from before.
    pub fn remembered(stream: Stream) -> Option<Self> {
        let ranked = polar_addon::rank::rank_streams([(String::new(), stream)]).into_iter().next()?;
        Some(Self::from(ranked)).filter(Self::is_playable)
    }

    /// How sure it is that `stream` was this one: the same link or file, or the same release of another episode.
    fn likeness(&self, stream: &Stream) -> u8 {
        let own = &self.stream;
        let hint = |stream: &Stream, name: &str| {
            let hint = stream.behavior_hints.as_ref()?.get(name)?.as_str()?.trim().to_owned();
            Some(hint).filter(|hint| !hint.is_empty())
        };
        let is_same = |name: &str| hint(own, name).is_some_and(|hinted| hint(stream, name) == Some(hinted));
        if own.info_hash.is_some() && (&own.info_hash, own.file_idx) == (&stream.info_hash, stream.file_idx)
            || own.url.is_some() && own.url == stream.url
        {
            3
        } else if is_same("filename") {
            // Links are often made anew for each question.
            2
        } else {
            u8::from(is_same("bingeGroup"))
        }
    }

    pub fn is_torrent(&self) -> bool {
        self.stream.info_hash.is_some()
    }

    /// Whether the same people made it as large as the other one.
    fn is_of_group(&self, other: &Self) -> bool {
        self.group.is_some() && self.group == other.group && self.lines == other.lines
    }

    /// Whether this app can play it. The rest leads to other apps and sites.
    pub fn is_playable(&self) -> bool {
        self.file.is_some() || is_playable_stream(&self.stream)
    }

    /// Whether it may be played without being chosen.
    pub fn is_safe(&self) -> bool {
        self.is_playable() && !self.is_other_episode && !self.is_filmed && !self.is_too_large
    }

    pub fn size(&self) -> Option<String> {
        self.bytes.map(told_size)
    }
}

pub(crate) fn told_size(bytes: u64) -> String {
    match bytes as f64 / 1e9 {
        gigabytes if gigabytes >= 1.0 => format!("{gigabytes:.1} GB"),
        gigabytes => format!("{:.0} MB", gigabytes * 1e3),
    }
}

/// What is known once some of the add-ons have answered. The best source comes first.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub sources: Vec<Source>,
    /// Add-ons that have not answered yet.
    pub waiting: Vec<String>,
    pub failed: Vec<String>,
    /// How many the settings leave out.
    pub hidden: u32,
    /// How many add-ons were asked at all.
    pub asked: usize,
    pub is_done: bool,
}

/// Which of `sources` something was played from before.
pub fn used(sources: &[Source], stream: &Stream) -> Option<usize> {
    let alike = sources.iter().map(|source| if source.file.is_some() { 0 } else { source.likeness(stream) });
    // The first of those that are as likely, as it is the best one.
    let (index, likeness) = alike.enumerate().max_by_key(|(index, likeness)| (*likeness, std::cmp::Reverse(*index)))?;
    (likeness > 0).then_some(index)
}

/// What another episode is played from after `last`: the same release, as soon as it is there, and once all are, one
/// that is much like it. Without `keeps` it is the best one.
pub fn following<'a>(last: &Source, all: &'a [Source], is_done: bool, keeps: bool) -> Option<&'a Source> {
    let mut safe = all.iter().filter(|source| source.is_safe());
    if !keeps {
        return safe.next().filter(|_| is_done);
    }
    let marked = |source: &&Source| source.addon == last.addon && source.likeness(&last.stream) > 0;
    let same_group = |source: &&Source| source.is_of_group(last) && source.is_torrent() == last.is_torrent();
    let same = |source: &&Source| source.addon == last.addon && source.lines == last.lines;
    let found = safe.clone().find(marked);
    if found.is_some() || !is_done {
        return found;
    }
    safe.clone().find(same_group).or_else(|| safe.clone().find(same)).or_else(|| safe.next())
}

/// The first of `answers` with something that follows `last`, and all that is known by then.
pub async fn first_following(
    last: &Source,
    keeps: bool,
    answers: &mut UnboundedReceiver<Found>,
) -> Option<(Source, Found)> {
    while let Some(found) = answers.next().await {
        if let Some(source) = following(last, &found.sources, found.is_done, keeps) {
            return Some((source.clone(), found));
        }
    }
    None
}

/// What another episode will be played from, known before anybody waits for it.
#[derive(Clone)]
pub struct Following {
    pub source: Source,
    /// A link that was checked, and when. A torrent is only opened when it is played.
    checked: Option<(Film, Instant)>,
}

impl From<Source> for Following {
    /// What is on this computer needs no look.
    fn from(source: Source) -> Self {
        let file = source.file.as_ref().filter(|file| file.is_file()).and_then(|file| file.to_str());
        let checked = file.map(|file| (Film::new(file.to_owned(), Vec::new(), true), Instant::now()));
        Self { source, checked }
    }
}

impl Following {
    /// A link lasts for some time only.
    const LASTS: Duration = Duration::from_secs(5 * 60);

    /// What can be played without another look at it.
    pub fn film(&self) -> Option<&Film> {
        self.checked.as_ref().filter(|(_, at)| at.elapsed() < Self::LASTS).map(|(film, _)| film)
    }

    /// Whether it was a link that has to be looked at again.
    pub fn is_old(&self) -> bool {
        self.checked.is_some() && self.film().is_none()
    }
}

/// The first of `answers` that can follow `last`. Links have to pass a `check`, and so many `others` take the place of
/// one that doesn't. Nothing is done with a torrent before it plays.
async fn choose_following<Checked: Future<Output = Result<Film, String>>>(
    last: &Source,
    keeps: bool,
    others: usize,
    answers: &mut UnboundedReceiver<Found>,
    mut check: impl FnMut(&Source) -> Checked,
) -> Option<Following> {
    let (mut source, mut found) = first_following(last, keeps, answers).await?;
    let mut failed = Vec::new();
    loop {
        if source.is_torrent() || source.file.is_some() {
            return Some(source.into());
        }
        let error = match check(&source).await {
            Ok(film) => return Some(Following { source, checked: Some((film, Instant::now())) }),
            Err(error) => error,
        };
        tracing::info!("a source of the next episode does not open: {error}");
        if others == 0 {
            // Whoever plays it is told why.
            return Some(Following { source, checked: None });
        }
        if failed.len() == others {
            return None;
        }
        failed.push(source.stream.clone());
        while !found.is_done {
            found = answers.next().await?;
        }
        source = instead(&source, &failed, &found.sources)?.clone();
    }
}

/// What is played instead of `last`, which failed as others of the `failed` ones did. A link never becomes a torrent,
/// as others see who gets that.
pub fn instead<'a>(last: &Source, failed: &[Stream], all: &'a [Source]) -> Option<&'a Source> {
    let failed_before = |source: &Source| failed.iter().any(|stream| source.likeness(stream) >= 2);
    let left = all
        .iter()
        .filter(|source| source.is_safe() && !failed_before(source) && (last.is_torrent() || !source.is_torrent()));
    left.min_by_key(|source| (!source.is_of_group(last), source.lines != last.lines))
}

/// The first line that is not only what the badges say already.
fn name_of(stream: &Stream) -> String {
    let hinted = stream.behavior_hints.as_ref().and_then(|hints| hints.get("filename")?.as_str());
    let written = [&stream.title, &stream.description, &stream.name];
    let lines = written.into_iter().flatten().flat_map(|text| text.lines()).map(str::trim);
    hinted.map(str::trim).into_iter().chain(lines).find(|line| !line.is_empty()).unwrap_or_default().to_owned()
}

/// The number at the start of `text`, such as `1,204` or `1.2k`.
fn count_at(text: &str) -> Option<u32> {
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '\u{fe0f}'));
    let end = text.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',')).unwrap_or(text.len());
    let (number, rest) = (text[..end].trim_end_matches(['.', ',']), &text[end..]);
    if number.starts_with(|c: char| c.is_ascii_digit()) && rest.starts_with(['k', 'K']) {
        return Some((number.replace(',', ".").parse::<f64>().ok()? * 1e3).round() as u32);
    }
    // A comma or a point stands before three figures, or the number ends there.
    let mut parts = number.split(['.', ',']);
    let mut whole = parts.next()?.to_owned();
    parts.take_while(|part| part.len() == 3).for_each(|part| whole.push_str(part));
    whole.parse().ok()
}

/// How many share a file, from `👤 184`, `Seeders: 184` or `184 seeders`.
fn seeders_of(stream: &Stream) -> Option<u32> {
    let read = |line: &str| {
        if let Some((_, after)) = ["👤", "👥", "🌱"].iter().find_map(|mark| line.split_once(mark)) {
            return count_at(after);
        }
        let line = line.to_ascii_lowercase();
        ["seeders", "seeds"].iter().find_map(|word| {
            let (before, after) = line.split_once(word)?;
            let before = before.trim_end();
            let start = before
                .rfind(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
                .map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8));
            count_at(after).or_else(|| count_at(&before[start..]))
        })
    };
    [&stream.title, &stream.description, &stream.name]
        .into_iter()
        .flatten()
        .flat_map(|text| text.lines())
        .find_map(read)
}

fn is_playable_stream(stream: &Stream) -> bool {
    stream.info_hash.is_some() || stream.url.as_deref().is_some_and(polar_player::allow::is_web_url)
}

impl From<RankedStream> for Source {
    fn from(ranked: RankedStream) -> Self {
        let quality = ranked.quality;
        let has = |feature| match feature {
            "Dolby Vision" => quality.dolby_vision,
            "HDR10+" => quality.hdr10_plus,
            "HDR" => quality.hdr || quality.hdr10_plus,
            "WEB" => quality.tags.contains(&"WEB-DL"),
            _ => quality.codec == Some(feature) || quality.tags.contains(&feature),
        };
        let mut features = [""; FEATURES.len()];
        let mut count = 0;
        for feature in FEATURES {
            if has(feature) {
                features[count] = feature;
                count += 1;
            }
        }
        let seeders = seeders_of(&ranked.stream);
        Self {
            name: name_of(&ranked.stream),
            stream: ranked.stream,
            addon: ranked.addon,
            lines: quality.resolution,
            features: features[..count].to_vec(),
            bytes: quality.size_bytes,
            seeders,
            group: quality.source,
            languages: quality.languages,
            subtitles: quality.subtitle_languages,
            reasons: Vec::new(),
            points: Vec::new(),
            asked_by: ranked.request_id,
            says: ranked.file_episode,
            is_other_episode: ranked.other_episode,
            is_filmed: quality.low_quality_source,
            is_too_large: false,
            file: None,
        }
    }
}

fn is_told_reason(reason: &str) -> bool {
    matches!(reason, "Direct link" | "Multi-audio" | "Bitrate above similar sources")
        || reason.starts_with("Audio in ")
        || reason.starts_with("Subtitles in ")
}

fn tell_reason(reason: &str) -> Option<String> {
    let in_language = |start| reason.strip_prefix(start).map(crate::languages::name_of);
    match reason {
        "Direct link" => Some(t("Direct stream").to_owned()),
        "Multi-audio" => Some(t("Multi-audio").to_owned()),
        "Bitrate above similar sources" => Some(t("High bitrate").to_owned()),
        _ => in_language("Audio in ")
            .map(|name| say!("{name} audio"; name = name))
            .or_else(|| in_language("Subtitles in ").map(|name| say!("{name} subtitles"; name = name))),
    }
}

/// What speaks for a source on some screen, the most important first.
fn reasons(scored: &[ScoreReason], lines: Option<u16>, screen: Screen) -> Vec<String> {
    const MAX_REASONS: usize = 3;
    let fitting = match screen.lines {
        2000.. => 2160..=2160,
        1000.. => 1080..=1440,
        _ => 720..=720,
    };
    let fits = lines.is_some_and(|lines| fitting.contains(&lines)).then(|| t("Fits this display"));
    let limit = if fits.is_some() { MAX_REASONS - 1 } else { MAX_REASONS };
    let mut top = [(0.0f64, ""); MAX_REASONS];
    let mut len = 0usize;
    for ScoreReason { reason, points } in scored {
        if *points <= 0.0 || !is_told_reason(reason) {
            continue;
        }
        if len == limit && top[len - 1].0.total_cmp(points).is_ge() {
            continue;
        }
        let mut pos = len;
        while pos > 0 && top[pos - 1].0.total_cmp(points).is_lt() {
            pos -= 1;
        }
        if len < limit {
            len += 1;
        }
        for idx in (pos + 1..len).rev() {
            top[idx] = top[idx - 1];
        }
        top[pos] = (*points, reason.as_str());
    }
    let mut out = Vec::with_capacity(usize::from(fits.is_some()) + len);
    if let Some(fits) = fits {
        out.push(fits.to_owned());
    }
    for &(_, reason) in &top[..len] {
        if let Some(told) = tell_reason(reason) {
            out.push(told);
        }
    }
    out
}

/// What the screen of the window can show.
#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub lines: u16,
}

impl Backend {
    /// What a film or an episode was played from last, or else the last episode of the same show.
    pub fn last_stream(&self, video: &str) -> Option<Stream> {
        let store = self.core.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let space = store.data.space()?;
        let is_of_show = |id: &str| video.strip_prefix(id).is_some_and(|rest| rest.starts_with(':'));
        let known = space.progress.values().filter(|progress| progress.stream.is_some());
        let last = known
            .filter(|progress| progress.video_id == video || is_of_show(&progress.meta_id))
            .max_by_key(|progress| (progress.video_id == video, progress.updated_at))?;
        last.stream.clone()
    }

    /// Asks every add-on that is on. After each answer comes all that is known by then, best first.
    /// What was downloaded comes before everything else.
    pub fn find_sources(
        &self,
        kind: Kind,
        video: &str,
        runtime: Option<f64>,
        screen: Screen,
    ) -> UnboundedReceiver<Found> {
        let (told, hears) = unbounded();
        let own = self.downloaded(video);
        if own.is_some() {
            told.unbounded_send(Found { sources: own.iter().cloned().collect(), ..Found::default() }).ok();
        }
        let (core, video, cache) = (self.core.clone(), video.to_owned(), self.folders.cache.clone());
        let (most, leaves_out_large) =
            self.with_memory(|memory| (memory.torrents.most_bytes(), memory.leaves_out_large_anime));
        self.spawn(async move {
            let work = async {
                let ids = [video];
                let show = ids[0].split(':').next().filter(|id| id.starts_with("tt"));
                let is_anime = match show {
                    Some(imdb) => {
                        core.anime_lists
                            .with_local_lookup(|known| known.is_some_and(|known| known.is_anime_imdb(imdb)))
                            .await
                    }
                    None => ids[0].starts_with("kitsu:") || ids[0].starts_with("mal:"),
                };
                let settings = languages::suited(core.settings(), is_anime);
                let filter = settings.stream_filter(kind.name());
                let context = MatchContext {
                    device: DeviceProfile {
                        screen: screen.lines,
                        prefer_screen: settings.prefer_screen_resolution,
                        ..DeviceProfile::default()
                    },
                    runtime_sec: runtime,
                    audio_language: settings.audio_language.clone(),
                    subtitle_language: settings.subtitle_language.clone(),
                    now_ms: crate::keep::now() * 1000,
                    ..MatchContext::default()
                };
                let mut counted = Vec::new();
                if let (Kind::Series, Some(imdb), true) = (kind, show, is_anime)
                    && let Some(meta) = core.indexer().cached_meta("series", imdb)
                {
                    // Files of anime are often numbered through all seasons.
                    counted = fallback_absolute_episode(&meta.videos, &ids[0]);
                }
                let wanted = WantedEpisode::from_ids([ids[0].as_str()], &counted);
                let addons: Vec<_> = core.addons().into_iter().filter(|addon| !addon.disabled).collect();
                let free_checked = AtomicBool::new(false);
                let free_bytes = AtomicU64::new(u64::MAX);
                let tell = |result: StreamsResult, is_done: bool| {
                    let scored = score_sources(result.streams, &context);
                    let mut sources = Vec::with_capacity(usize::from(own.is_some()) + scored.len());
                    if let Some(own) = &own {
                        sources.push(own.clone());
                    }
                    for ScoredSource { stream, reasons: scored, .. } in scored {
                        if !is_playable_stream(&stream.stream) {
                            continue;
                        }
                        let mut source = Source::from(stream);
                        if is_anime && leaves_out_large && source.lines.is_some_and(|lines| lines > 1440) {
                            continue;
                        }
                        source.reasons = reasons(&scored, source.lines, screen);
                        source.points = scored.into_iter().map(|why| (why.reason, why.points)).collect();
                        if source.is_torrent()
                            && let Some(bytes) = source.bytes
                        {
                            let room = if free_checked.load(Ordering::Acquire) {
                                free_bytes.load(Ordering::Acquire)
                            } else {
                                let room = free_room(&cache).unwrap_or(u64::MAX);
                                free_bytes.store(room, Ordering::Release);
                                free_checked.store(true, Ordering::Release);
                                room
                            };
                            source.is_too_large = bytes > room.min(most.unwrap_or(u64::MAX));
                        }
                        sources.push(source);
                    }
                    Found {
                        sources,
                        waiting: result.waiting,
                        failed: result.failed,
                        hidden: result.hidden,
                        asked: result.asked.len(),
                        is_done,
                    }
                };
                let partly = |result| {
                    if !told.is_closed() {
                        told.unbounded_send(tell(result, false)).ok();
                    }
                };
                let all =
                    collect_streams(&core.addons, &addons, kind.name(), &ids, wanted.as_ref(), &filter, partly).await;
                if !told.is_closed() {
                    told.unbounded_send(tell(all, true)).ok();
                }
            };
            if told.is_closed() {
                return;
            }
            let canceled = async {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    if told.is_closed() {
                        break;
                    }
                }
            };
            tokio::select! {
                _ = canceled => {}
                _ = work => {}
            }
        });
        hears
    }

    /// Finds what `video` will be played from after `last`, and checks it if it is a link. So many `others` take the
    /// place of one that fails. It ends as soon as nobody waits for it any more.
    pub fn find_following(
        self: &Arc<Self>,
        kind: Kind,
        video: &str,
        last: Source,
        screen: Screen,
        keeps: bool,
        others: usize,
    ) -> oneshot::Receiver<Option<Following>> {
        let (mut told, hears) = oneshot::channel();
        let mut answers = self.find_sources(kind, video, None, screen);
        let backend = self.clone();
        self.spawn(async move {
            let check = |source: &Source| {
                let checked = backend.prepare(source, None, |_| {});
                async move {
                    let ready = checked.await.map_err(|error| error.to_string())?;
                    ready.map(|ready| ready.film)
                }
            };
            let work = choose_following(&last, keeps, others, &mut answers, check);
            let found = tokio::select! {
                () = told.cancellation() => return,
                found = work => found,
            };
            told.send(found).ok();
        });
        hears
    }

    /// Whether any add-on that is on could have sources.
    pub fn has_source_addons(self: &Arc<Self>) -> bool {
        use polar_addon::ManifestResource::{Full, Name};
        self.core
            .addons()
            .iter()
            .filter(|addon| !addon.disabled)
            .any(|addon| addon.manifest.resources.iter().any(|(Name(name) | Full { name, .. })| name == "stream"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_says_what_is_good_about_it() {
        let stream =
            |url: &str, title: &str| Stream { url: Some(url.into()), title: Some(title.into()), ..Stream::default() };
        let ranked = polar_addon::rank::rank_streams([
            ("Files".to_owned(), stream("https://example.org/a.mkv", "Open.Film.2160p.HDR.HEVC.Atmos.mkv\n12.5 GB")),
            ("Files".to_owned(), stream("magnet:nothing", "Open.Film.720p.mkv")),
        ]);
        let sources: Vec<_> = ranked.into_iter().map(Source::from).collect();
        let best = sources.iter().find(|source| source.lines == Some(2160)).expect("the large one");
        assert_eq!(best.name, "Open.Film.2160p.HDR.HEVC.Atmos.mkv");
        assert_eq!(best.size().as_deref(), Some("12.5 GB"));
        assert_eq!(best.features, ["HDR", "HEVC", "Atmos"]);
        assert!(best.is_safe());
        assert!(sources.iter().all(|source| source.lines != Some(720) || !source.is_playable()));
    }

    #[test]
    fn seeders_are_read_from_what_the_add_on_writes() {
        let told = |text: &str| seeders_of(&Stream { title: Some(text.into()), ..Stream::default() });
        assert_eq!(told("Open.Film.1080p.mkv\n👤 184 💾 2.1 GB ⚙️ Files"), Some(184));
        assert_eq!(told("👥 1,204 · 💾 12.5 GB"), Some(1204));
        assert_eq!(told("🌱 1.2k"), Some(1200));
        assert_eq!(told("Seeders: 7 | Size: 3 GB"), Some(7));
        assert_eq!(told("3 GB, 42 seeders"), Some(42));
        assert_eq!(told("👤 0"), Some(0));
        for text in ["Open.Film.2160p.mkv", "12.5 GB", "👤 many", "The.Seeds.2024.mkv\n2 GB"] {
            assert_eq!(told(text), None, "{text}");
        }
    }

    #[test]
    fn what_was_played_from_before_is_found_again() {
        let stream = |url: &str, file: &str, group: &str| Stream {
            url: Some(url.into()),
            title: Some("Open.Film.1080p.mkv".into()),
            behavior_hints: Some(serde_json::json!({ "filename": file, "bingeGroup": group })),
            ..Stream::default()
        };
        let ranked = polar_addon::rank::rank_streams([
            ("Files".to_owned(), stream("https://example.org/1", "one.mkv", "small")),
            ("Files".to_owned(), stream("https://example.org/2", "two.mkv", "large")),
            ("Files".to_owned(), stream("https://example.org/3", "three.mkv", "large")),
        ]);
        let sources: Vec<_> = ranked.into_iter().map(Source::from).collect();
        let used = |url: &str, file: &str, group: &str| {
            used(&sources, &stream(url, file, group)).map(|index| sources[index].name.clone())
        };
        assert_eq!(used("https://example.org/3", "", "large").as_deref(), Some("three.mkv"));
        assert_eq!(used("https://example.org/new", "two.mkv", "large").as_deref(), Some("two.mkv"));
        let release = used("https://example.org/before", "zero.mkv", "large");
        assert!(matches!(release.as_deref(), Some("two.mkv" | "three.mkv")), "the same release of another episode");
        assert_eq!(used("https://example.org/before", "zero.mkv", ""), None);
    }

    fn one(addon: &str, name: &str, lines: u16, group: Option<&str>, is_torrent: bool) -> Source {
        let stream = match is_torrent {
            true => Stream { info_hash: Some(format!("{name:0<40}")), ..Stream::default() },
            false => Stream { url: Some(format!("https://example.org/{name}")), ..Stream::default() },
        };
        let (addon, name, group) = (addon.to_owned(), name.to_owned(), group.map(str::to_owned));
        Source { stream, addon, name, lines: Some(lines), group, ..Source::default() }
    }

    #[test]
    fn the_next_episode_is_of_the_same_release() {
        let last = one("Files", "last", 1080, Some("Open"), false);
        let all = [
            one("Files", "best", 2160, Some("Other"), false),
            one("Files", "size", 1080, Some("Other"), false),
            one("More", "group", 1080, Some("Open"), false),
        ];
        let name = |found: Option<&Source>| found.map(|source| source.name.clone());
        assert_eq!(name(following(&last, &all, false, true)), None, "the same one may still come");
        assert_eq!(name(following(&last, &all, true, true)).as_deref(), Some("group"));
        assert_eq!(name(following(&last, &all[..2], true, true)).as_deref(), Some("size"));
        assert_eq!(name(following(&last, &all[..1], true, true)).as_deref(), Some("best"));
        assert_eq!(name(following(&last, &all, true, false)).as_deref(), Some("best"));
    }

    #[test]
    fn another_source_takes_the_place_of_one_that_failed() {
        let last = one("Files", "last", 1080, Some("Open"), false);
        let all = [
            one("Files", "best", 2160, None, false),
            one("Files", "torrent", 1080, Some("Open"), true),
            last.clone(),
            one("More", "size", 1080, None, false),
        ];
        let mut failed = vec![last.stream.clone()];
        for expected in ["size", "best"] {
            let next = instead(&last, &failed, &all).expect("there is one");
            assert_eq!(next.name, expected);
            failed.push(next.stream.clone());
        }
        assert!(instead(&last, &failed, &all).is_none(), "only a torrent is left");
        let torrent = one("Files", "other", 1080, Some("Open"), true);
        assert_eq!(instead(&torrent, &failed, &all).map(|source| source.name.as_str()), Some("torrent"));
    }

    #[test]
    fn the_next_episode_is_checked_before_somebody_wants_it() {
        let last = one("Files", "last", 1080, Some("Open"), false);
        let gone = one("Files", "gone", 1080, Some("Open"), false);
        let other = one("Files", "other", 1080, None, false);
        let torrent = one("Files", "torrent", 1080, Some("Open"), true);
        // All that was looked at, and what came of it.
        let choose = |answers: Vec<Vec<Source>>, others: usize| {
            let (told, mut hears) = unbounded();
            let most = answers.len();
            for (index, sources) in answers.into_iter().enumerate() {
                told.unbounded_send(Found { sources, is_done: index + 1 == most, ..Found::default() }).unwrap();
            }
            drop(told);
            let mut looked = Vec::new();
            let check = |source: &Source| {
                looked.push(source.name.clone());
                let url = source.stream.url.clone().unwrap_or_default();
                std::future::ready(if source.name == "gone" {
                    Err("gone".to_owned())
                } else {
                    Ok(Film::new(url, Vec::new(), false))
                })
            };
            let found = futures::executor::block_on(choose_following(&last, true, others, &mut hears, check));
            (looked, found.map(|found| (found.source.name.clone(), found.film().is_some())))
        };
        let named = |name: &str, is_checked| Some((name.to_owned(), is_checked));
        assert_eq!(choose(vec![vec![other.clone()]], 3), (vec!["other".into()], named("other", true)));
        // The other one only comes with the second answer.
        let late = vec![vec![gone.clone()], vec![gone.clone(), torrent.clone(), other.clone()]];
        assert_eq!(choose(late.clone(), 3), (vec!["gone".into(), "other".into()], named("other", true)));
        assert_eq!(choose(late, 0), (vec!["gone".into()], named("gone", false)), "whoever plays it is told why");
        assert_eq!(choose(vec![vec![gone, torrent.clone()]], 3), (vec!["gone".into()], None), "only a torrent is left");
        assert_eq!(choose(vec![vec![torrent]], 3), (vec![], named("torrent", false)), "it waits until it plays");
        assert_eq!(choose(vec![vec![]], 3), (vec![], None));
    }

    #[test]
    fn a_checked_link_does_not_last() {
        let film = Film::new("http://127.0.0.1/1.mkv".into(), Vec::new(), false);
        let checked = |age: Duration| {
            let at = Instant::now().checked_sub(age).expect("the computer runs for that long");
            Following { source: Source::default(), checked: Some((film.clone(), at)) }
        };
        assert!(checked(Duration::from_secs(60)).film().is_some());
        let old = checked(Following::LASTS + Duration::from_secs(1));
        assert!(old.film().is_none() && old.is_old());
    }

    #[test]
    fn what_speaks_for_a_source_is_said_in_a_few_words() {
        let reason = |reason: &str, points| ScoreReason { reason: reason.into(), points };
        let scored = [
            reason("1080p", 20.0),
            reason("Audio in en", 8.0),
            reason("Direct link", 10.0),
            reason("Bitrate well below similar sources", -4.0),
            reason("Bitrate above similar sources", 3.0),
        ];
        let screen = Screen { lines: 1332 };
        assert_eq!(reasons(&scored, Some(1080), screen), ["Fits this display", "Direct stream", "English audio"]);
        assert_eq!(reasons(&scored, Some(2160), screen), ["Direct stream", "English audio", "High bitrate"]);
        assert_eq!(reasons(&[], None, screen), [""; 0]);
    }
}
