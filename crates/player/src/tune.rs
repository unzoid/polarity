//! Device-level picture and sound options, mapped to safe mpv presets.

use crate::crop::CROPDETECT;
use crate::sampler::Sampling;

#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tune {
    pub dialogue_boost: bool,
    pub volume_leveling: bool,
    #[serde(default)]
    pub drc_profile: DrcProfile,
    pub hwdec: bool,
    #[serde(default)]
    pub deband: DebandMode,
    pub buffer: BufferSize,
    #[serde(default)]
    pub autocrop: bool,
    #[serde(default = "on")]
    pub lookahead: bool,
    #[serde(default)]
    pub every_frame: bool,
    #[serde(default)]
    pub passthrough: bool,
    #[serde(default)]
    pub hdr: HdrOutput,
    #[serde(default)]
    pub sub_hdr: SubtitleHdr,
    #[serde(default)]
    pub frame_rate_match: FrameRateMatch,
    #[serde(default)]
    pub audio_channels: u8,
    #[serde(default)]
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DrcProfile {
    Pure,
    #[default]
    LivingRoom,
    LateNight,
}

/// Debanding mode; accepts legacy booleans (`false`/`true`) and `"off"`/`"auto"`/`"on"`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DebandMode {
    #[default]
    Off,
    Auto,
    On,
}

impl DebandMode {
    pub fn mpv_deband(self) -> &'static str {
        match self {
            DebandMode::On => "yes",
            DebandMode::Off | DebandMode::Auto => "no",
        }
    }

    pub fn is_auto(self) -> bool {
        matches!(self, DebandMode::Auto)
    }
}

