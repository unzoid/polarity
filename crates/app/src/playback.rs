//! Shared playback domain logic ported from `src/lib/playback/{bestMatch,languages,playTarget}.ts`
//! and `src/lib/library/episodes.ts` so iOS, Desktop, Android, and Apple TV score sources and pick
//! next episodes identically.

use std::collections::HashMap;

use polar_addon::{Meta, RankedStream, Video};
use polar_library::Progress;

/// ISO 639-2 codes add-ons/mpv use (`eng`, `pob`) → ISO 639-1.
pub fn normalize_language(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase();
    match lower.as_str() {
        "eng" => "en",
        "spa" | "spn" => "es",
        "fre" | "fra" => "fr",
        "ger" | "deu" => "de",
        "ita" => "it",
        "por" => "pt",
        "pob" => "pt-br",
        "dut" | "nld" => "nl",
        "pol" => "pl",
        "rus" => "ru",
        "tur" => "tr",
        "ara" => "ar",
        "heb" => "he",
        "jpn" => "ja",
        "kor" => "ko",
        "chi" | "zho" => "zh",
        "swe" => "sv",
        "dan" => "da",
        "nor" => "no",
        "fin" => "fi",
        "gre" | "ell" => "el",
        "hun" => "hu",
        "cze" | "ces" => "cs",
        "rum" | "ron" => "ro",
        "ukr" => "uk",
        "vie" => "vi",
        "tha" => "th",
        "ind" => "id",
        "hin" => "hi",
        "per" | "fas" => "fa",
        "bul" => "bg",
        "hrv" => "hr",
        "srp" => "sr",
        "slv" => "sl",
        "slo" | "sk" | "slk" => "sk",
        "may" | "msa" => "ms",
        _ => return lower,
    }
    .to_owned()
}

/// Does a track/add-on language code (`eng`, `en`, `pt-BR`) match a preference (`en`)?
pub fn lang_matches(code: &str, pref: &str) -> bool {
    if code.is_empty() || pref.is_empty() {
        return false;
    }
    let norm = normalize_language(code);
    let want = normalize_language(pref);
    norm == want || norm.split('-').next() == want.split('-').next()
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
}

/// Scoring context matching `MatchContext` in `src/lib/playback/bestMatch.ts`.
#[derive(Debug, Clone, Default)]
pub struct MatchContext {
    pub device: DeviceProfile,
    pub connection_mbps: Option<f64>,
    pub runtime_sec: Option<f64>,
    pub audio_language: String,
    pub own_language: Option<String>,
    pub preferred_tags: Vec<String>,
    pub preferred_groups: Vec<String>,
    pub addon_history: HashMap<String, SourceRecord>,
    pub group_history: HashMap<String, SourceRecord>,
    pub now_ms: u64,
    pub aired_ms: Option<u64>,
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
}

