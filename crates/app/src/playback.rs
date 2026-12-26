//! Shared playback domain logic ported from `src/lib/playback/{bestMatch,languages,playTarget}.ts`
//! and `src/lib/library/episodes.ts` so iOS, Desktop, Android, and Apple TV score sources and pick
//! next episodes identically.

use std::borrow::Cow;
use std::collections::HashMap;

use polar_addon::{Meta, RankedStream, Stream, StreamQuality, Video};
use polar_library::Progress;

use crate::title_match::{wrong_titles, WantedTitle};

fn map_iso3_ci(trimmed: &str) -> Option<&'static str> {
    let b = trimmed.as_bytes();
    if b.len() != 3 || !b.is_ascii() {
        return None;
    }
    let low = [b[0].to_ascii_lowercase(), b[1].to_ascii_lowercase(), b[2].to_ascii_lowercase()];
    Some(match &low {
        b"eng" => "en",
        b"spa" | b"spn" => "es",
        b"fre" | b"fra" => "fr",
        b"ger" | b"deu" => "de",
        b"ita" => "it",
        b"por" => "pt",
        b"pob" => "pt-br",
        b"dut" | b"nld" => "nl",
        b"pol" => "pl",
        b"rus" => "ru",
        b"tur" => "tr",
        b"ara" => "ar",
        b"heb" => "he",
        b"jpn" => "ja",
        b"kor" => "ko",
        b"chi" | b"zho" => "zh",
        b"swe" => "sv",
        b"dan" => "da",
        b"nor" => "no",
        b"fin" => "fi",
        b"gre" | b"ell" => "el",
        b"hun" => "hu",
        b"cze" | b"ces" => "cs",
        b"rum" | b"ron" => "ro",
        b"ukr" => "uk",
        b"vie" => "vi",
        b"tha" => "th",
        b"ind" => "id",
        b"hin" => "hi",
        b"per" | b"fas" => "fa",
        b"bul" => "bg",
        b"hrv" => "hr",
        b"srp" => "sr",
        b"slv" => "sl",
        b"slo" | b"slk" => "sk",
        b"may" | b"msa" => "ms",
        _ => return None,
    })
}

fn normalize_language_cow(code: &str) -> Cow<'_, str> {
    let trimmed = code.trim();
    if let Some(mapped) = map_iso3_ci(trimmed) {
        return Cow::Borrowed(mapped);
    }
    if trimmed.bytes().all(|b| !b.is_ascii_uppercase()) {
        Cow::Borrowed(trimmed)
    } else {
        Cow::Owned(trimmed.to_ascii_lowercase())
    }
}

/// ISO 639-2 codes add-ons/mpv use (`eng`, `pob`) → ISO 639-1.
pub fn normalize_language(code: &str) -> String {
    normalize_language_cow(code).into_owned()
}

fn lang_matches_normalized(code: &str, want: &str, want_base: &str) -> bool {
    if code.is_empty() || want.is_empty() {
        return false;
    }
    let norm = normalize_language_cow(code);
    norm.as_ref() == want || norm.split('-').next() == Some(want_base)
}

/// Does a track/add-on language code (`eng`, `en`, `pt-BR`) match a preference (`en`)?
pub fn lang_matches(code: &str, pref: &str) -> bool {
    if code.is_empty() || pref.is_empty() {
        return false;
    }
    let want = normalize_language_cow(pref);
    let want_base = want.split('-').next().unwrap_or(want.as_ref());
    lang_matches_normalized(code, want.as_ref(), want_base)
}

/// Viewing distance / screen class (mirrors `bestMatch.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceForm {
    Phone,
    Tablet,
    #[default]
    Desktop,
    Tv,
}

/// What the current device can show and decode (`None` = unknown, no points either way).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceProfile {
    pub screen: u16,
    pub prefer_screen: bool,
    pub hdr: Option<bool>,
    pub dolby_vision: Option<bool>,
    pub hevc: Option<bool>,
    pub av1: Option<bool>,
    pub hevc_4k: Option<bool>,
    pub av1_4k: Option<bool>,
    pub form: DeviceForm,
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self {
            screen: 2160,
            prefer_screen: false,
            hdr: None,
            dolby_vision: None,
            hevc: None,
            av1: None,
            hevc_4k: None,
            av1_4k: None,
            form: DeviceForm::Desktop,
        }
    }
}

/// Reliability history for an add-on or release group on this device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceRecord {
    pub tries: f64,
    pub starts: f64,
    pub fails: f64,
    pub through: f64,
    pub start_ms: f64,
    pub last_fail: Option<u64>,
    pub recent_fails: Option<u32>,
    /// How many of those that started had chapters.
    pub chaptered: f64,
}

