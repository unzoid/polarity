//! Apple `AVPlayer` fMP4 HLS playlist descriptor (`master.m3u8` + `media.m3u8`).
//!
//! Generates RFC 8216 / Apple HLS Authoring Specification compliant `#EXT-X-VERSION:7`
//! playlists for serving remuxed fragmented MP4 (`ftyp` + `moov` init map and `moof` + `mdat`
//! fragments) over the local [`crate::relay::MediaRelay`] to Apple `AVPlayer`, unlocking native
//! Dolby Vision, HDR10, HLG, Dolby Atmos (E-AC-3 JOC), AirPlay, and Picture-in-Picture.

use std::fmt::Write as _;

/// Standard MIME type for HLS playlists (RFC 8216 §4).
pub const HLS_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl";

/// Dynamic range signaling for `#EXT-X-STREAM-INF` `VIDEO-RANGE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoRange {
    /// Standard Dynamic Range (BT.709).
    #[default]
    Sdr,
    /// Perceptual Quantizer (ST 2084): HDR10, HDR10+, and Dolby Vision.
    Pq,
    /// Hybrid Log-Gamma (BT.2100 HLG).
    Hlg,
}

impl VideoRange {
    pub const fn as_hls_tag(self) -> &'static str {
        match self {
            VideoRange::Sdr => "SDR",
            VideoRange::Pq => "PQ",
            VideoRange::Hlg => "HLG",
        }
    }
}

/// Well-known RFC 6381 / Apple HLS codec strings for fMP4 playback in `AVPlayer`.
pub mod codecs {
    /// H.264 High Profile Level 4.0 (1080p SDR).
    pub const H264_HIGH_40: &str = "avc1.640028";
    /// H.264 High Profile Level 5.1 (4K SDR).
    pub const H264_HIGH_51: &str = "avc1.640033";
    /// HEVC Main Profile Level 5.0 (4K SDR, `hvc1` box required by Apple AVPlayer).
    pub const HEVC_SDR: &str = "hvc1.1.6.L150.90";
    /// HEVC Main 10 Profile Level 5.1 (4K HDR10, `hvc1` box required by Apple AVPlayer).
    pub const HEVC_HDR10: &str = "hvc1.2.4.L153.B0";
    /// Dolby Vision Profile 5 Level 6 (4K 24fps, single-layer IPTPQc2).
    pub const DOLBY_VISION_P5: &str = "dvh1.05.06";
    /// Dolby Vision Profile 8.1 Level 6 (4K 24fps, HDR10 base-layer compatible).
    pub const DOLBY_VISION_P8_1: &str = "dvh1.08.06";
    /// Apple HLS `SUPPLEMENTAL-CODECS` value for Dolby Vision Profile 8.1 with HDR10 fallback.
    pub const DOLBY_VISION_P8_1_SUPPLEMENTAL: &str = "dvh1.08.06/db1p";
    /// AAC-LC stereo / multichannel.
    pub const AAC_LC: &str = "mp4a.40.2";
    /// Dolby Digital (AC-3).
    pub const AC3: &str = "ac-3";
    /// Dolby Digital Plus (E-AC-3) / Dolby Atmos (E-AC-3 JOC).
    pub const EAC3: &str = "ec-3";
    /// Apple Lossless (ALAC).
    pub const ALAC: &str = "alac";
    /// FLAC in ISO BMFF (fMP4).
    pub const FLAC: &str = "fLaC";
}

/// Byte sub-range within an fMP4 file (`#EXT-X-BYTERANGE` / `#EXT-X-MAP:BYTERANGE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    pub offset: u64,
    pub length: u64,
}

impl ByteRange {
    pub const fn new(offset: u64, length: u64) -> Self {
        Self { offset, length }
    }

    pub fn format_hls(self) -> String {
        format!("{}@{}", self.length, self.offset)
    }
}

/// Initialization segment (`ftyp` + `moov`) referenced by `#EXT-X-MAP`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitMap {
    pub uri: String,
    pub byte_range: Option<ByteRange>,
}