impl<'de> serde::Deserialize<'de> for DebandMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Str(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Bool(v) => Ok(if v { DebandMode::On } else { DebandMode::Off }),
            Raw::Str(s) => match s.as_str() {
                "off" => Ok(DebandMode::Off),
                "auto" => Ok(DebandMode::Auto),
                "on" => Ok(DebandMode::On),
                other => Err(serde::de::Error::unknown_variant(other, &["off", "auto", "on"])),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameRateMatch {
    #[default]
    Off,
    Seamless,
    Always,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleHdr {
    #[default]
    Auto,
    Sdr,
    Dim,
}

impl SubtitleHdr {
    pub fn peak(self) -> serde_json::Value {
        match self {
            SubtitleHdr::Auto => "auto".into(),
            SubtitleHdr::Sdr => "sdr".into(),
            SubtitleHdr::Dim => 100.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HdrOutput {
    #[default]
    Auto,
    Screen,
    Sdr,
}

impl HdrOutput {
    pub fn colorspace_hint(self) -> &'static str {
        match self {
            HdrOutput::Auto => "auto",
            HdrOutput::Screen => "yes",
            HdrOutput::Sdr => "no",
        }
    }

    pub fn tone_mapping_props(self) -> &'static [(&'static str, &'static str)] {
        match self {
            HdrOutput::Sdr => &[("hdr-compute-peak", "auto"), ("tone-mapping", "spline")],
            HdrOutput::Auto | HdrOutput::Screen => &[("hdr-compute-peak", "no"), ("tone-mapping", "auto")],
        }
    }
}

pub const PASSTHROUGH_CODECS: &str = "ac3,eac3,dts,dts-hd,truehd";

fn on() -> bool {
    true
}

const SMALL_MEMORY: bool = cfg!(any(target_os = "android", target_os = "ios"));
const FRAMES_IN_MEMORY: bool = cfg!(any(target_os = "macos", target_os = "ios"));

/// iOS launch args: bounded cache, Core Audio, system TLS, 8-bit NV12 VideoToolbox copy-back.
pub const IOS_ARGS: &[&str] = &[
    "--demuxer-max-bytes=64MiB",
    "--demuxer-max-back-bytes=16MiB",
    "--ao=audiounit",
    "--tls-verify=yes",
    "--hwdec-image-format=nv12",
    "--hwdec=videotoolbox-copy",
];

#[derive(Debug, Clone, Copy, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum BufferSize {
    Small,
    Normal,
    Large,
}

impl Default for Tune {
    fn default() -> Self {
        Self {
            dialogue_boost: false,
            volume_leveling: false,
            drc_profile: DrcProfile::LivingRoom,
            hwdec: true,
            deband: DebandMode::Off,
            buffer: BufferSize::Normal,
            autocrop: false,
            lookahead: true,
            every_frame: false,
            passthrough: false,
            hdr: HdrOutput::Auto,
            sub_hdr: SubtitleHdr::Auto,
            frame_rate_match: FrameRateMatch::Off,
            audio_channels: 0,
            fullscreen: false,
        }
    }
}

impl Tune {
    pub fn spdif(&self) -> &'static str {
        if self.passthrough {
            PASSTHROUGH_CODECS
        } else {
            ""
        }
    }

    pub fn drc_scale(&self) -> &'static str {
        match (self.passthrough, self.drc_profile, self.volume_leveling) {
            (true, _, _) => "",
            (false, DrcProfile::LateNight, _) => "drc_scale=1",
            (false, DrcProfile::LivingRoom, true) => "drc_scale=0.5",
            (false, DrcProfile::Pure | DrcProfile::LivingRoom, _) => "drc_scale=0",
        }
    }

    pub fn audio_filters(&self) -> String {
        if self.passthrough {
            return String::new();
        }
        let mut chain: Vec<&str> = Vec::new();
        if self.dialogue_boost {
            chain.push(if matches!(self.audio_channels, 1 | 2) {
                "lavfi=[highpass=f=100,equalizer=f=2500:t=q:w=1.2:g=4,alimiter=limit=0.95]"
            } else {
                "lavfi=[pan=stereo|FL<FC+0.30*FL+0.30*BL+0.30*SL|FR<FC+0.30*FR+0.30*BR+0.30*SR]"
            });
        }
        if matches!(
            (self.drc_profile, self.volume_leveling),
            (DrcProfile::LateNight, _) | (DrcProfile::LivingRoom, true)
        ) {
            chain.push("lavfi=[dynaudnorm=f=250:g=31:p=0.85:m=4:r=0.5:b=1]");
        }
        chain.join(",")
    }

    pub fn frame_rate_props(&self) -> &'static [(&'static str, &'static str)] {
        if self.fullscreen && !self.passthrough && self.frame_rate_match != FrameRateMatch::Off {
            &[("video-sync", "display-resample"), ("interpolation", "yes"), ("tscale", "oversample")]
        } else {
            &[("video-sync", "audio"), ("interpolation", "no")]
        }
    }

    pub fn cropdetect(&self) -> bool {
        self.cropdetect_on(FRAMES_IN_MEMORY)
    }

    fn cropdetect_on(&self, frames_in_memory: bool) -> bool {
        self.autocrop && !frames_in_memory
    }

    pub fn sampling(&self) -> Sampling {
        if FRAMES_IN_MEMORY {
            Sampling::EveryFrame
        } else if self.every_frame {
            Sampling::EveryFrameAndCropdetect
        } else {
            Sampling::AroundChanges
        }
    }

    pub fn hwdec_mode(&self) -> &'static str {
        self.hwdec_with(self.cropdetect())
    }

    fn hwdec_with(&self, cropdetect: bool) -> &'static str {
        match (self.hwdec, cropdetect) {
            (false, _) => "no",
            (true, false) => "auto-safe",
            (true, true) => "auto-copy-safe",
        }
    }

    pub fn cache(&self) -> (u32, &'static str) {
        self.cache_with(SMALL_MEMORY)
    }

    /// Demuxer hysteresis (seconds) sized strictly below both `cache-secs` and
    /// high-bitrate byte-cap duration so mpv never drains the cache to 0 s before
    /// resuming reads.
    pub fn cache_hysteresis_secs(&self) -> u32 {
        self.cache_hysteresis_with(SMALL_MEMORY)
    }
    fn cache_with(&self, small_memory: bool) -> (u32, &'static str) {
        let (secs, (desk, mob)) = match self.buffer {
            BufferSize::Small => (30, ("64MiB", "32MiB")),
            BufferSize::Normal => (90, ("192MiB", "64MiB")),
            BufferSize::Large => (300, ("768MiB", "128MiB")),
        };
        (secs, if small_memory { mob } else { desk })
    }

    fn cache_hysteresis_with(&self, small_memory: bool) -> u32 {
        match (self.buffer, small_memory) {
            (BufferSize::Small, false) => 5,
            (BufferSize::Normal, false) => 10,
            (BufferSize::Large, false) => 15,
            (BufferSize::Small, true) => 4,
            (BufferSize::Normal, true) => 5,
            (BufferSize::Large, true) => 8,
        }
    }
    pub fn android_hwdec(&self) -> &'static str {
        match self.hwdec_with(self.cropdetect_on(false)) {
            "auto-safe" => "mediacodec,mediacodec-copy",
            "auto-copy-safe" => "mediacodec-copy",
            other => other,
        }
    }

    pub fn ios_hwdec(&self) -> &'static str {
        if self.hwdec {
            "videotoolbox-copy"
        } else {
            "no"
        }
    }

    /// Universally supported mpv CLI flags representing `self`, applied at cold start so
    /// the first playback needs zero extra `apply_tune` IPC round-trips.
    pub fn launch_args(&self, android: bool) -> Vec<String> {
        let hwdec = if android { self.android_hwdec() } else { self.hwdec_mode() };
        let (secs, bytes) = self.cache_with(android || SMALL_MEMORY);
        let hyst = self.cache_hysteresis_with(android || SMALL_MEMORY);
        let mut args = vec![
            format!("--hwdec={hwdec}"),
            format!("--cache-secs={secs}"),
            format!("--demuxer-max-bytes={bytes}"),
            format!("--demuxer-hysteresis-secs={hyst}"),
        ];
        let af = self.audio_filters();
        if !af.is_empty() {
            args.push(format!("--af={af}"));
        }
        let drc = self.drc_scale();
        if !drc.is_empty() {
            args.push(format!("--ad-lavc-o={drc}"));
        }
        if self.cropdetect_on(if android { false } else { FRAMES_IN_MEMORY }) {
            args.push(format!("--vf-add={CROPDETECT}"));
        }
        if self.autocrop {
            args.push("--sub-ass-force-margins=yes".into());
            args.push("--sub-ass-scale-with-window=yes".into());
        }
        if self.deband == DebandMode::On {
            args.push("--deband=yes".into());
        }
        let spdif = self.spdif();
        if !spdif.is_empty() {
            args.push(format!("--audio-spdif={spdif}"));
        }
        if self.fullscreen && !self.passthrough && self.frame_rate_match != FrameRateMatch::Off {
            for &(prop, val) in self.frame_rate_props() {
                args.push(format!("--{prop}={val}"));
            }
        }
        args
    }

    /// Newer/best-effort mpv CLI flags (HDR target hints, tone mapping, subtitle HDR peak).
    /// Passed alongside `MODERN_ARGS` and omitted if an older mpv binary on PATH rejects them.
    pub fn modern_launch_args(&self) -> Vec<String> {
        let mut args = vec![format!("--target-colorspace-hint={}", self.hdr.colorspace_hint())];
        for &(prop, val) in self.hdr.tone_mapping_props() {
            args.push(format!("--{prop}={val}"));
        }
        if self.sub_hdr != SubtitleHdr::Auto {
            let peak = match self.sub_hdr {
                SubtitleHdr::Auto => "auto",
                SubtitleHdr::Sdr => "sdr",
                SubtitleHdr::Dim => "100",
            };
            args.push(format!("--sub-hdr-peak={peak}"));
        }
        args
    }

    /// The effective [`Tune`] active in mpv immediately after launch with `launch_args`
    /// (and `modern_launch_args` when `modern` is true).
    pub fn applied_at_launch(&self, modern: bool) -> Tune {
        if modern {
            *self
        } else {
            Tune { hdr: HdrOutput::Auto, sub_hdr: SubtitleHdr::Auto, ..*self }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(extra: &str) -> Result<Tune, serde_json::Error> {
        let base = r#"{"dialogueBoost":false,"volumeLeveling":false,"hwdec":true,"buffer":"normal""#;
        serde_json::from_str(&format!("{base}{extra}}}"))
    }

    #[test]
    fn audio_filters_and_drc_profiles() {
        let t = Tune { dialogue_boost: true, volume_leveling: true, buffer: BufferSize::Large, ..Tune::default() };
        assert!(
            t.audio_filters().starts_with("lavfi=[pan=stereo") && t.audio_filters().contains("dynaudnorm=f=250:g=31")
        );
        assert_eq!(Tune { dialogue_boost: false, volume_leveling: false, ..t }.audio_filters(), "");
        assert_eq!(t.cache_with(false), (300, "768MiB"));

        let stereo = Tune { dialogue_boost: true, audio_channels: 2, ..Tune::default() }.audio_filters();
        assert!(stereo.contains("equalizer=f=2500") && stereo.contains("alimiter") && !stereo.contains("pan=stereo"));
        assert!(Tune { dialogue_boost: true, audio_channels: 6, ..Tune::default() }
            .audio_filters()
            .starts_with("lavfi=[pan=stereo"));

        let pt = Tune {
            dialogue_boost: true,
            volume_leveling: true,
            drc_profile: DrcProfile::LateNight,
            passthrough: true,
            ..Tune::default()
        };
        assert_eq!((pt.audio_filters().as_str(), pt.drc_scale()), ("", ""));
        let pure = Tune { volume_leveling: true, drc_profile: DrcProfile::Pure, ..Tune::default() };
        assert_eq!((pure.audio_filters().as_str(), pure.drc_scale()), ("", "drc_scale=0"));
        let night = Tune { drc_profile: DrcProfile::LateNight, ..Tune::default() };
        assert!(
            night.audio_filters().contains("dynaudnorm=f=250:g=31:p=0.85:m=4:r=0.5:b=1")
                && night.drc_scale() == "drc_scale=1"
        );
    }

    #[test]
    fn json_presets_deband_hdr_sub_hdr_and_lookahead() {
        for (raw, want, mpv, auto) in [
            ("false", DebandMode::Off, "no", false),
            ("true", DebandMode::On, "yes", false),
            (r#""auto""#, DebandMode::Auto, "no", true),
            (r#""on""#, DebandMode::On, "yes", false),
        ] {
            let d = parse(&format!(r#","deband":{raw}"#)).unwrap().deband;
            assert_eq!((d, d.mpv_deband(), d.is_auto()), (want, mpv, auto));
        }
        let t = parse(r#","deband":false"#).unwrap();
        assert_eq!((t.spdif(), t.hdr, t.sub_hdr.peak()), ("", HdrOutput::Auto, "auto".into()));
        let on = parse(r#","deband":false,"passthrough":true,"hdr":"sdr","subHdr":"dim""#).unwrap();
        assert_eq!((on.spdif(), on.hdr.colorspace_hint(), on.sub_hdr.peak()), (PASSTHROUGH_CODECS, "no", 100.into()));
        assert_eq!((HdrOutput::Screen.colorspace_hint(), SubtitleHdr::Sdr.peak()), ("yes", "sdr".into()));
        assert!(parse(r#","deband":false,"hdr":"--script=x""#).is_err());
        assert!(parse(r#","deband":false,"subHdr":5000"#).is_err());
        let ac = parse(r#","deband":false,"autocrop":true"#).unwrap();
        assert!(ac.lookahead && !ac.every_frame);
        assert!(!parse(r#","deband":false,"autocrop":true,"lookahead":false"#).unwrap().lookahead);
    }

    #[test]
    fn hdr_tone_mapping_frame_rate_match_and_mobile_cache() {
        assert_eq!(HdrOutput::Sdr.tone_mapping_props(), &[("hdr-compute-peak", "auto"), ("tone-mapping", "spline")]);
        assert_eq!(HdrOutput::Auto.tone_mapping_props(), &[("hdr-compute-peak", "no"), ("tone-mapping", "auto")]);
        let off = &[("video-sync", "audio"), ("interpolation", "no")][..];
        let on = &[("video-sync", "display-resample"), ("interpolation", "yes"), ("tscale", "oversample")][..];
        for (t, want) in [
            (Tune { frame_rate_match: FrameRateMatch::Seamless, fullscreen: false, ..Tune::default() }, off),
            (
                Tune {
                    frame_rate_match: FrameRateMatch::Always,
                    fullscreen: true,
                    passthrough: true,
                    ..Tune::default()
                },
                off,
            ),
            (Tune { frame_rate_match: FrameRateMatch::Seamless, fullscreen: true, ..Tune::default() }, on),
        ] {
            assert_eq!(t.frame_rate_props(), want);
        }
        for (buffer, want) in [
            (BufferSize::Normal, (90, "64MiB")),
            (BufferSize::Small, (30, "32MiB")),
            (BufferSize::Large, (300, "128MiB")),
        ] {
            assert_eq!(Tune { buffer, ..Tune::default() }.cache_with(true), want);
        }
        assert!(IOS_ARGS.contains(&"--demuxer-max-bytes=64MiB"));
        for small_memory in [false, true] {
            for buffer in [BufferSize::Small, BufferSize::Normal, BufferSize::Large] {
                let tune = Tune { buffer, ..Tune::default() };
                let (secs, _) = tune.cache_with(small_memory);
                let hyst = tune.cache_hysteresis_with(small_memory);
                assert!(hyst > 0 && hyst * 4 <= secs, "hysteresis {hyst} too large for {secs}s ({buffer:?})");
            }
        }
    }

    #[test]
    fn hwdec_sampling_and_mobile_platform_args() {
        let on = Tune { autocrop: true, ..Tune::default() };
        let every = Tune { every_frame: true, ..on };
        assert!(!Tune { autocrop: false, ..on }.cropdetect());
        assert!(!on.cropdetect_on(true) && on.cropdetect_on(false));
        assert_eq!(on.hwdec_with(on.cropdetect_on(true)), "auto-safe");
        if FRAMES_IN_MEMORY {
            for t in [on, every] {
                assert_eq!((t.cropdetect(), t.sampling(), t.hwdec_mode()), (false, Sampling::EveryFrame, "auto-safe"));
            }
        } else {
            assert_eq!(
                (on.cropdetect(), on.hwdec_mode(), on.sampling()),
                (true, "auto-copy-safe", Sampling::AroundChanges)
            );
            assert_eq!(
                (every.cropdetect(), every.hwdec_mode(), every.sampling()),
                (true, "auto-copy-safe", Sampling::EveryFrameAndCropdetect)
            );
        }

        let def = Tune::default();
        for (t, want) in [
            (def, "mediacodec,mediacodec-copy"),
            (on, "mediacodec-copy"),
            (every, "mediacodec-copy"),
            (Tune { hwdec: false, ..def }, "no"),
        ] {
            assert_eq!(t.android_hwdec(), want);
        }
        assert!(IOS_ARGS.contains(&"--hwdec-image-format=nv12") && IOS_ARGS.contains(&"--ao=audiounit"));
        assert_eq!(def.ios_hwdec(), "videotoolbox-copy");
        assert!(IOS_ARGS.contains(&format!("--hwdec={}", def.ios_hwdec()).as_str()));
        assert_eq!((on.ios_hwdec(), Tune { hwdec: false, ..def }.ios_hwdec()), ("videotoolbox-copy", "no"));
    }

    #[test]
    fn launch_args_cover_full_desired_tune_without_extra_ipc() {
        let full = Tune {
            dialogue_boost: true,
            volume_leveling: true,
            drc_profile: DrcProfile::LateNight,
            hwdec: true,
            deband: DebandMode::On,
            buffer: BufferSize::Large,
            autocrop: true,
            lookahead: true,
            every_frame: false,
            passthrough: false,
            hdr: HdrOutput::Sdr,
            sub_hdr: SubtitleHdr::Dim,
            frame_rate_match: FrameRateMatch::Seamless,
            audio_channels: 2,
            fullscreen: true,
        };
        let base = full.launch_args(false);
        assert!(base.iter().any(|a| a == "--cache-secs=300"));
        assert!(base.iter().any(|a| a.starts_with("--af=")));
        assert!(base.iter().any(|a| a == "--ad-lavc-o=drc_scale=1"));
        assert!(base.iter().any(|a| a == "--sub-ass-force-margins=yes"));
        assert!(base.iter().any(|a| a == "--sub-ass-scale-with-window=yes"));
        assert!(base.iter().any(|a| a == "--deband=yes"));
        assert!(base.iter().any(|a| a == "--video-sync=display-resample"));
        assert!(base.iter().any(|a| a == "--interpolation=yes"));
        assert!(base.iter().any(|a| a == "--tscale=oversample"));

        let modern = full.modern_launch_args();
        assert!(modern.iter().any(|a| a == "--target-colorspace-hint=no"));
        assert!(modern.iter().any(|a| a == "--hdr-compute-peak=auto"));
        assert!(modern.iter().any(|a| a == "--tone-mapping=spline"));
        assert!(modern.iter().any(|a| a == "--sub-hdr-peak=100"));

        assert_eq!(full.applied_at_launch(true), full);
        let fallback = full.applied_at_launch(false);
        assert_eq!(fallback.hdr, HdrOutput::Auto);
        assert_eq!(fallback.sub_hdr, SubtitleHdr::Auto);
        assert_eq!(fallback.deband, DebandMode::On);
        assert_eq!(fallback.frame_rate_match, FrameRateMatch::Seamless);

        // Default Living Room and Pure always emit `--ad-lavc-o=drc_scale=0`; passthrough omits it.
        let def = Tune::default();
        assert!(def.launch_args(false).iter().any(|a| a == "--ad-lavc-o=drc_scale=0"));
        let pure = Tune { drc_profile: DrcProfile::Pure, ..def };
        assert!(pure.launch_args(false).iter().any(|a| a == "--ad-lavc-o=drc_scale=0"));
        let pt = Tune { passthrough: true, ..def };
        assert!(!pt.launch_args(false).iter().any(|a| a.starts_with("--ad-lavc-o=")));

        // Default HDR ("Auto") emits `--target-colorspace-hint=auto` and tone-mapping props at launch.
        let def_modern = def.modern_launch_args();
        assert!(def_modern.iter().any(|a| a == "--target-colorspace-hint=auto"));
        assert!(def_modern.iter().any(|a| a == "--hdr-compute-peak=no"));
        assert!(def_modern.iter().any(|a| a == "--tone-mapping=auto"));
    }
}