/// Scoring context matching `MatchContext` in `src/lib/playback/bestMatch.ts`.
#[derive(Debug, Clone, Default)]
pub struct MatchContext {
    pub device: DeviceProfile,
    pub connection_mbps: Option<f64>,
    pub runtime_sec: Option<f64>,
    pub audio_language: String,
    /// The ones that do as well if there is nothing in the first.
    pub second_audio_language: String,
    pub subtitle_language: String,
    pub second_subtitle_language: String,
    /// What the title was made in. It is what a file is spoken in that says nothing about it.
    pub own_language: Option<String>,
    pub preferred_tags: Vec<String>,
    pub preferred_groups: Vec<String>,
    pub addon_history: HashMap<String, SourceRecord>,
    pub group_history: HashMap<String, SourceRecord>,
    pub now_ms: u64,
    pub aired_ms: Option<u64>,
    /// What the sources are for. Files with another title in their name come last.
    pub wanted: Option<WantedTitle>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScoreReason {
    pub reason: String,
    pub points: f64,
}

#[derive(Debug, Clone)]
pub struct ScoredSource {
    pub stream: RankedStream,
    pub score: f64,
    pub reasons: Vec<ScoreReason>,
    pub rank_position: u32,
    /// The title the file names, if it is another one than the wanted one.
    pub wrong_title: Option<String>,
}

const MIN_TRIES: f64 = 2.0;
const RECENT_FAIL_HOURS: f64 = 24.0;
const SLOW_START_MS: f64 = 10_000.0;
const NEW_EPISODE_DAYS: f64 = 28.0;
const PREFERRED_GROUP_WEIGHTS: [f64; 4] = [12.0, 9.0, 6.0, 3.0];
const BLURAY: f64 = 6.0;
const WEB: f64 = 4.0;
const CHAPTERS: f64 = 3.0;
const USUAL_RUNTIME: f64 = 45.0 * 60.0;
const NOT_READY: f64 = -40.0;
const ENOUGH_SEEDERS: u32 = 63;
const SECOND_LANGUAGE: f64 = -10.0;

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn bucket(r: &RankedStream) -> u16 {
    match r.quality.resolution.unwrap_or(0) {
        2160.. => 2160,
        1440.. => 1440,
        1080.. => 1080,
        720.. => 720,
        _ => 0,
    }
}

fn bitrate_floor(b: u16) -> f64 {
    match b {
        2160 => 8.0,
        1440 => 4.0,
        1080 => 2.5,
        720 => 1.2,
        _ => 0.6,
    }
}

fn codec_efficiency(codec: Option<&str>) -> f64 {
    match codec {
        Some("HEVC") => 1.35,
        Some("AV1") => 1.6,
        Some("AV2") => 1.8,
        _ => 1.0,
    }
}

pub fn bitrate_mbps(r: &RankedStream, runtime_sec: Option<f64>) -> Option<f64> {
    let size = r.quality.size_bytes?;
    let runtime = runtime_sec.filter(|&s| s >= 60.0)?;
    if size == 0 {
        return None;
    }
    Some((size as f64 * 8.0) / runtime / 1e6)
}

fn has_exact_video_size(r: &RankedStream) -> bool {
    r.stream.behavior_hints.as_ref().and_then(|h| h.get("videoSize")).and_then(|v| v.as_u64()).is_some_and(|n| n > 0)
}

/// Bitrate for a single file, filtering out absurd season-pack total sizes when `behaviorHints.videoSize`
/// is absent so pack totals neither trigger false connection penalties nor skew the peer median.
fn single_file_bitrate_mbps(r: &RankedStream, runtime_sec: Option<f64>) -> Option<f64> {
    let rate = bitrate_mbps(r, runtime_sec)?;
    if has_exact_video_size(r) {
        return Some(rate);
    }
    let cap = match bucket(r) {
        2160 => 120.0,
        1440 => 75.0,
        1080 => 55.0,
        _ => 25.0,
    };
    let is_multi_ep_range = r.file_episode.as_deref().is_some_and(|e| e.contains('–'));
    if rate > cap || (is_multi_ep_range && rate > 25.0) {
        return None;
    }
    Some(rate)
}

fn is_remux(r: &RankedStream) -> bool {
    r.quality.tags.iter().any(|t| t.eq_ignore_ascii_case("remux"))
}

/// Whether the add-on marks a link as one it still has to fetch the file for, such as `[Files⬇️] 1080p` or
/// `[Files download] 1080p`. It can take minutes until that plays, or for ever.
pub fn is_not_ready(stream: &Stream) -> bool {
    let line = stream.name.as_deref().and_then(|name| name.lines().next()).unwrap_or_default();
    let tag = line.trim_start().strip_prefix('[').and_then(|rest| rest.split(']').next()).unwrap_or_default();
    line.contains(['⬇', '⏳']) || tag.trim_end().to_ascii_lowercase().ends_with("download")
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

/// Whether its name tells that it was made larger from a smaller picture.
fn says_upscaled(stream: &Stream) -> bool {
    let file = stream.behavior_hints.as_ref().and_then(|hints| hints.get("filename")?.as_str());
    let texts = [file, stream.title.as_deref(), stream.description.as_deref()];
    texts.into_iter().flatten().any(|text| text.to_ascii_lowercase().contains("upscale"))
}

/// How many share a file, from `👤 184`, `Seeders: 184` or `184 seeders`.
pub fn seeders_of(stream: &Stream) -> Option<u32> {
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

/// Which of two sources with as many points more people share, in steps of twice as many. Beyond `ENOUGH_SEEDERS` more
/// of them make no difference.
fn seeders_step(stream: &Stream) -> u32 {
    (seeders_of(stream).unwrap_or(0).min(ENOUGH_SEEDERS) + 1).ilog2()
}

/// What a copy of a disc needs, for those that don't tell their size.
fn usual_remux_mbps(r: &RankedStream) -> Option<f64> {
    is_remux(r).then_some(if bucket(r) >= 2160 { 60.0 } else { 28.0 })
}

/// Which of two sources with as many points comes first: the one with the better picture for its codec, up to where
/// more is hardly seen, then the one that needs less. One that doesn't tell its size comes after those that do.
fn better_picture(r: &RankedStream, runtime_sec: Option<f64>) -> (i64, i64) {
    // All of them are as long, so which is the better one can be told without knowing it.
    let Some(rate) = single_file_bitrate_mbps(r, runtime_sec.or(Some(USUAL_RUNTIME))) else { return (-1, 0) };
    let enough = 6.0 * bitrate_floor(bucket(r));
    let tenths = |rate: f64| (rate * 10.0).round() as i64;
    (tenths((rate * codec_efficiency(r.quality.codec)).min(enough)), -tenths(rate))
}

fn has_hdr10_plus(r: &RankedStream) -> bool {
    r.quality.hdr10_plus
        || r.quality.tags.iter().any(|t| t.eq_ignore_ascii_case("hdr10+") || t.eq_ignore_ascii_case("hdr10plus"))
}

fn burst_multiplier(r: &RankedStream) -> f64 {
    if is_remux(r) {
        return 1.5;
    }
    if r.quality.resolution.unwrap_or(0) >= 2160 && (r.quality.hdr || has_hdr10_plus(r) || r.quality.dolby_vision) {
        return 1.3;
    }
    1.0
}

fn resolution_points(h: Option<u16>, form: DeviceForm) -> f64 {
    match h {
        None => 15.0,
        Some(h) if h >= 2160 => match form {
            DeviceForm::Phone => 36.0,
            DeviceForm::Tv => 38.5,
            DeviceForm::Tablet | DeviceForm::Desktop => 40.0,
        },
        Some(h) if h >= 1440 => match form {
            DeviceForm::Phone => 35.5,
            DeviceForm::Tv => 36.5,
            DeviceForm::Tablet | DeviceForm::Desktop => 37.0,
        },
        Some(h) if h >= 1080 => 35.0,
        Some(h) if h >= 720 => 22.0,
        Some(_) => 10.0,
    }
}

fn group_key(g: &str) -> String {
    g.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn addon_key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

fn stream_has_tag(q: &StreamQuality, tag: &str) -> bool {
    if tag.eq_ignore_ascii_case("dv") && q.dolby_vision {
        return true;
    }
    if (tag.eq_ignore_ascii_case("hdr10+") || tag.eq_ignore_ascii_case("hdr10plus")) && q.hdr10_plus {
        return true;
    }
    if tag.eq_ignore_ascii_case("hdr") && (q.hdr || q.hdr10_plus) {
        return true;
    }
    if q.codec.is_some_and(|c| c.eq_ignore_ascii_case(tag)) {
        return true;
    }
    q.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
}

fn median(mut xs: Vec<f64>) -> f64 {
    xs.sort_by(|a, b| a.total_cmp(b));
    let m = xs.len() / 2;
    if xs.len() % 2 == 1 {
        xs[m]
    } else {
        (xs[m - 1] + xs[m]) / 2.0
    }
}

struct PreparedContext<'a> {
    preferred_group_idx: HashMap<String, usize>,
    addon_hist: HashMap<String, &'a SourceRecord>,
    group_hist: HashMap<String, &'a SourceRecord>,
    wanted: Option<Language>,
    second: Option<Language>,
    own: Option<Language>,
    read: Option<Language>,
    second_read: Option<Language>,
}

/// One that somebody wants, or a title was made in.
#[derive(Clone)]
struct Language {
    code: String,
    norm: String,
    base: String,
}

impl Language {
    fn new(code: &str) -> Option<Self> {
        let norm = normalize_language_cow(code).into_owned();
        let base = norm.split('-').next()?.to_owned();
        (!code.is_empty()).then(|| Self { code: code.to_owned(), norm, base })
    }

    fn is(&self, code: &str) -> bool {
        lang_matches_normalized(code, &self.norm, &self.base)
    }

    fn is_among(&self, codes: &[&str]) -> bool {
        codes.iter().any(|code| self.is(code))
    }
}

/// Scores and sorts a list of ranked streams using Polarity's 3-tier Best Match rules.
pub fn score_sources(streams: Vec<RankedStream>, ctx: &MatchContext) -> Vec<ScoredSource> {
    let mut rates: HashMap<u16, Vec<f64>> = HashMap::new();
    for r in &streams {
        if !r.quality.low_quality_source && !r.other_episode {
            if let Some(b) = single_file_bitrate_mbps(r, ctx.runtime_sec) {
                let eff = b * codec_efficiency(r.quality.codec);
                rates.entry(bucket(r)).or_default().push(eff);
            }
        }
    }
    let middle: HashMap<u16, f64> =
        rates.into_iter().filter(|(_, xs)| xs.len() >= 3).map(|(k, xs)| (k, median(xs))).collect();

    let mut preferred_group_idx: HashMap<String, usize> = HashMap::with_capacity(ctx.preferred_groups.len());
    for (i, g) in ctx.preferred_groups.iter().enumerate() {
        preferred_group_idx.entry(group_key(g)).or_insert(i);
    }
    let mut addon_hist: HashMap<String, &SourceRecord> = HashMap::with_capacity(ctx.addon_history.len());
    for (k, v) in &ctx.addon_history {
        addon_hist.entry(addon_key(k)).or_insert(v);
    }
    let mut group_hist: HashMap<String, &SourceRecord> = HashMap::with_capacity(ctx.group_history.len());
    for (k, v) in &ctx.group_history {
        group_hist.entry(group_key(k)).or_insert(v);
    }
    let own = ctx.own_language.as_deref().and_then(Language::new);
    let prep = PreparedContext {
        preferred_group_idx,
        addon_hist,
        group_hist,
        wanted: Language::new(&ctx.audio_language).or_else(|| own.clone()),
        second: Language::new(&ctx.second_audio_language),
        own,
        read: Language::new(&ctx.subtitle_language),
        second_read: Language::new(&ctx.second_subtitle_language),
    };

    let wrong = ctx.wanted.as_ref().map(|wanted| wrong_titles(&streams, wanted)).unwrap_or_default();
    let mut scored: Vec<ScoredSource> = streams
        .into_iter()
        .zip(wrong.into_iter().chain(std::iter::repeat(None)))
        .map(|(r, wrong_title)| {
            let mid = middle.get(&bucket(&r)).copied();
            let (score, reasons) = score_one(&r, ctx, mid, &prep, wrong_title.as_deref());
            ScoredSource { stream: r, score, reasons, rank_position: 1, wrong_title }
        })
        .collect();

    scored.sort_by_cached_key(|s| {
        let picture = better_picture(&s.stream, ctx.runtime_sec);
        std::cmp::Reverse(((s.score * 10.0).round() as i64, seeders_step(&s.stream.stream), picture))
    });

    let mut pos: u32 = 1;
    for i in 0..scored.len() {
        if i > 0 && scored[i].score < scored[i - 1].score {
            pos = (i + 1) as u32;
        }
        scored[i].rank_position = pos;
    }
    scored
}

/// What it is worth in which language a file is spoken, for somebody who wants to hear one.
fn spoken_in(q: &StreamQuality, prep: &PreparedContext<'_>) -> Option<(String, f64)> {
    let wanted = prep.wanted.as_ref()?;
    let is_own = prep.own.as_ref().map(|own| own.is(&wanted.code));
    let has_many = q.languages.contains(&"multi");
    let says_none = q.languages.iter().all(|code| *code == "multi");
    if wanted.is_among(&q.languages) {
        // A flag stands for either. Beside subtitles in a foreign language it is mostly theirs.
        let is_read = is_own == Some(false) && !has_many && wanted.is_among(&q.subtitle_languages);
        let points = if is_read { 1.0 } else { 8.0 };
        return Some((format!("Audio in {}", wanted.code), points));
    }
    // Two languages are nearly always the own one and English, and many of them with French.
    if has_many && (is_own != Some(false) || says_none && (wanted.is("en") || wanted.is("fr"))) {
        return Some(("Multi-audio".into(), 5.0));
    }
    // The first is worth more than a better picture in the second.
    if let Some(second) = prep.second.as_ref().filter(|second| second.is_among(&q.languages)) {
        return Some((format!("Audio only in {}", second.code), SECOND_LANGUAGE));
    }
    if !says_none {
        return Some((format!("Audio not in {}", wanted.code), -15.0));
    }
    if has_many {
        return Some((format!("Multi-audio, perhaps without {}", wanted.code), SECOND_LANGUAGE));
    }
    let own = prep.own.as_ref()?;
    if own.is(&wanted.code) {
        Some((format!("Audio probably in {}", wanted.code), 6.0))
    } else if prep.second.as_ref().is_some_and(|second| own.is(&second.code)) {
        Some((format!("Audio probably only in {}", own.code), SECOND_LANGUAGE))
    } else {
        Some((format!("Audio probably not in {}", wanted.code), -12.0))
    }
}

/// The same for what is written. It is worth more to somebody who reads another language than they hear.
fn written_in(q: &StreamQuality, prep: &PreparedContext<'_>) -> Option<(String, f64)> {
    let read = prep.read.as_ref()?;
    let points = if prep.wanted.as_ref().is_some_and(|wanted| wanted.is(&read.code)) { 2.0 } else { 4.0 };
    if read.is_among(&q.subtitle_languages) {
        return Some((format!("Subtitles in {}", read.code), points));
    }
    if q.subtitle_languages.contains(&"multi") {
        return Some(("Many subtitles".into(), points / 2.0));
    }
    let second = prep.second_read.as_ref().filter(|second| second.is_among(&q.subtitle_languages))?;
    Some((format!("Subtitles in {}", second.code), points / 2.0))
}

fn score_one(
    r: &RankedStream,
    ctx: &MatchContext,
    middle: Option<f64>,
    prep: &PreparedContext<'_>,
    wrong_title: Option<&str>,
) -> (f64, Vec<ScoreReason>) {
    let q = &r.quality;
    let d = &ctx.device;
    let mut reasons = Vec::new();
    let mut add = |reason: String, points: f64| {
        if points != 0.0 {
            reasons.push(ScoreReason { reason, points: round1(points) });
        }
    };

    // Tier 1: Safety & compatibility guardrails
    if q.low_quality_source {
        add("CAM or telesync".into(), -100.0);
    }
    if r.other_episode {
        let ep = r.file_episode.as_deref().unwrap_or("another episode");
        add(format!("The file says {ep}"), -200.0);
    }
    if is_not_ready(&r.stream) {
        add("Not ready at the add-on".into(), NOT_READY);
    }
    if let Some(title) = wrong_title {
        add(format!("The file says \"{title}\""), -200.0);
    }
    if ctx.now_ms > 0 {
        if let Some(aired_ms) = ctx.aired_ms {
            let days = (ctx.now_ms as f64 - aired_ms as f64) / 86_400_000.0;
            if days < NEW_EPISODE_DAYS && q.tags.contains(&"BluRay") {
                add("Disc release of a new episode".into(), -40.0);
            }
        }
    }
    let hdr10p = has_hdr10_plus(r);
    let has_hdr_fallback = q.hdr || hdr10p;
    if q.dolby_vision && !has_hdr_fallback && d.dolby_vision == Some(false) {
        add("Dolby Vision only, unsupported on this device".into(), -10.0);
    }

    // Tier 2: User, device & connection constraints
    let h = q.resolution;
    if d.prefer_screen && d.screen < 1300 && h.unwrap_or(0) > d.screen.max(1080) {
        add("Bigger than this screen shows".into(), -8.0);
    }

    if !q.low_quality_source {
        if let Some(rate) = single_file_bitrate_mbps(r, ctx.runtime_sec) {
            let b = bucket(r);
            let eff = rate * codec_efficiency(q.codec);
            let burst = burst_multiplier(r);
            let peak = rate * burst;
            let fits = ctx.connection_mbps.is_none_or(|conn| peak < conn * 0.6);
            let floor = bitrate_floor(b);
            if eff < floor {
                add(format!("{:.1} Mbps is low for resolution", rate), -10.0);
            } else if b >= 1440 && eff < floor * 1.25 {
                add(format!("{:.1} Mbps is thin for {b}p", rate), -6.0);
            } else if let Some(mid) = middle {
                if eff < mid * 0.5 {
                    add("Bitrate well below similar sources".into(), -4.0);
                } else if eff >= mid * 1.3 && fits {
                    add("Bitrate above similar sources".into(), 3.0);
                }
            }
        }
        let rate = single_file_bitrate_mbps(r, ctx.runtime_sec).or_else(|| usual_remux_mbps(r));
        if let (Some(rate), Some(conn)) = (rate, ctx.connection_mbps) {
            let peak = rate * burst_multiplier(r);
            if peak >= conn * 0.9 {
                add("Peak bitrate exceeds connection".into(), -15.0);
            } else if peak >= conn * 0.6 {
                add("Peak bitrate close to connection limit".into(), -5.0);
            }
        }
    }

    let is_4k = h.unwrap_or(0) >= 2160;
    let codec_cap = match q.codec {
        Some("HEVC") => is_4k.then_some(d.hevc_4k).flatten().or(d.hevc),
        Some("AV1") => is_4k.then_some(d.av1_4k).flatten().or(d.av1),
        _ => None,
    };
    if let Some(hw) = codec_cap {
        let name = q.codec.unwrap_or("Codec");
        let (kind, pts) = if hw {
            ("hardware", 1.0)
        } else if is_4k {
            ("software", -12.0)
        } else if q.codec == Some("AV1") && d.form == DeviceForm::Desktop {
            ("software", -2.0)
        } else {
            ("software", -6.0)
        };
        add(format!("{name} {kind} decoded"), pts);
    }

    for (reason, points) in [written_in(q, prep), spoken_in(q, prep)].into_iter().flatten() {
        add(reason, points);
    }

    let addon_rec = (!prep.addon_hist.is_empty()).then(|| prep.addon_hist.get(&addon_key(&r.addon)).copied()).flatten();
    let group_rec = if !prep.group_hist.is_empty() {
        q.source.as_deref().and_then(|g| prep.group_hist.get(&group_key(g)).copied())
    } else {
        None
    };
    let mut worst_recent_penalty = 0.0_f64;
    for (who, rec) in [("Add-on", addon_rec), ("Release group", group_rec)] {
        let Some(rec) = rec else { continue };
        if rec.tries >= MIN_TRIES && rec.fails > 0.0 {
            add(format!("{who} failed before"), -12.0 * (rec.fails / rec.tries));
        }
        if rec.starts >= MIN_TRIES && rec.through > 0.0 {
            add(format!("{who} played through before"), 4.0 * (rec.through / rec.starts));
        }
        if rec.starts >= MIN_TRIES && (rec.start_ms / rec.starts) > SLOW_START_MS {
            add(format!("{who} slow to start"), -3.0);
        }
        if who == "Release group" && rec.starts >= MIN_TRIES {
            let part = (rec.chaptered / rec.starts).clamp(0.0, 1.0);
            let words = if part >= 0.5 { "Release group has chapters" } else { "Release group has no chapters" };
            add(words.into(), CHAPTERS * (2.0 * part - 1.0));
        }
        if ctx.now_ms > 0 {
            if let Some(lf) = rec.last_fail.filter(|&t| t > 0 && ctx.now_ms >= t) {
                let hours = (ctx.now_ms - lf) as f64 / 3_600_000.0;
                if hours < RECENT_FAIL_HOURS {
                    let rf = rec.recent_fails.unwrap_or(0);
                    let burst_scale =
                        if rf >= 2 && hours < 0.5 { (1.0 + 0.25 * (rf - 1) as f64).min(1.5) } else { 1.0 };
                    let pen = -15.0 * (1.0 - hours / RECENT_FAIL_HOURS) * burst_scale;
                    if pen < worst_recent_penalty {
                        worst_recent_penalty = pen;
                    }
                }
            }
        }
    }
    if worst_recent_penalty < 0.0 {
        add("Failed recently".into(), worst_recent_penalty);
    }

    // Tier 3: Quality tie-breakers & preferences
    // Anime in 4K was nearly always made larger from 1080p, so it is worth no more than that.
    let is_enlarged = ctx.wanted.as_ref().is_some_and(|wanted| wanted.is_anime) || says_upscaled(&r.stream);
    let res_pts = resolution_points(if is_enlarged { h.map(|h| h.min(1080)) } else { h }, d.form);
    let res_label = match h {
        None => "Unknown resolution".to_owned(),
        Some(v) if v >= 2160 => "4K".to_owned(),
        Some(v) => format!("{v}p"),
    };
    add(res_label, res_pts);
    if q.direct {
        add("Direct link".into(), 10.0);
    }

    if q.tags.contains(&"BluRay") || is_remux(r) {
        add("From a disc".into(), BLURAY);
    } else if q.tags.contains(&"WEB-DL") {
        add("From a streaming service".into(), WEB);
    }

    if q.dolby_vision && d.hdr == Some(true) && d.dolby_vision == Some(true) {
        add("Dolby Vision on HDR screen".into(), 3.0);
    } else if hdr10p && d.hdr == Some(true) {
        add("HDR10+ on HDR screen".into(), 2.5);
    } else if (q.hdr || q.dolby_vision) && d.hdr == Some(true) {
        add("HDR on HDR screen".into(), 2.0);
    }

    if !ctx.preferred_tags.is_empty() {
        for t in &ctx.preferred_tags {
            if stream_has_tag(q, t) {
                add(format!("Preferred tag {t}"), 3.0);
            }
        }
    }
    if !prep.preferred_group_idx.is_empty() {
        if let Some(src) = &q.source {
            if let Some(&idx) = prep.preferred_group_idx.get(&group_key(src)) {
                let pts = PREFERRED_GROUP_WEIGHTS[idx.min(PREFERRED_GROUP_WEIGHTS.len() - 1)];
                add(format!("Preferred group {src}"), pts);
            }
        }
    }

    let total = round1(reasons.iter().map(|r| r.points).sum());
    (total, reasons)
}

/// What the primary Play button on a title page should play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpNextKind {
    Start,
    Resume,
    Next,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayTarget {
    pub video_id: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub resume_at: Option<f64>,
    pub kind: UpNextKind,
    pub label: String,
}

impl PlayTarget {
    fn start(meta_id: &str) -> Self {
        Self {
            video_id: meta_id.to_owned(),
            season: None,
            episode: None,
            episode_title: None,
            resume_at: None,
            kind: UpNextKind::Start,
            label: "Play".to_owned(),
        }
    }
}

/// Episodes sorted in playback order (regular seasons ascending, specials `0` last).
pub fn ordered_episodes(meta: &Meta) -> Vec<&Video> {
    let mut eps: Vec<&Video> = meta.videos.iter().collect();
    eps.sort_by_key(|v| (v.season == 0, v.season, v.episode));
    eps
}

fn adjacent_video<'a>(meta: &'a Meta, video_id: &str, forward: bool) -> Option<&'a Video> {
    let eps = ordered_episodes(meta);
    let idx = eps.iter().position(|v| v.id == video_id)?;
    let special = eps[idx].season == 0;
    let same_pool = |v: &&Video| (v.season == 0) == special;
    if forward {
        eps[idx + 1..].iter().copied().find(same_pool)
    } else {
        eps[..idx].iter().rev().copied().find(same_pool)
    }
}

/// Next episode after `video_id`, crossing season boundaries; specials stay within specials.
pub fn next_video<'a>(meta: &'a Meta, video_id: &str) -> Option<&'a Video> {
    adjacent_video(meta, video_id, true)
}