impl InitMap {
    pub fn new(uri: impl Into<String>, byte_range: Option<ByteRange>) -> Self {
        Self { uri: uri.into(), byte_range }
    }
}

/// One fMP4 media fragment (`moof` + `mdat`) in a media playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSegment {
    pub uri: String,
    pub duration_secs: f64,
    pub byte_range: Option<ByteRange>,
    pub discontinuity: bool,
}

impl MediaSegment {
    pub fn new(uri: impl Into<String>, duration_secs: f64, byte_range: Option<ByteRange>) -> Self {
        Self { uri: uri.into(), duration_secs, byte_range, discontinuity: false }
    }
}

/// HLS media playlist type (`#EXT-X-PLAYLIST-TYPE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistType {
    /// Complete immutable playlist (`#EXT-X-PLAYLIST-TYPE:VOD` + `#EXT-X-ENDLIST`).
    Vod,
    /// Append-only playlist suitable while progressive remuxing is still writing segments.
    Event,
}

impl PlaylistType {
    pub const fn as_hls_tag(self) -> &'static str {
        match self {
            PlaylistType::Vod => "VOD",
            PlaylistType::Event => "EVENT",
        }
    }
}

/// Alternate audio rendition (`#EXT-X-MEDIA:TYPE=AUDIO,...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioRendition {
    pub group_id: String,
    pub name: String,
    pub language: Option<String>,
    pub default: bool,
    pub autoselect: bool,
    /// Channel descriptor per Apple HLS spec, e.g. `"2"`, `"6"`, or `"16/JOC"` for Dolby Atmos.
    pub channels: Option<String>,
    pub uri: Option<String>,
}

/// Subtitle rendition (`#EXT-X-MEDIA:TYPE=SUBTITLES,...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleRendition {
    pub group_id: String,
    pub name: String,
    pub language: Option<String>,
    pub default: bool,
    pub autoselect: bool,
    pub forced: bool,
    pub uri: String,
}

/// Video variant entry (`#EXT-X-STREAM-INF:...`) in a multivariant master playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantStream {
    pub uri: String,
    pub bandwidth: u64,
    pub average_bandwidth: Option<u64>,
    pub resolution: Option<(u32, u32)>,
    pub frame_rate: Option<f64>,
    pub codecs: Vec<String>,
    /// Optional `SUPPLEMENTAL-CODECS` (e.g. Dolby Vision Profile 8.1 `"dvh1.08.06/db1p"` over HDR10).
    pub supplemental_codecs: Option<String>,
    pub video_range: VideoRange,
    pub audio_group: Option<String>,
    pub subtitles_group: Option<String>,
}

impl VariantStream {
    /// Convenience builder for a Dolby Vision Profile 8.1 + HDR10 fallback fMP4 variant.
    pub fn dolby_vision_p8_1(
        uri: impl Into<String>,
        bandwidth: u64,
        resolution: (u32, u32),
        frame_rate: f64,
        audio_codec: Option<&str>,
    ) -> Self {
        let mut codecs = vec![codecs::HEVC_HDR10.to_owned()];
        if let Some(a) = audio_codec {
            codecs.push(a.to_owned());
        }
        Self {
            uri: uri.into(),
            bandwidth,
            average_bandwidth: None,
            resolution: Some(resolution),
            frame_rate: Some(frame_rate),
            codecs,
            supplemental_codecs: Some(codecs::DOLBY_VISION_P8_1_SUPPLEMENTAL.to_owned()),
            video_range: VideoRange::Pq,
            audio_group: None,
            subtitles_group: None,
        }
    }

