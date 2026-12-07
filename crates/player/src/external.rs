//! Command-line argument builders for handing playback to external media players.

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Vlc,
    Mpv,
    MpcHc,
    MpcBe,
    PotPlayer,
    Iina,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Vlc, Kind::Mpv, Kind::MpcHc, Kind::MpcBe, Kind::PotPlayer, Kind::Iina];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Vlc => "VLC",
            Kind::Mpv => "mpv",
            Kind::MpcHc => "MPC-HC",
            Kind::MpcBe => "MPC-BE",
            Kind::PotPlayer => "PotPlayer",
            Kind::Iina => "IINA",
        }
    }
}

pub struct Handoff<'a> {
    pub url: &'a str,
    pub title: &'a str,
    pub start: f64,
    pub headers: &'a [String],
}

const MAX_HEADER_BYTES: usize = 1024;

fn plain(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).take(200).collect()
}

fn clean_header(field: &str) -> String {
    let mut out = String::with_capacity(field.len().min(MAX_HEADER_BYTES));
    for c in field.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > MAX_HEADER_BYTES {
            break;
        }
        out.push(c);
    }
    out
}

pub fn args(kind: Kind, h: &Handoff) -> Vec<String> {
    let start = if h.start.is_finite() && h.start > 1.0 { h.start as u64 } else { 0 };
    let title = plain(h.title);
    let mut out = Vec::new();
    match kind {
        Kind::Vlc => {
            if start > 0 {
                out.push(format!("--start-time={start}"));
            }
            if !title.is_empty() {
                out.push(format!("--meta-title={title}"));
            }
            for field in h.headers {
                if let Some((name, value)) = field.split_once(": ") {
                    let clean = clean_header(value);
                    if !clean.is_empty() {
                        match name.to_ascii_lowercase().as_str() {
                            "user-agent" => out.push(format!("--http-user-agent={clean}")),
                            "referer" => out.push(format!("--http-referrer={clean}")),
                            _ => {}
                        }
                    }
                }
            }
            out.extend(["--".into(), h.url.into()]);
        }
        Kind::Mpv => {
            if start > 0 {
                out.push(format!("--start={start}"));
            }
            if !title.is_empty() {
                out.push(format!("--force-media-title={title}"));
            }
            for field in h.headers {
                let clean = clean_header(field);
                if !clean.is_empty() {
                    out.push(format!("--http-header-fields-append={clean}"));
                }
            }
            out.extend(["--".into(), h.url.into()]);
        }
        Kind::Iina => {
            if start > 0 {
                out.push(format!("--mpv-start={start}"));
            }
            if !title.is_empty() {
                out.push(format!("--mpv-force-media-title={title}"));
            }
            for field in h.headers {
                let clean = clean_header(field);
                if !clean.is_empty() {
                    out.push(format!("--mpv-http-header-fields-append={clean}"));
                }
            }
            out.extend(["--".into(), h.url.into()]);
        }
        Kind::MpcHc | Kind::MpcBe => {
            out.push(h.url.into());
            if start > 0 {
                out.extend(["/start".into(), start.saturating_mul(1000).to_string()]);
            }
        }
        Kind::PotPlayer => {
            out.push(h.url.into());
            if start > 0 {
                out.push(format!("/seek={:02}:{:02}:{:02}", start / 3600, start / 60 % 60, start % 60));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://media.example.com/film.mkv";

    #[test]
    fn each_player_gets_its_own_command_line() {
        let h = Handoff { url: URL, title: "A Film", start: 754.6, headers: &[] };
        for (kind, want) in [
            (Kind::Vlc, vec!["--start-time=754", "--meta-title=A Film", "--", URL]),
            (Kind::Mpv, vec!["--start=754", "--force-media-title=A Film", "--", URL]),
            (Kind::Iina, vec!["--mpv-start=754", "--mpv-force-media-title=A Film", "--", URL]),
            (Kind::MpcHc, vec![URL, "/start", "754000"]),
            (Kind::PotPlayer, vec![URL, "/seek=00:12:34"]),
        ] {
            assert_eq!(args(kind, &h), want);
        }
        assert_eq!(args(Kind::Mpv, &Handoff { start: 0.0, title: "", ..h }), ["--", URL]);
    }

    #[test]
    fn headers_titles_and_ids() {
        let headers = ["User-Agent: Agent/1".into(), "Referer: https://example.com/".into(), "Cookie: a=b, c=d".into()];
        let h = Handoff { url: URL, title: "", start: 0.0, headers: &headers };
        assert_eq!(
            args(Kind::Vlc, &h),
            ["--http-user-agent=Agent/1", "--http-referrer=https://example.com/", "--", URL]
        );
        assert_eq!(
            args(Kind::Mpv, &h),
            [
                "--http-header-fields-append=User-Agent: Agent/1",
                "--http-header-fields-append=Referer: https://example.com/",
                "--http-header-fields-append=Cookie: a=b, c=d",
                "--",
                URL,
            ]
        );
        assert_eq!(
            args(Kind::Iina, &h),
            [
                "--mpv-http-header-fields-append=User-Agent: Agent/1",
                "--mpv-http-header-fields-append=Referer: https://example.com/",
                "--mpv-http-header-fields-append=Cookie: a=b, c=d",
                "--",
                URL,
            ]
        );
        // Headers longer than the 200-char title limit are preserved up to 1024 bytes without control chars.
        let long_val = "x".repeat(350);
        let long_hdr = [format!("Referer: https://example.com/{long_val}\r\nEvil: 1")];
        let mpv_long = args(Kind::Mpv, &Handoff { url: URL, title: "", start: 0.0, headers: &long_hdr });
        assert_eq!(
            mpv_long,
            [
                format!("--http-header-fields-append=Referer: https://example.com/{long_val}Evil: 1"),
                "--".into(),
                URL.into()
            ]
        );
        let huge_hdr = [format!("Referer: {}", "é".repeat(600))];
        let mpv_huge = args(Kind::Mpv, &Handoff { url: URL, title: "", start: 0.0, headers: &huge_hdr });
        let emitted = mpv_huge[0].strip_prefix("--http-header-fields-append=").unwrap();
        assert!(emitted.len() <= MAX_HEADER_BYTES && emitted.len() > 200);
        let a = args(Kind::Mpv, &Handoff { url: URL, title: "x\n--script=evil.lua", start: 0.0, headers: &[] });
        assert_eq!(a, ["--force-media-title=x--script=evil.lua", "--", URL]);
        assert_eq!(serde_json::to_string(&Kind::PotPlayer).unwrap(), "\"pot-player\"");
        assert_eq!(serde_json::from_str::<Kind>("\"mpc-hc\"").unwrap(), Kind::MpcHc);
        assert!(serde_json::from_str::<Kind>("\"C:/Windows/cmd.exe\"").is_err());
    }

    #[test]
    fn saturates_large_mpc_start_terminates_iina_options_and_cleans_vlc_headers() {
        let huge = Handoff { url: URL, title: "", start: 1e17, headers: &[] };
        assert_eq!(args(Kind::MpcHc, &huge), [URL, "/start", &u64::MAX.to_string()]);
        assert_eq!(args(Kind::MpcBe, &Handoff { start: f64::MAX, ..huge }), [URL, "/start", &u64::MAX.to_string()]);

        let flag_url = "--mpv-script=evil.lua";
        assert_eq!(args(Kind::Iina, &Handoff { url: flag_url, title: "", start: 0.0, headers: &[] }), ["--", flag_url]);

        let dirty_headers = [
            format!("User-Agent: Agent/1\r\n--evil={}", "a".repeat(2000)),
            "Referer: https://example.com/\x00\nfoo".into(),
            "User-Agent: \r\n\t".into(),
        ];
        let vlc = args(Kind::Vlc, &Handoff { url: URL, title: "", start: 0.0, headers: &dirty_headers });
        assert_eq!(vlc.len(), 4);
        let ua = vlc[0].strip_prefix("--http-user-agent=").unwrap();
        assert!(ua.len() <= MAX_HEADER_BYTES && !ua.chars().any(char::is_control));
        assert_eq!(vlc[1], "--http-referrer=https://example.com/foo");
        assert_eq!(&vlc[2..], ["--", URL]);
    }
}