/// Previous episode before `video_id`; specials stay within specials.
pub fn previous_video<'a>(meta: &'a Meta, video_id: &str) -> Option<&'a Video> {
    adjacent_video(meta, video_id, false)
}

/// Computes the primary Play/Resume/Next button target for a movie or series.
pub fn play_target(
    kind: &str,
    meta_id: &str,
    meta: Option<&Meta>,
    progress: &[Progress],
    watched_fraction: f64,
) -> PlayTarget {
    if kind != "series" {
        let resume_at = progress
            .iter()
            .find(|p| p.video_id == meta_id)
            .filter(|p| p.position > 30.0 && p.duration > 0.0 && (p.position / p.duration) < watched_fraction)
            .map(|p| p.position);
        let mut target = PlayTarget::start(meta_id);
        if let Some(secs) = resume_at {
            target.resume_at = Some(secs);
            target.kind = UpNextKind::Resume;
            target.label = format!("Resume · {}", format_time(secs));
        }
        return target;
    }

    let Some(meta) = meta else { return PlayTarget::start(meta_id) };

    let eps = ordered_episodes(meta);
    let first_regular = eps.iter().copied().find(|v| v.season > 0).or_else(|| eps.first().copied());
    let latest = progress.iter().max_by_key(|p| p.updated_at);

    let (chosen, resume_at, up_kind) =
        match latest.and_then(|l| eps.iter().copied().find(|v| v.id == l.video_id).map(|v| (l, v))) {
            None => (first_regular, None, UpNextKind::Start),
            Some((latest, video)) => {
                let frac = if latest.duration > 0.0 { latest.position / latest.duration } else { 0.0 };
                if frac < watched_fraction {
                    if latest.position > 30.0 {
                        (Some(video), Some(latest.position), UpNextKind::Resume)
                    } else {
                        (Some(video), None, UpNextKind::Next)
                    }
                } else if let Some(next) = next_video(meta, &video.id) {
                    (Some(next), None, UpNextKind::Next)
                } else {
                    (first_regular, None, UpNextKind::Start)
                }
            }
        };

    match chosen {
        Some(v) => {
            let code = format!("S{}E{}", v.season, v.episode);
            let label = match up_kind {
                UpNextKind::Resume => format!("Resume {code}"),
                UpNextKind::Next => format!("Play {code}"),
                UpNextKind::Start if v.season == 1 && v.episode == 1 => "Play First Episode".to_owned(),
                UpNextKind::Start => format!("Play {code}"),
            };
            PlayTarget {
                video_id: v.id.clone(),
                season: Some(v.season),
                episode: Some(v.episode),
                episode_title: (!v.title.is_empty()).then(|| v.title.clone()),
                resume_at,
                kind: up_kind,
                label,
            }
        }
        None => PlayTarget::start(meta_id),
    }
}