    /// Convenience builder for a Dolby Vision Profile 5 fMP4 variant.
    pub fn dolby_vision_p5(
        uri: impl Into<String>,
        bandwidth: u64,
        resolution: (u32, u32),
        frame_rate: f64,
        audio_codec: Option<&str>,
    ) -> Self {
        let mut codecs = vec![codecs::DOLBY_VISION_P5.to_owned()];
        if let Some(a) = audio_codec {
            codecs.push(a.to_owned());
        }
        Self {
            uri: uri.into(),
            bandwidth,
            average_bandwidth: None,
            resolution: Some(resolution),
            frame_rate: Some(frame_rate),
            codecs,
            supplemental_codecs: None,
            video_range: VideoRange::Pq,
            audio_group: None,
            subtitles_group: None,
        }
    }

    /// Convenience builder for an HDR10 HEVC fMP4 variant.
    pub fn hdr10(
        uri: impl Into<String>,
        bandwidth: u64,
        resolution: (u32, u32),
        frame_rate: f64,
        audio_codec: Option<&str>,
    ) -> Self {
        let mut codecs = vec![codecs::HEVC_HDR10.to_owned()];
        if let Some(a) = audio_codec {
            codecs.push(a.to_owned());
        }
        Self {
            uri: uri.into(),
            bandwidth,
            average_bandwidth: None,
            resolution: Some(resolution),
            frame_rate: Some(frame_rate),
            codecs,
            supplemental_codecs: None,
            video_range: VideoRange::Pq,
            audio_group: None,
            subtitles_group: None,
        }
    }
}

/// Multivariant HLS master playlist (`master.m3u8`).
#[derive(Debug, Clone, PartialEq)]
pub struct MasterPlaylist {
    pub independent_segments: bool,
    pub audio: Vec<AudioRendition>,
    pub subtitles: Vec<SubtitleRendition>,
    pub variants: Vec<VariantStream>,
}

impl Default for MasterPlaylist {
    fn default() -> Self {
        Self { independent_segments: true, audio: Vec::new(), subtitles: Vec::new(), variants: Vec::new() }
    }
}

impl MasterPlaylist {
    pub fn new(variants: Vec<VariantStream>) -> Self {
        Self { variants, ..Self::default() }
    }

    /// Renders an RFC 8216 `#EXT-X-VERSION:7` multivariant playlist (`master.m3u8`).
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(512);
        out.push_str("#EXTM3U\n#EXT-X-VERSION:7\n");
        if self.independent_segments {
            out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        }

        for a in &self.audio {
            let _ = write!(
                out,
                "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"{}\",NAME=\"{}\"",
                sanitize_attr(&a.group_id),
                sanitize_attr(&a.name),
            );
            if let Some(lang) = &a.language {
                let _ = write!(out, ",LANGUAGE=\"{}\"", sanitize_attr(lang));
            }
            let _ = write!(out, ",DEFAULT={},AUTOSELECT={}", yes_no(a.default), yes_no(a.autoselect),);
            if let Some(ch) = &a.channels {
                let _ = write!(out, ",CHANNELS=\"{}\"", sanitize_attr(ch));
            }
            if let Some(uri) = &a.uri {
                let _ = write!(out, ",URI=\"{}\"", sanitize_attr(uri));
            }
            out.push('\n');
        }

        for s in &self.subtitles {
            let _ = write!(
                out,
                "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"{}\",NAME=\"{}\"",
                sanitize_attr(&s.group_id),
                sanitize_attr(&s.name),
            );
            if let Some(lang) = &s.language {
                let _ = write!(out, ",LANGUAGE=\"{}\"", sanitize_attr(lang));
            }
            let _ = writeln!(
                out,
                ",DEFAULT={},AUTOSELECT={},FORCED={},URI=\"{}\"",
                yes_no(s.default),
                yes_no(s.autoselect),
                yes_no(s.forced),
                sanitize_attr(&s.uri),
            );
        }

