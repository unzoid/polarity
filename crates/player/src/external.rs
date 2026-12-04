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

fn plain(title: &str) -> String {
    title.chars().filter(|c| !c.is_control()).take(200).collect()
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
                    match name.to_ascii_lowercase().as_str() {
                        "user-agent" => out.push(format!("--http-user-agent={value}")),
                        "referer" => out.push(format!("--http-referrer={value}")),
                        _ => {}
                    }
                }
            }
            out.extend(["--".into(), h.url.into()]);
        }
        Kind::Mpv | Kind::Iina => {
            let opt = if kind == Kind::Iina { "--mpv-" } else { "--" };
            if start > 0 {
                out.push(format!("{opt}start={start}"));
            }
            if !title.is_empty() {
                out.push(format!("{opt}force-media-title={title}"));
            }
            if !h.headers.is_empty() {
                let fields: Vec<String> = h.headers.iter().map(|f| plain(f).replace(',', "\\,")).collect();
                out.push(format!("{opt}http-header-fields={}", fields.join(",")));
            }
            out.extend(["--".into(), h.url.into()]);
        }
        Kind::MpcHc | Kind::MpcBe => {
            out.push(h.url.into());
            if start > 0 {
                out.extend(["/start".into(), (start * 1000).to_string()]);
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
            ["--http-header-fields=User-Agent: Agent/1,Referer: https://example.com/,Cookie: a=b\\, c=d", "--", URL]
        );
        let a = args(Kind::Mpv, &Handoff { url: URL, title: "x\n--script=evil.lua", start: 0.0, headers: &[] });
        assert_eq!(a, ["--force-media-title=x--script=evil.lua", "--", URL]);
        assert_eq!(serde_json::to_string(&Kind::PotPlayer).unwrap(), "\"pot-player\"");
        assert_eq!(serde_json::from_str::<Kind>("\"mpc-hc\"").unwrap(), Kind::MpcHc);
        assert!(serde_json::from_str::<Kind>("\"C:/Windows/cmd.exe\"").is_err());
    }
}