const MIN_TRIES: f64 = 2.0;
const RECENT_FAIL_HOURS: f64 = 24.0;
const SLOW_START_MS: f64 = 10_000.0;
const NEW_EPISODE_DAYS: f64 = 28.0;
const PREFERRED_GROUP_WEIGHTS: [f64; 4] = [12.0, 9.0, 6.0, 3.0];

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn bucket(r: &RankedStream) -> u16 {
    let h = r.quality.resolution.unwrap_or(0);
    if h >= 2160 {
        2160
    } else if h >= 1440 {
        1440
    } else if h >= 1080 {
        1080
    } else if h >= 720 {
        720
    } else {
        0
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

fn has_hdr10_plus(r: &RankedStream) -> bool {
    r.quality.hdr10_plus
        || r.quality.tags.iter().any(|t| t.eq_ignore_ascii_case("hdr10+") || t.eq_ignore_ascii_case("hdr10plus"))
}

fn burst_multiplier(r: &RankedStream) -> f64 {
    if r.quality.tags.iter().any(|t| t.eq_ignore_ascii_case("remux")) {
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

fn stream_tags(r: &RankedStream) -> Vec<String> {
    let mut tags: Vec<String> = r.quality.tags.iter().map(|t| t.to_ascii_lowercase()).collect();
    if r.quality.dolby_vision {
        tags.push("dv".into());
    }
    if r.quality.hdr10_plus {
        tags.push("hdr10+".into());
    }
    if r.quality.hdr || r.quality.hdr10_plus {
        tags.push("hdr".into());
    }
    if let Some(c) = &r.quality.codec {
        tags.push(c.to_ascii_lowercase());
    }
    tags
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

/// Scores and sorts a list of ranked streams using Polarity's 3-tier Best Match rules.
pub fn score_sources(streams: Vec<RankedStream>, ctx: &MatchContext) -> Vec<ScoredSource> {
    let mut rates: HashMap<u16, Vec<f64>> = HashMap::new();
    for r in &streams {
        if !r.quality.low_quality_source && !r.other_episode {
            if let Some(b) = bitrate_mbps(r, ctx.runtime_sec) {
                let eff = b * codec_efficiency(r.quality.codec);
                rates.entry(bucket(r)).or_default().push(eff);
            }
        }
    }
    let middle: HashMap<u16, f64> =
        rates.into_iter().filter(|(_, xs)| xs.len() >= 3).map(|(k, xs)| (k, median(xs))).collect();

    let mut preferred_group_idx: HashMap<String, usize> = HashMap::new();
    for (i, g) in ctx.preferred_groups.iter().enumerate() {
        preferred_group_idx.entry(group_key(g)).or_insert(i);
    }

    let mut scored: Vec<ScoredSource> = streams
        .into_iter()
        .map(|r| {
            let mid = middle.get(&bucket(&r)).copied();
            let (score, reasons) = score_one(&r, ctx, mid, &preferred_group_idx);
            ScoredSource { stream: r, score, reasons, rank_position: 1 }
        })
        .collect();

    scored.sort_by(|a, b| b.score.total_cmp(&a.score));

    let mut pos: u32 = 1;
    for i in 0..scored.len() {
        if i > 0 && scored[i].score < scored[i - 1].score {
            pos = (i + 1) as u32;
        }
        scored[i].rank_position = pos;
    }
    scored
}

fn score_one(
    r: &RankedStream,
    ctx: &MatchContext,
    middle: Option<f64>,
    preferred_group_idx: &HashMap<String, usize>,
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
    if let Some(aired_ms) = ctx.aired_ms {
        let days = (ctx.now_ms as f64 - aired_ms as f64) / 86_400_000.0;
        if days < NEW_EPISODE_DAYS && q.tags.contains(&"BluRay") {
            add("Disc release of a new episode".into(), -40.0);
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
        if let Some(rate) = bitrate_mbps(r, ctx.runtime_sec) {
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
            if let Some(conn) = ctx.connection_mbps {
                if peak >= conn * 0.9 {
                    add("Peak bitrate exceeds connection".into(), -15.0);
                } else if peak >= conn * 0.6 {
                    add("Peak bitrate close to connection limit".into(), -5.0);
                }
            }
        }
    }

    let is_4k = h.unwrap_or(0) >= 2160;
    let codec_cap = match q.codec {
        Some("HEVC") => {
            if is_4k {
                d.hevc_4k.or(d.hevc)
            } else {
                d.hevc
            }
        }
        Some("AV1") => {
            if is_4k {
                d.av1_4k.or(d.av1)
            } else {
                d.av1
            }
        }
        _ => None,
    };
    if codec_cap == Some(true) {
        add(format!("{} hardware decoded", q.codec.unwrap_or("Codec")), 1.0);
    } else if codec_cap == Some(false) {
        let penalty = if is_4k {
            -12.0
        } else if q.codec == Some("AV1") && d.form == DeviceForm::Desktop {
            -2.0
        } else {
            -6.0
        };
        add(format!("{} software decoded", q.codec.unwrap_or("Codec")), penalty);
    }

    let pref =
        if !ctx.audio_language.is_empty() { Some(ctx.audio_language.as_str()) } else { ctx.own_language.as_deref() };
    if let Some(pref) = pref {
        if q.languages.iter().any(|l| lang_matches(l, pref)) {
            add(format!("Audio in {pref}"), 8.0);
        } else if q.languages.contains(&"multi") {
            add("Multi-audio".into(), 5.0);
        } else if !q.languages.is_empty() {
            add(format!("Audio not in {pref}"), -15.0);
        }
    }

    let mut last_fail: u64 = 0;
    let mut burst_fails: u32 = 0;
    let history_entries = [
        ("Add-on", ctx.addon_history.get(&r.addon)),
        ("Release group", q.source.as_ref().and_then(|g| ctx.group_history.get(g))),
    ];
    for (who, rec) in history_entries {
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
        last_fail = last_fail.max(rec.last_fail.unwrap_or(0));
        burst_fails = burst_fails.max(rec.recent_fails.unwrap_or(0));
    }
    if last_fail > 0 && ctx.now_ms >= last_fail {
        let hours = (ctx.now_ms - last_fail) as f64 / 3_600_000.0;
        if hours < RECENT_FAIL_HOURS {
            let burst_scale =
                if burst_fails >= 2 && hours < 0.5 { (1.0 + 0.25 * (burst_fails - 1) as f64).min(1.5) } else { 1.0 };
            add("Failed recently".into(), -15.0 * (1.0 - hours / RECENT_FAIL_HOURS) * burst_scale);
        }
    }

    // Tier 3: Quality tie-breakers & preferences
    let res_pts = resolution_points(h, d.form);
    let res_label = match h {
        None => "Unknown resolution".to_owned(),
        Some(v) if v >= 2160 => "4K".to_owned(),
        Some(v) => format!("{v}p"),
    };
    add(res_label, res_pts);
    if q.direct {
        add("Direct link".into(), 10.0);
    }

    if q.dolby_vision && d.hdr == Some(true) && d.dolby_vision == Some(true) {
        add("Dolby Vision on HDR screen".into(), 3.0);
    } else if hdr10p && d.hdr == Some(true) {
        add("HDR10+ on HDR screen".into(), 2.5);
    } else if (q.hdr || q.dolby_vision) && d.hdr == Some(true) {
        add("HDR on HDR screen".into(), 2.0);
    }

    let tags = stream_tags(r);
    for t in &ctx.preferred_tags {
        if tags.iter().any(|st| st.eq_ignore_ascii_case(t)) {
            add(format!("Preferred tag {t}"), 3.0);
        }
    }
    if let Some(src) = &q.source {
        if let Some(&idx) = preferred_group_idx.get(&group_key(src)) {
            let pts = PREFERRED_GROUP_WEIGHTS[idx.min(PREFERRED_GROUP_WEIGHTS.len() - 1)];
            add(format!("Preferred group {src}"), pts);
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

/// Episodes sorted in playback order (regular seasons ascending, specials `0` last).
pub fn ordered_episodes(meta: &Meta) -> Vec<&Video> {
    let mut eps: Vec<&Video> = meta.videos.iter().collect();
    eps.sort_by_key(|v| (v.season == 0, v.season, v.episode));
    eps
}

/// Next episode after `video_id`, crossing season boundaries; specials stay within specials.
pub fn next_video<'a>(meta: &'a Meta, video_id: &str) -> Option<&'a Video> {
    let eps = ordered_episodes(meta);
    let idx = eps.iter().position(|v| v.id == video_id)?;
    let current = eps[idx];
    eps[idx + 1..].iter().copied().find(|v| if current.season == 0 { v.season == 0 } else { v.season != 0 })
}

/// Previous episode before `video_id`; specials stay within specials.
pub fn previous_video<'a>(meta: &'a Meta, video_id: &str) -> Option<&'a Video> {
    let eps = ordered_episodes(meta);
    let idx = eps.iter().position(|v| v.id == video_id)?;
    let current = eps[idx];
    eps[..idx].iter().rev().copied().find(|v| if current.season == 0 { v.season == 0 } else { v.season != 0 })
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
        let movie_p = progress.iter().find(|p| p.video_id == meta_id);
        let resume_at = movie_p
            .filter(|p| p.position > 30.0 && p.duration > 0.0 && (p.position / p.duration) < watched_fraction)
            .map(|p| p.position);
        let label = match resume_at {
            Some(secs) => format!("Resume · {}", format_time(secs)),
            None => "Play".to_owned(),
        };
        return PlayTarget {
            video_id: meta_id.to_owned(),
            season: None,
            episode: None,
            episode_title: None,
            resume_at,
            kind: if resume_at.is_some() { UpNextKind::Resume } else { UpNextKind::Start },
            label,
        };
    }

    let Some(meta) = meta else {
        return PlayTarget {
            video_id: meta_id.to_owned(),
            season: None,
            episode: None,
            episode_title: None,
            resume_at: None,
            kind: UpNextKind::Start,
            label: "Play".to_owned(),
        };
    };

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
                UpNextKind::Start => {
                    if v.season == 1 && v.episode == 1 {
                        "Play First Episode".to_owned()
                    } else {
                        format!("Play {code}")
                    }
                }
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
        None => PlayTarget {
            video_id: meta_id.to_owned(),
            season: None,
            episode: None,
            episode_title: None,
            resume_at: None,
            kind: UpNextKind::Start,
            label: "Play".to_owned(),
        },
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
    use polar_addon::{Stream, StreamQuality};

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

        // Mid-episode resumes S1E1.
        let p_mid = Progress {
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
            position: 400.0,
            duration: 1200.0,
            updated_at: 100,
        };
        let res = play_target("series", "tt0000010", Some(&meta), &[p_mid], 0.92);
        assert_eq!(res.kind, UpNextKind::Resume);
        assert_eq!(res.resume_at, Some(400.0));
        assert_eq!(res.label, "Resume S1E1");

        // Finished S1E1 advances to S2E1.
        let p_done = Progress {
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
            position: 1150.0,
            duration: 1200.0,
            updated_at: 200,
        };
        let next = play_target("series", "tt0000010", Some(&meta), &[p_done], 0.92);
        assert_eq!(next.kind, UpNextKind::Next);
        assert_eq!(next.video_id, "tt0000010:2:1");
        assert_eq!(next.label, "Play S2E1");
    }
}