        for v in &self.variants {
            let _ = write!(out, "#EXT-X-STREAM-INF:BANDWIDTH={}", v.bandwidth.max(1));
            if let Some(avg) = v.average_bandwidth {
                let _ = write!(out, ",AVERAGE-BANDWIDTH={}", avg.max(1));
            }
            if let Some((w, h)) = v.resolution {
                let _ = write!(out, ",RESOLUTION={w}x{h}");
            }
            if let Some(fps) = v.frame_rate {
                if fps.is_finite() && fps > 0.0 {
                    let _ = write!(out, ",FRAME-RATE={fps:.3}");
                }
            }
            if !v.codecs.is_empty() {
                let joined: Vec<String> = v.codecs.iter().map(|c| sanitize_attr(c)).collect();
                let _ = write!(out, ",CODECS=\"{}\"", joined.join(","));
            }
            if let Some(supp) = &v.supplemental_codecs {
                let _ = write!(out, ",SUPPLEMENTAL-CODECS=\"{}\"", sanitize_attr(supp));
            }
            let _ = write!(out, ",VIDEO-RANGE={}", v.video_range.as_hls_tag());
            if let Some(audio) = &v.audio_group {
                let _ = write!(out, ",AUDIO=\"{}\"", sanitize_attr(audio));
            }
            if let Some(subs) = &v.subtitles_group {
                let _ = write!(out, ",SUBTITLES=\"{}\"", sanitize_attr(subs));
            }
            let _ = writeln!(out, "\n{}", sanitize_uri_line(&v.uri));
        }

        out
    }
}

/// Media playlist (`media.m3u8`) describing an fMP4 init segment and its media fragments.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaPlaylist {
    pub playlist_type: PlaylistType,
    pub media_sequence: u64,
    /// Explicit `#EXT-X-TARGETDURATION`. When `None`, computed as the rounded-up maximum segment duration.
    pub target_duration: Option<u64>,
    pub independent_segments: bool,
    pub init_map: InitMap,
    pub segments: Vec<MediaSegment>,
    /// Whether to emit `#EXT-X-ENDLIST`. Defaults to `true` for [`PlaylistType::Vod`] and `false` for [`PlaylistType::Event`].
    pub end_list: bool,
}

impl MediaPlaylist {
    /// Creates a VOD fMP4 media playlist (with `#EXT-X-ENDLIST`).
    pub fn vod(init_map: InitMap, segments: Vec<MediaSegment>) -> Self {
        Self {
            playlist_type: PlaylistType::Vod,
            media_sequence: 0,
            target_duration: None,
            independent_segments: true,
            init_map,
            segments,
            end_list: true,
        }
    }

    /// Creates an append-only EVENT fMP4 media playlist (for progressive remuxing).
    pub fn event(init_map: InitMap, target_duration: u64) -> Self {
        Self {
            playlist_type: PlaylistType::Event,
            media_sequence: 0,
            target_duration: Some(target_duration.max(1)),
            independent_segments: true,
            init_map,
            segments: Vec::new(),
            end_list: false,
        }
    }

    /// Appends a remuxed fMP4 fragment to an in-progress playlist.
    pub fn push_segment(&mut self, segment: MediaSegment) {
        self.segments.push(segment);
    }

    /// Marks an EVENT playlist as finished by emitting `#EXT-X-ENDLIST`.
    pub fn finalize(&mut self) {
        self.end_list = true;
    }

    /// Effective `#EXT-X-TARGETDURATION` (always `>= 1` and `>= ceil(seg.duration_secs)` for every segment).
    pub fn effective_target_duration(&self) -> u64 {
        let max_seg = self
            .segments
            .iter()
            .filter(|s| s.duration_secs.is_finite() && s.duration_secs > 0.0)
            .map(|s| s.duration_secs.ceil() as u64)
            .max()
            .unwrap_or(1);
        self.target_duration.unwrap_or(max_seg).max(max_seg).max(1)
    }

    /// Total duration of all segments in seconds.
    pub fn total_duration_secs(&self) -> f64 {
        self.segments
            .iter()
            .filter(|s| s.duration_secs.is_finite() && s.duration_secs > 0.0)
            .map(|s| s.duration_secs)
            .sum()
    }

