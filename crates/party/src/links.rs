//! Pasted watch-together links (`src/lib/party/links.ts`): validation, stable FNV-1a IDs,
//! display labels, and YouTube canonicalization.

use url::Url;

use crate::messages::PartyMedia;

/// Prefix for pasted-link media IDs (`link:<16-hex-fnv1a>`).
pub const LINK_PREFIX: &str = "link:";
/// Maximum link length accepted by the room.
pub const LINK_MAX: usize = 2048;

pub fn is_link_id(id: &str) -> bool {
    id.starts_with(LINK_PREFIX)
}

pub fn is_file_id(id: &str) -> bool {
    id.starts_with("file:")
}

pub fn is_stream_link(url: &str) -> bool {
    Url::parse(url)
        .map(|u| {
            let p = u.path().to_ascii_lowercase();
            p.ends_with(".m3u8") || p.ends_with(".mpd")
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkCheck {
    Ok(String),
    Err(String),
}

/// Validates a pasted URL for sharing with a watch-party room.
pub fn check_link(input: &str) -> LinkCheck {
    let text = input.trim();
    if text.is_empty() {
        return LinkCheck::Err("Paste a link to a video.".into());
    }
    if text.len() > LINK_MAX {
        return LinkCheck::Err("That link is too long.".into());
    }
    let Ok(url) = Url::parse(text) else {
        return LinkCheck::Err("That isn't a link. Links start with https://".into());
    };
    if url.scheme() != "https" && url.scheme() != "http" {
        return LinkCheck::Err("Only web links (https://) can be watched together.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return LinkCheck::Err(
            "This link has a sign-in in it. It would be shown to everyone, so it isn't shared.".into(),
        );
    }
    let href = url.as_str();
    if let Some(yt) = youtube_id(href) {
        return LinkCheck::Ok(youtube_link(&yt));
    }
    LinkCheck::Ok(href.to_owned())
}

/// Two 32-bit FNV-1a passes over UTF-16 code units, matching JS `shortHash` identically.
pub fn short_hash(text: &str) -> String {
    let mut a: u32 = 0x811c_9dc5;
    let mut b: u32 = 0x0100_0193;
    for unit in text.encode_utf16() {
        let c = unit as u32;
        a = (a ^ c).wrapping_mul(0x0100_0193);
        b = (b ^ c).wrapping_mul(0x811c_9dc5);
    }
    format!("{a:08x}{b:08x}")
}

pub fn link_id(url: &str) -> String {
    format!("{LINK_PREFIX}{}", short_hash(url))
}

pub fn link_label(url: &str) -> String {
    if youtube_id(url).is_some() {
        return "YouTube video".into();
    }
    let Ok(u) = Url::parse(url) else {
        return url.to_owned();
    };
    let host = match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_owned(),
        _ => return url.to_owned(),
    };
    let file = u
        .path_segments()
        .and_then(|mut segs| segs.rfind(|s| !s.is_empty()))
        .map(|s| urlencoding::decode(s).map(|c| c.into_owned()).unwrap_or_else(|_| s.to_owned()))
        .unwrap_or_default();
    if file.is_empty() {
        host
    } else {
        format!("{host} · {file}")
    }
}

pub fn link_media(url: &str) -> PartyMedia {
    let id = link_id(url);
    PartyMedia {
        kind: "movie".into(),
        meta_id: id.clone(),
        video_id: id,
        label: Some(link_label(url)),
        hint: None,
        url: Some(url.to_owned()),
    }
}

const YOUTUBE_HOSTS: &[&str] =
    &["youtube.com", "www.youtube.com", "m.youtube.com", "youtube-nocookie.com", "www.youtube-nocookie.com"];

fn is_valid_youtube_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn youtube_id(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    if u.scheme() != "https" && u.scheme() != "http" {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let parts: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    let id = if host == "youtu.be" || host == "www.youtu.be" {
        if parts.len() == 1 {
            Some(parts[0].to_owned())
        } else {
            None
        }
    } else if YOUTUBE_HOSTS.contains(&host.as_str()) {
        if parts.len() == 1 && parts[0] == "watch" {
            u.query_pairs().find(|(k, _)| k == "v").map(|(_, v)| v.into_owned())
        } else if parts.len() == 2 && matches!(parts[0], "shorts" | "live" | "embed") {
            Some(parts[1].to_owned())
        } else {
            None
        }
    } else {
        None
    };
    id.filter(|s| is_valid_youtube_id(s))
}

pub fn youtube_link(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_hashes_links() {
        assert_eq!(
            check_link("https://media.example.com/film.mkv"),
            LinkCheck::Ok("https://media.example.com/film.mkv".into())
        );
        assert!(matches!(check_link("https://user:pass@media.example.com/film.mkv"), LinkCheck::Err(_)));
        assert!(matches!(check_link("javascript:alert(1)"), LinkCheck::Err(_)));
        assert_eq!(
            check_link("https://youtu.be/dQw4w9WgXcQ"),
            LinkCheck::Ok("https://www.youtube.com/watch?v=dQw4w9WgXcQ".into())
        );
        assert_eq!(link_label("https://media.example.com/path/talk.mp4"), "media.example.com · talk.mp4");
        assert!(is_link_id(&link_id("https://media.example.com/film.mkv")));
        assert!(is_stream_link("https://media.example.com/live/master.m3u8"));
    }
}
