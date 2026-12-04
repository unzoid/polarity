//! Formats one log line describing mpv's active decoder and colour pipeline.

use serde_json::Value;

pub const PROPERTIES: [&str; 3] = ["hwdec-current", "video-params", "video-out-params"];
const FIELDS: [&str; 6] = ["pixelformat", "hw-pixelformat", "colormatrix", "colorlevels", "primaries", "gamma"];

fn short(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(24).collect()
}

fn params(v: &Value) -> String {
    let parts: Vec<String> = FIELDS
        .iter()
        .filter_map(|f| {
            v.get(*f).and_then(Value::as_str).filter(|s| !s.is_empty()).map(|s| format!("{f}={}", short(s)))
        })
        .collect();
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(" ")
    }
}

pub fn describe(hwdec: &Value, decoded: &Value, drawn: &Value) -> String {
    let decoder = match hwdec.as_str() {
        Some("no") | Some("") | None => "software".to_owned(),
        Some(h) => short(h),
    };
    format!("decoder {decoder}; decoded {}; drawn {}", params(decoded), params(drawn))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn describes_hardware_software_and_missing_values() {
        let decoded = json!({
            "pixelformat": "nv12", "hw-pixelformat": "videotoolbox", "w": 1920, "h": 1080,
            "colormatrix": "bt.709", "colorlevels": "limited", "primaries": "bt.709", "gamma": "bt.1886",
        });
        let drawn = json!({ "pixelformat": "nv12", "colormatrix": "bt.709", "colorlevels": "limited" });
        assert_eq!(
            describe(&json!("videotoolbox"), &decoded, &drawn),
            "decoder videotoolbox; decoded pixelformat=nv12 hw-pixelformat=videotoolbox colormatrix=bt.709 \
             colorlevels=limited primaries=bt.709 gamma=bt.1886; drawn pixelformat=nv12 colormatrix=bt.709 colorlevels=limited"
        );
        assert_eq!(describe(&json!("no"), &Value::Null, &json!({})), "decoder software; decoded -; drawn -");
        assert_eq!(
            describe(&Value::Null, &json!({ "pixelformat": "yuv420p10\n x" }), &Value::Null),
            "decoder software; decoded pixelformat=yuv420p10x; drawn -"
        );
    }
}