    /// Renders an RFC 8216 `#EXT-X-VERSION:7` fMP4 media playlist (`media.m3u8`).
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(256 + self.segments.len() * 80);
        out.push_str("#EXTM3U\n#EXT-X-VERSION:7\n");
        let _ = writeln!(out, "#EXT-X-TARGETDURATION:{}", self.effective_target_duration());
        let _ = writeln!(out, "#EXT-X-MEDIA-SEQUENCE:{}", self.media_sequence);
        let _ = writeln!(out, "#EXT-X-PLAYLIST-TYPE:{}", self.playlist_type.as_hls_tag());
        if self.independent_segments {
            out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        }

        let _ = write!(out, "#EXT-X-MAP:URI=\"{}\"", sanitize_attr(&self.init_map.uri));
        if let Some(br) = self.init_map.byte_range {
            let _ = write!(out, ",BYTERANGE=\"{}\"", br.format_hls());
        }
        out.push('\n');

        for seg in &self.segments {
            if seg.discontinuity {
                out.push_str("#EXT-X-DISCONTINUITY\n");
            }
            let dur = if seg.duration_secs.is_finite() && seg.duration_secs > 0.0 { seg.duration_secs } else { 0.0 };
            let _ = writeln!(out, "#EXTINF:{dur:.6},");
            if let Some(br) = seg.byte_range {
                let _ = writeln!(out, "#EXT-X-BYTERANGE:{}", br.format_hls());
            }
            let _ = writeln!(out, "{}", sanitize_uri_line(&seg.uri));
        }

        if self.end_list {
            out.push_str("#EXT-X-ENDLIST\n");
        }

        out
    }
}

/// Paired master + media playlist descriptor ready to serve over [`crate::relay::MediaRelay`].
#[derive(Debug, Clone, PartialEq)]
pub struct HlsDescriptor {
    pub master: MasterPlaylist,
    pub media: MediaPlaylist,
}

impl HlsDescriptor {
    pub fn new(master: MasterPlaylist, media: MediaPlaylist) -> Self {
        Self { master, media }
    }

    pub fn render_master(&self) -> String {
        self.master.render()
    }

    pub fn render_media(&self) -> String {
        self.media.render()
    }
}

fn yes_no(b: bool) -> &'static str {
    if b {
        "YES"
    } else {
        "NO"
    }
}

/// Strips quotes and control characters so untrusted track names cannot break HLS tags.
fn sanitize_attr(raw: &str) -> String {
    raw.chars().filter(|&c| c != '"' && !c.is_control()).collect()
}

