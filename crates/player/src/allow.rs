//! Allowlist of mpv commands and properties exposed to the webview.

use serde_json::Value;

pub const ALLOWED_COMMANDS: &[&str] =
    &["seek", "set", "get_property", "sub-add", "sub-step", "frame-step", "frame-back-step"];

pub const ALLOWED_PROPERTIES: &[&str] = &[
    "pause",
    "volume",
    "mute",
    "speed",
    "aid",
    "sid",
    "secondary-sid",
    "sub-text",
    "sub-ass-override",
    "sub-ass-style-overrides",
    "sub-font",
    "sub-scale",
    "sub-pos",
    "sub-color",
    "sub-border-size",
    "sub-border-color",
    "sub-border-style",
    "sub-shadow-offset",
    "sub-back-color",
    "sub-delay",
    "audio-delay",
    "panscan",
    "brightness",
    "contrast",
    "saturation",
    "gamma",
    "ab-loop-a",
    "ab-loop-b",
];

pub const READ_ONLY_PROPERTIES: &[&str] = &[
    "osd-dimensions",
    "sub-font-size",
    "sub-margin-x",
    "sub-margin-y",
    "sub-scale-by-window",
    "sub-scale-with-window",
    "sub-use-margins",
    "sub-ass-extradata",
    "time-pos",
    "container-fps",
    "estimated-vf-fps",
    "file-format",
    "video-codec",
    "video-params",
    "video-params/w",
    "video-params/h",
    "video-bitrate",
    "audio-codec-name",
    "audio-params",
    "audio-bitrate",
    "cache-speed",
    "cache-duration",
    "demuxer-cache-duration",
    "demuxer-cache-idle",
    "frame-drop-count",
    "decoder-frame-drop-count",
    "hwdec-current",
];

pub fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

pub fn check_command(args: &[Value]) -> Result<(), String> {
    let name = args.first().and_then(Value::as_str).ok_or("missing mpv command")?;
    if !ALLOWED_COMMANDS.contains(&name) {
        return Err(format!("mpv command `{name}` isn't allowed"));
    }
    match name {
        "set" => check_property(args.get(1).and_then(Value::as_str).unwrap_or_default()),
        "get_property" => check_readable(args.get(1).and_then(Value::as_str).unwrap_or_default()),
        "sub-add" => match args.get(1).and_then(Value::as_str) {
            Some(url) if is_web_url(url) => Ok(()),
            _ => Err("subtitles must be an http(s) URL".into()),
        },
        "frame-step" => match &args[1..] {
            [] => Ok(()),
            [n, flag] if matches!(n.as_i64(), Some(-1 | 1)) && flag.as_str() == Some("seek") => Ok(()),
            _ => Err("frame-step takes one frame, by seek".into()),
        },
        "sub-step" => match &args[1..] {
            [n] if matches!(n.as_i64(), Some(-1 | 1)) => Ok(()),
            _ => Err("sub-step moves one line".into()),
        },
        "frame-back-step" if args.len() == 1 => Ok(()),
        "frame-back-step" => Err("frame-back-step takes no arguments".into()),
        _ => Ok(()),
    }
}

pub fn check_property(name: &str) -> Result<(), String> {
    if ALLOWED_PROPERTIES.contains(&name) {
        Ok(())
    } else {
        Err(format!("mpv property `{name}` isn't allowed"))
    }
}

pub fn check_readable(name: &str) -> Result<(), String> {
    if READ_ONLY_PROPERTIES.contains(&name) {
        Ok(())
    } else {
        check_property(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fill_and_styled_subtitles_reach_mpv() {
        assert!(check_property("panscan").is_ok());
        assert!(check_command(&[json!("set"), json!("panscan"), json!(1)]).is_ok());
        assert!(check_property("sub-ass-style-overrides").is_ok());
        assert!(check_command(&[json!("get_property"), json!("sub-ass-extradata")]).is_ok());
        assert!(check_command(&[json!("set"), json!("sub-ass-extradata"), json!("x")]).is_err());
    }

    #[test]
    fn only_player_commands_pass() {
        for ok in [
            vec![json!("seek"), json!(10), json!("absolute+keyframes")],
            vec![json!("set"), json!("sub-border-style"), json!("opaque-box")],
            vec![json!("set"), json!("secondary-sid"), json!(3)],
            vec![json!("sub-add"), json!("https://x/s.srt"), json!("select")],
            vec![json!("get_property"), json!("osd-dimensions")],
            vec![json!("get_property"), json!("sub-margin-y")],
            vec![json!("get_property"), json!("container-fps")],
            vec![json!("get_property"), json!("cache-speed")],
            vec![json!("frame-step"), json!(1), json!("seek")],
            vec![json!("frame-step"), json!(-1), json!("seek")],
            vec![json!("frame-step")],
            vec![json!("frame-back-step")],
            vec![json!("sub-step"), json!(1)],
            vec![json!("sub-step"), json!(-1)],
        ] {
            assert!(check_command(&ok).is_ok(), "{ok:?}");
        }
        for bad in [
            vec![],
            vec![json!("run"), json!("cmd.exe")],
            vec![json!("load-script"), json!("C:/x.lua")],
            vec![json!("set"), json!("input-ipc-server"), json!("x")],
            vec![json!("sub-add"), json!("C:/secret.txt")],
            vec![json!("sub-add"), json!(" https://x/s.srt")],
            vec![json!("set"), json!("sub-margin-y"), json!(0)],
            vec![json!("get_property"), json!("screenshot-directory")],
            vec![json!("frame-step"), json!(100000), json!("play")],
            vec![json!("frame-back-step"), json!(5)],
            vec![json!("sub-step"), json!(40)],
            vec![json!("sub-step"), json!(1), json!("secondary")],
            vec![json!("set"), json!("cache-speed"), json!(0)],
            vec![json!("set"), json!("time-pos"), json!(0)],
        ] {
            assert!(check_command(&bad).is_err(), "{bad:?}");
        }
        for prop in ["brightness", "contrast", "saturation", "gamma", "ab-loop-a", "ab-loop-b"] {
            assert!(check_property(prop).is_ok(), "{prop}");
            assert!(check_command(&[json!("set"), json!(prop), json!(0)]).is_ok(), "{prop}");
            assert!(check_command(&[json!("get_property"), json!(prop)]).is_ok(), "{prop}");
        }
        assert!(check_property("screenshot-directory").is_err());
        for prop in [
            "file-format",
            "video-codec",
            "video-params",
            "video-params/w",
            "video-params/h",
            "video-bitrate",
            "audio-codec-name",
            "audio-params",
            "audio-bitrate",
            "cache-duration",
            "demuxer-cache-duration",
            "demuxer-cache-idle",
            "frame-drop-count",
            "decoder-frame-drop-count",
            "hwdec-current",
        ] {
            assert!(check_command(&[json!("get_property"), json!(prop)]).is_ok(), "{prop}");
            assert!(check_command(&[json!("set"), json!(prop), json!("x")]).is_err(), "{prop}");
            assert!(check_property(prop).is_err(), "{prop}");
        }
        assert!(!is_web_url("file:///C:/x.mkv") && is_web_url("HTTP://127.0.0.1:8080/a.mkv"));
        assert!(!is_web_url(" https://x/s.srt") && !is_web_url("\nhttp://x/a.mkv"));
    }
}