fn format_time(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use polar_addon::StreamQuality;

    use super::*;

    fn stream(res: Option<u16>, size_gb: Option<f64>, direct: bool) -> RankedStream {
        RankedStream {
            addon: "Test Add-on".into(),
            stream: Stream { url: Some("https://media.example.com/film.mkv".into()), ..Stream::default() },
            quality: StreamQuality {
                resolution: res,
                size_bytes: size_gb.map(|g| (g * 1e9) as u64),
                direct,
                ..StreamQuality::default()
            },
            label: String::new(),
            request_id: None,
            other_episode: false,
            file_episode: None,
        }
    }

    #[test]
    fn language_matching_handles_iso3_and_region_codes() {
        assert!(lang_matches("eng", "en"));
        assert!(lang_matches("pob", "pt-BR"));
        assert!(lang_matches("pt-BR", "pt"));
        assert!(lang_matches("jpn", "ja"));
        assert!(!lang_matches("fra", "en"));
        assert!(!lang_matches("", "en"));
    }

    #[test]
    fn best_match_demotes_other_episode_and_cam_below_clean_1080p() {
        let mut cam = stream(Some(2160), Some(10.0), true);
        cam.quality.low_quality_source = true;
        let mut wrong_ep = stream(Some(2160), Some(12.0), true);
        wrong_ep.other_episode = true;
        wrong_ep.file_episode = Some("S1E2".into());
        let clean = stream(Some(1080), Some(4.0), true);

        let scored = score_sources(vec![cam, wrong_ep, clean], &MatchContext::default());
        assert_eq!(scored[0].stream.quality.resolution, Some(1080));
        assert_eq!(scored[0].rank_position, 1);
        assert!(scored[0].score > scored[1].score);
        assert!(scored[1].score > scored[2].score);
    }

    #[test]
    fn best_match_penalizes_slow_connection_and_prefers_matching_audio() {
        let mut huge = stream(Some(2160), Some(60.0), true);
        huge.quality.languages = vec!["fra"];
        let mut fit = stream(Some(1080), Some(4.0), true);
        fit.quality.languages = vec!["eng"];

        let ctx = MatchContext {
            connection_mbps: Some(25.0),
            runtime_sec: Some(5400.0),
            audio_language: "en".into(),
            ..MatchContext::default()
        };
        let scored = score_sources(vec![huge, fit], &ctx);
        assert_eq!(scored[0].stream.quality.resolution, Some(1080));
    }

    fn tagged(tag: &'static str, size_gb: f64) -> RankedStream {
        let mut own = stream(Some(1080), Some(size_gb), false);
        own.quality.tags = vec![tag];
        own
    }

    #[test]
    fn best_match_puts_a_disc_before_a_streaming_service_before_a_file_that_says_nothing() {
        let ctx = MatchContext { runtime_sec: Some(1440.0), connection_mbps: Some(50.0), ..MatchContext::default() };
        let scored = score_sources(
            vec![stream(Some(1080), Some(1.4), false), tagged("WEB-DL", 1.4), tagged("BluRay", 1.4)],
            &ctx,
        );
        let order: Vec<_> = scored.iter().map(|s| s.stream.quality.tags.first().copied()).collect();
        assert_eq!(order, [Some("BluRay"), Some("WEB-DL"), None]);
    }

    #[test]
    fn best_match_settles_a_tie_by_the_picture() {
        let ctx = MatchContext { runtime_sec: Some(1440.0), ..MatchContext::default() };
        let mut efficient = tagged("BluRay", 1.2);
        efficient.quality.codec = Some("HEVC");
        let scored = score_sources(vec![tagged("BluRay", 1.2), stream_without_size("BluRay"), efficient], &ctx);
        assert_eq!(scored[0].stream.quality.codec, Some("HEVC"), "as large, but it looks better");
        assert_eq!(scored[2].stream.quality.size_bytes, None, "nobody knows how good that is");
        assert_eq!(scored[0].score, scored[2].score);

        let scored = score_sources(vec![tagged("BluRay", 0.9), tagged("BluRay", 1.2)], &MatchContext::default());
        assert_eq!(scored[0].stream.quality.size_bytes, Some(1_200_000_000), "also if nobody knows how long it is");
    }

    fn stream_without_size(tag: &'static str) -> RankedStream {
        let mut own = tagged(tag, 1.0);
        own.quality.size_bytes = None;
        own
    }

    #[test]
    fn best_match_leaves_a_remux_of_unknown_size_to_fast_connections() {
        let sources = || vec![stream_without_size("Remux"), tagged("WEB-DL", 3.0)];
        let best = |mbps| {
            let ctx =
                MatchContext { connection_mbps: Some(mbps), runtime_sec: Some(5400.0), ..MatchContext::default() };
            score_sources(sources(), &ctx).remove(0).stream.quality.tags
        };
        assert_eq!(best(30.0), ["WEB-DL"]);
        assert_eq!(best(300.0), ["Remux"]);
    }

    #[test]
    fn best_match_leaves_another_title_and_enlarged_anime_behind() {
        let named = |name: &str, lines| {
            let mut own = stream(Some(lines), None, false);
            own.stream.title = Some(name.into());
            own
        };
        let wanted = WantedTitle {
            names: vec!["Silver Harbor".into()],
            is_series: true,
            is_anime: true,
            ..WantedTitle::default()
        };
        let ctx = MatchContext { wanted: Some(wanted), ..MatchContext::default() };
        let scored = score_sources(
            vec![
                named("Silver.Harbor.Junior.High.S01E03.1080p.mkv", 1080),
                named("Silver.Harbor.S01E03.1080p.mkv", 1080),
                named("Silver.Harbor.S01E03.2160p.mkv", 2160),
            ],
            &ctx,
        );
        assert_eq!(scored[0].score, scored[1].score, "4K is worth no more here");
        assert_eq!(scored[2].wrong_title.as_deref(), Some("Silver Harbor Junior High"));
        assert!(scored[2].score < 0.0);
    }

    #[test]
    fn best_match_puts_what_is_ready_before_what_has_to_be_fetched() {
        let named = |name: &str, lines| {
            let mut own = stream(Some(lines), Some(1.4), true);
            own.stream.name = Some(name.into());
            own
        };
        for name in ["[Files⬇️] Open Addon 1080p", "[Files download] Open Addon\n1080p", "Open Addon | Files ⏳"] {
            let scored = score_sources(
                vec![named(name, 1080), named("[Files+] Open Addon\n720p", 720)],
                &MatchContext::default(),
            );
            assert_eq!(scored[0].stream.quality.resolution, Some(720), "{name}");
        }
        for name in ["[Files⚡] Open Addon 1080p", "[Files+] Open Addon\n1080p", "Download Hub 1080p", ""] {
            assert!(!is_not_ready(&named(name, 1080).stream), "{name}");
        }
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
    fn best_match_settles_a_tie_by_how_many_share_it_and_nothing_else() {
        let shared = |by: &str, size_gb: f64| {
            let mut own = tagged("BluRay", size_gb);
            own.stream.title = Some(format!("Film.2024.1080p.BluRay.mkv\n{by}"));
            own
        };
        let ctx = MatchContext { runtime_sec: Some(1440.0), ..MatchContext::default() };
        let first = |streams| score_sources(streams, &ctx).remove(0).stream.stream.title.unwrap();
        assert!(first(vec![shared("👤 9", 1.4), shared("👤 52", 1.2)]).ends_with("52"));
        assert!(first(vec![shared("👤 170", 1.4), shared("👤 900", 1.2)]).ends_with("170"), "both have enough");
        assert!(first(vec![shared("👤 20", 1.2), shared("👤 24", 1.4)]).ends_with("24"), "about as many");
        let mut web = shared("👤 5000", 1.4);
        web.quality.tags = vec!["WEB-DL"];
        assert!(first(vec![web, shared("👤 1", 1.2)]).ends_with(" 1"), "it is not worth more than what the file is");
    }

    #[test]
    fn best_match_gives_nothing_for_lines_that_were_made_up() {
        let named = |name: &str, lines| {
            let mut own = stream(Some(lines), None, false);
            own.stream.title = Some(name.into());
            own
        };
        let files = vec![named("Show.S01E01.2160p.UpScaled.mkv", 2160), named("Show.S01E01.1080p.mkv", 1080)];
        let scored = score_sources(files, &MatchContext::default());
        assert_eq!(scored[0].score, scored[1].score);
        let files = vec![named("Show.S01E01.1080p.mkv", 1080), named("Show.S01E01.2160p.mkv", 2160)];
        assert_eq!(score_sources(files, &MatchContext::default())[0].stream.quality.resolution, Some(2160));
    }

    #[test]
    fn best_match_knows_what_a_file_is_spoken_in() {
        let sound = |ctx: &MatchContext, spoken: &[&'static str], read: &[&'static str]| {
            let mut own = stream(Some(1080), None, false);
            (own.quality.languages, own.quality.subtitle_languages) = (spoken.to_vec(), read.to_vec());
            let reasons = score_sources(vec![own], ctx).remove(0).reasons;
            reasons.iter().filter(|why| why.reason.contains("udio")).map(|why| why.points).sum::<f64>()
        };
        let wants = |first: &str, second: &str, own: &str| MatchContext {
            audio_language: first.into(),
            second_audio_language: second.into(),
            own_language: Some(own.into()).filter(|own: &String| !own.is_empty()),
            ..MatchContext::default()
        };
        let german = wants("de", "en", "en");
        assert_eq!(sound(&german, &["de"], &[]), 8.0);
        assert_eq!(sound(&german, &["en", "de"], &["en", "de"]), 1.0, "it may only be the subtitles");
        assert_eq!(sound(&german, &["de"], &["de"]), 1.0);
        assert_eq!(sound(&german, &["en"], &[]), -10.0, "the second one");
        assert_eq!(sound(&german, &[], &[]), -10.0, "it is in the second one, as nothing else is said");
        assert_eq!(sound(&german, &["fr", "multi"], &[]), -15.0);
        assert_eq!(sound(&wants("de", "", "en"), &[], &[]), -12.0);
        assert_eq!(["de", "fr"].map(|first| sound(&wants(first, "", "en"), &["multi"], &[])), [-10.0, 5.0]);
        let original = wants("", "", "ja");
        assert_eq!([&["ja"][..], &[], &["en"]].map(|spoken| sound(&original, spoken, &[])), [8.0, 6.0, -15.0]);
        let english = wants("en", "", "ja");
        assert_eq!([&["multi"][..], &[], &["ja"]].map(|spoken| sound(&english, spoken, &[])), [5.0, -12.0, -15.0]);
        assert_eq!(sound(&wants("en", "", ""), &[], &[]), 0.0, "nobody knows");
    }

    #[test]
    fn best_match_values_subtitles_more_for_who_does_not_hear_that_language() {
        let points = |first: &str, read: &str, subtitles: &[&'static str]| {
            let mut own = stream(Some(1080), None, false);
            own.quality.subtitle_languages = subtitles.to_vec();
            let ctx = MatchContext {
                audio_language: first.into(),
                subtitle_language: read.into(),
                second_subtitle_language: "en".into(),
                ..MatchContext::default()
            };
            let reasons = score_sources(vec![own], &ctx).remove(0).reasons;
            reasons.iter().filter(|why| why.reason.contains("ubtitles")).map(|why| why.points).sum::<f64>()
        };
        assert_eq!((points("en", "en", &["en"]), points("en", "nl", &["nl"])), (2.0, 4.0));
        assert_eq!((points("en", "nl", &["multi"]), points("en", "nl", &["en"])), (2.0, 2.0));
        assert_eq!((points("en", "nl", &["fr"]), points("en", "", &["en"])), (0.0, 0.0));
    }

    #[test]
    fn best_match_learns_which_groups_have_chapters() {
        let of_group = |name: &str| {
            let mut own = tagged("BluRay", 1.4);
            own.quality.source = Some(name.into());
            own
        };
        let record = |chaptered| SourceRecord { tries: 3.0, starts: 3.0, chaptered, ..SourceRecord::default() };
        let ctx = MatchContext {
            group_history: [("With".to_owned(), record(3.0)), ("Without".to_owned(), record(0.0))].into(),
            ..MatchContext::default()
        };
        let scored = score_sources(vec![of_group("Without"), of_group("New"), of_group("With")], &ctx);
        let order: Vec<_> = scored.iter().map(|s| s.stream.quality.source.as_deref().unwrap_or_default()).collect();
        assert_eq!(order, ["With", "New", "Without"]);
    }

    #[test]
    fn best_match_applies_source_history_and_preferred_groups() {
        let mut reliable = stream(Some(1080), None, true);
        reliable.addon = "Good".into();
        reliable.quality.source = Some("GroupA".into());
        let mut flaky = stream(Some(1080), None, true);
        flaky.addon = "Flaky".into();
        flaky.quality.source = Some("GroupB".into());

        let mut ctx =
            MatchContext { preferred_groups: vec!["GroupA".into()], now_ms: 10_000_000, ..MatchContext::default() };
        ctx.addon_history.insert(
            "Flaky".into(),
            SourceRecord { tries: 4.0, starts: 1.0, fails: 3.0, last_fail: Some(9_900_000), ..Default::default() },
        );
        let scored = score_sources(vec![flaky, reliable], &ctx);
        assert_eq!(scored[0].stream.addon, "Good");
        assert!(scored[0].score > scored[1].score + 20.0);
    }

    #[test]
    fn c7_now_ms_zero_paired_fail_history_case_insensitive_and_season_pack_sizes() {
        // now_ms == 0 with an old aired_ms must NOT trigger NEW_EPISODE_DAYS (-40) on BluRay.
        let mut bd = stream(Some(1080), Some(4.0), true);
        bd.quality.tags = vec!["BluRay"];
        let ctx_zero = MatchContext { now_ms: 0, aired_ms: Some(1_000_000_000_000), ..MatchContext::default() };
        let scored = score_sources(vec![bd], &ctx_zero);
        assert!(!scored[0].reasons.iter().any(|r| r.reason.contains("new episode")));

        // Paired (last_fail, recent_fails) per entity: addon failed 1x recently (no burst),
        // group failed 5x 10 days ago (outside 24h) -> must NOT combine into a 1.5x burst penalty.
        let mut s = stream(Some(1080), None, true);
        s.addon = "AddonOne".into();
        s.quality.source = Some("GrpA".into());
        let now_ms = 1_700_000_000_000u64;
        let mut ctx_hist = MatchContext { now_ms, ..MatchContext::default() };
        // Also tests case-insensitive lookup ("addonone" / "grpa").
        ctx_hist.addon_history.insert(
            "addonone".into(),
            SourceRecord { last_fail: Some(now_ms - 60_000), recent_fails: Some(1), ..Default::default() },
        );
        ctx_hist.group_history.insert(
            "grpa".into(),
            SourceRecord { last_fail: Some(now_ms - 10 * 86_400_000), recent_fails: Some(5), ..Default::default() },
        );
        let scored_h = score_sources(vec![s], &ctx_hist);
        let recent_pen = scored_h[0].reasons.iter().find(|r| r.reason == "Failed recently").unwrap().points;
        assert!(recent_pen > -16.0, "must not apply ancient group's burst_scale to addon fail: {recent_pen}");

        // Season-pack total size (48 GB for 24-min episode, no videoSize) must not trigger
        // connection penalty or skew median against normal 1.4 GB episodes.
        let pack = stream(Some(1080), Some(48.0), true);
        let ep1 = stream(Some(1080), Some(1.4), true);
        let ep2 = stream(Some(1080), Some(1.5), true);
        let ep3 = stream(Some(1080), Some(1.6), true);
        let ctx_conn =
            MatchContext { runtime_sec: Some(1440.0), connection_mbps: Some(25.0), ..MatchContext::default() };
        let scored_pack = score_sources(vec![pack, ep1, ep2, ep3], &ctx_conn);
        assert!(
            scored_pack.iter().all(|x| !x.reasons.iter().any(|r| r.reason.contains("connection"))),
            "absurd season-pack size must not trigger connection penalty"
        );
        assert!(
            scored_pack.iter().all(|x| !x.reasons.iter().any(|r| r.reason.contains("well below"))),
            "absurd season-pack size must not skew median upward"
        );
    }

    #[test]
    fn play_target_resumes_and_advances_across_seasons() {
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "id": "tt0000010",
            "type": "series",
            "name": "Open Show",
            "videos": [
                { "id": "tt0000010:0:1", "title": "Special", "season": 0, "episode": 1 },
                { "id": "tt0000010:1:1", "title": "Pilot", "season": 1, "episode": 1 },
                { "id": "tt0000010:2:1", "title": "Return", "season": 2, "episode": 1 }
            ]
        }))
        .unwrap();

        // Unwatched starts at S1E1 (skipping specials).
        let start = play_target("series", "tt0000010", Some(&meta), &[], 0.92);
        assert_eq!(start.video_id, "tt0000010:1:1");
        assert_eq!(start.label, "Play First Episode");

        let prog = |position: f64, updated_at: u64| Progress {
            meta_id: "tt0000010".into(),
            video_id: "tt0000010:1:1".into(),
            ty: "series".into(),
            name: "Open Show".into(),
            background: None,
            poster: None,
            season: Some(1),
            episode: Some(1),
            episode_title: None,
            stream: None,
            position,
            duration: 1200.0,
            updated_at,
        };
        // Mid-episode resumes S1E1.
        let res = play_target("series", "tt0000010", Some(&meta), &[prog(400.0, 100)], 0.92);
        assert_eq!(res.kind, UpNextKind::Resume);
        assert_eq!(res.resume_at, Some(400.0));
        assert_eq!(res.label, "Resume S1E1");

        // Finished S1E1 advances to S2E1.
        let next = play_target("series", "tt0000010", Some(&meta), &[prog(1150.0, 200)], 0.92);
        assert_eq!(next.kind, UpNextKind::Next);
        assert_eq!(next.video_id, "tt0000010:2:1");
        assert_eq!(next.label, "Play S2E1");
    }

    #[test]
    fn best_match_corpus_matches_contract_and_remux_multiplier() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Corpus {
            scenarios: Vec<Scenario>,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Scenario {
            name: String,
            runtime_sec: Option<f64>,
            connection_mbps: Option<f64>,
            device: CorpusDevice,
            candidates: Vec<CorpusCandidate>,
            expected_winner: String,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct CorpusDevice {
            screen: u16,
            prefer_screen: bool,
            hdr: Option<bool>,
            dolby_vision: Option<bool>,
            hevc: Option<bool>,
            av1: Option<bool>,
            hevc_4k: Option<bool>,
            av1_4k: Option<bool>,
            form: String,
        }
        #[derive(serde::Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct CorpusQuality {
            resolution: Option<u16>,
            codec: Option<String>,
            tags: Vec<String>,
            hdr: bool,
            hdr10_plus: bool,
            dolby_vision: bool,
            low_quality_source: bool,
            size_bytes: Option<u64>,
            direct: bool,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct CorpusCandidate {
            id: String,
            url: String,
            quality: CorpusQuality,
        }

        let corpus: Corpus = serde_json::from_str(include_str!("../../../contract/best_match_corpus.json")).unwrap();
        assert!(!corpus.scenarios.is_empty());

        let static_codec = |s: &str| -> Option<&'static str> {
            match s {
                "H.264" => Some("H.264"),
                "HEVC" => Some("HEVC"),
                "AV1" => Some("AV1"),
                _ => None,
            }
        };
        let static_tag = |s: &str| -> &'static str {
            match s {
                "Remux" => "Remux",
                "WEB-DL" => "WEB-DL",
                "BluRay" => "BluRay",
                _ => panic!("unexpected corpus tag: {s}"),
            }
        };

        let to_stream = |c: &CorpusCandidate| RankedStream {
            addon: c.id.clone(),
            stream: Stream { url: Some(c.url.clone()), ..Stream::default() },
            quality: StreamQuality {
                resolution: c.quality.resolution,
                codec: c.quality.codec.as_deref().and_then(static_codec),
                tags: c.quality.tags.iter().map(|t| static_tag(t)).collect(),
                hdr: c.quality.hdr,
                hdr10_plus: c.quality.hdr10_plus,
                dolby_vision: c.quality.dolby_vision,
                low_quality_source: c.quality.low_quality_source,
                size_bytes: c.quality.size_bytes,
                direct: c.quality.direct,
                ..StreamQuality::default()
            },
            label: String::new(),
            request_id: None,
            other_episode: false,
            file_episode: None,
        };

        for sc in &corpus.scenarios {
            let form = match sc.device.form.as_str() {
                "phone" => DeviceForm::Phone,
                "tablet" => DeviceForm::Tablet,
                "tv" => DeviceForm::Tv,
                _ => DeviceForm::Desktop,
            };
            let ctx = MatchContext {
                runtime_sec: sc.runtime_sec,
                connection_mbps: sc.connection_mbps,
                device: DeviceProfile {
                    screen: sc.device.screen,
                    prefer_screen: sc.device.prefer_screen,
                    hdr: sc.device.hdr,
                    dolby_vision: sc.device.dolby_vision,
                    hevc: sc.device.hevc,
                    av1: sc.device.av1,
                    hevc_4k: sc.device.hevc_4k,
                    av1_4k: sc.device.av1_4k,
                    form,
                },
                ..MatchContext::default()
            };
            let streams: Vec<RankedStream> = sc.candidates.iter().map(to_stream).collect();
            let scored = score_sources(streams, &ctx);
            assert_eq!(scored[0].stream.addon, sc.expected_winner, "scenario '{}' picked wrong winner", sc.name);

            // Verify CORE-33: the Remux scenario must genuinely discriminate the 1.5x Remux burst
            // multiplier from the 1.3x 4K HDR multiplier (removing "Remux" from tags flips the winner).
            if sc.name == "remux-burst-yields-to-fit-encode-on-50mbps" {
                let mut mutated: Vec<RankedStream> = sc.candidates.iter().map(to_stream).collect();
                for st in &mut mutated {
                    st.quality.tags = vec!["WEB-DL"];
                }
                let flipped = score_sources(mutated, &ctx);
                assert_eq!(
                    flipped[0].stream.addon, "remux-22mbps-avg",
                    "without Remux tag, 22 Mbps 4K HDR10+ fits 1.3x on 50 Mbps and must beat webdl"
                );
            }
        }
    }
}