/// Strips CR/LF/control characters so a URI can never inject extra HLS directive lines.
fn sanitize_uri_line(raw: &str) -> String {
    raw.chars().filter(|&c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_dolby_vision_atmos_master_playlist_for_avplayer() {
        let mut variant =
            VariantStream::dolby_vision_p8_1("media.m3u8", 24_500_000, (3840, 2160), 23.976, Some(codecs::EAC3));
        variant.average_bandwidth = Some(18_200_000);
        variant.audio_group = Some("audio".into());
        variant.subtitles_group = Some("subs".into());

        let master = MasterPlaylist {
            independent_segments: true,
            audio: vec![AudioRendition {
                group_id: "audio".into(),
                name: "English (Atmos)".into(),
                language: Some("en".into()),
                default: true,
                autoselect: true,
                channels: Some("16/JOC".into()),
                uri: Some("audio-en.m3u8".into()),
            }],
            subtitles: vec![SubtitleRendition {
                group_id: "subs".into(),
                name: "English".into(),
                language: Some("en".into()),
                default: false,
                autoselect: true,
                forced: false,
                uri: "subs-en.m3u8".into(),
            }],
            variants: vec![variant],
        };

        let rendered = master.render();
        assert!(rendered.starts_with("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n"));
        assert!(rendered.contains("TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"English (Atmos)\",LANGUAGE=\"en\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"16/JOC\",URI=\"audio-en.m3u8\""));
        assert!(rendered.contains("TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=NO,AUTOSELECT=YES,FORCED=NO,URI=\"subs-en.m3u8\""));
        assert!(
            rendered.contains("BANDWIDTH=24500000,AVERAGE-BANDWIDTH=18200000,RESOLUTION=3840x2160,FRAME-RATE=23.976")
        );
        assert!(rendered.contains("CODECS=\"hvc1.2.4.L153.B0,ec-3\""));
        assert!(rendered.contains("SUPPLEMENTAL-CODECS=\"dvh1.08.06/db1p\""));
        assert!(rendered.contains("VIDEO-RANGE=PQ"));
        assert!(rendered.ends_with("\nmedia.m3u8\n"));
    }

    #[test]
    fn renders_vod_fmp4_media_playlist_with_init_map_and_byteranges() {
        let playlist = MediaPlaylist::vod(
            InitMap::new("stream.mp4", Some(ByteRange::new(0, 1420))),
            vec![
                MediaSegment::new("stream.mp4", 4.004, Some(ByteRange::new(1420, 2_500_000))),
                MediaSegment::new("stream.mp4", 3.960, Some(ByteRange::new(2_501_420, 2_100_000))),
            ],
        );

        let rendered = playlist.render();
        let expected = "\
#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:5
#EXT-X-MEDIA-SEQUENCE:0
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MAP:URI=\"stream.mp4\",BYTERANGE=\"1420@0\"
#EXTINF:4.004000,
#EXT-X-BYTERANGE:2500000@1420
stream.mp4
#EXTINF:3.960000,
#EXT-X-BYTERANGE:2100000@2501420
stream.mp4
#EXT-X-ENDLIST
";
        assert_eq!(rendered, expected);
        assert!((playlist.total_duration_secs() - 7.964).abs() < 1e-6);
    }

    #[test]
    fn event_playlist_grows_incrementally_and_finalizes_cleanly() {
        let mut playlist = MediaPlaylist::event(InitMap::new("init.mp4", None), 4);
        playlist.push_segment(MediaSegment::new("seg-0.m4s", 4.0, None));
        let live = playlist.render();
        assert!(live.contains("#EXT-X-PLAYLIST-TYPE:EVENT\n"));
        assert!(live.contains("#EXT-X-MAP:URI=\"init.mp4\"\n"));
        assert!(!live.contains("#EXT-X-ENDLIST"));

        let mut seg1 = MediaSegment::new("seg-1.m4s", 6.2, None);
        seg1.discontinuity = true;
        playlist.push_segment(seg1);
        playlist.finalize();

        let done = playlist.render();
        assert!(done.contains("#EXT-X-TARGETDURATION:7\n"));
        assert!(done.contains("#EXT-X-DISCONTINUITY\n#EXTINF:6.200000,\nseg-1.m4s\n"));
        assert!(done.ends_with("#EXT-X-ENDLIST\n"));
    }

    #[test]
    fn sanitizes_untrusted_metadata_against_hls_tag_injection() {
        let master = MasterPlaylist {
            independent_segments: true,
            audio: vec![AudioRendition {
                group_id: "a\"1".into(),
                name: "Track\r\n#EXT-X-INJECTED:1".into(),
                language: Some("en\n".into()),
                default: true,
                autoselect: true,
                channels: None,
                uri: None,
            }],
            subtitles: vec![],
            variants: vec![VariantStream::hdr10("media.m3u8\r\n#EXT-X-ENDLIST", 8_000_000, (1920, 1080), 24.0, None)],
        };
        let rendered = master.render();
        assert!(!rendered.lines().any(|l| l.starts_with("#EXT-X-INJECTED")), "{rendered}");
        assert!(!rendered.lines().any(|l| l.starts_with("#EXT-X-ENDLIST")), "{rendered}");
        assert!(rendered.contains("GROUP-ID=\"a1\""), "{rendered}");
        assert!(rendered.contains("VIDEO-RANGE=PQ"));
        assert!(rendered.contains("CODECS=\"hvc1.2.4.L153.B0\""));
    }
}
