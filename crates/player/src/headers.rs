//! Filters add-on request headers (`User-Agent`, `Referer`, `Origin`) safe to forward to mpv.

use std::collections::HashMap;

pub const PASSED: &[&str] = &["User-Agent", "Referer", "Origin"];
const MAX_VALUE: usize = 1024;

pub fn playback_headers(asked: &HashMap<String, String>) -> Vec<(String, String)> {
    PASSED
        .iter()
        .filter_map(|name| {
            let value = asked.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(name))?.1.trim();
            let fits = !value.is_empty() && value.len() <= MAX_VALUE && !value.chars().any(char::is_control);
            fits.then(|| ((*name).to_owned(), value.to_owned()))
        })
        .collect()
}

pub fn mpv_fields(headers: &[(String, String)]) -> Vec<String> {
    headers.iter().map(|(k, v)| format!("{k}: {v}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn filters_orders_and_formats_playback_headers() {
        let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko)";
        let h = playback_headers(&asked(&[
            ("referer", "https://site.example/watch"),
            ("user-agent", ua),
            ("ORIGIN", "https://site.example"),
        ]));
        assert_eq!(h.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["User-Agent", "Referer", "Origin"]);
        assert_eq!(h[0].1, ua);

        assert!(playback_headers(&asked(&[("Cookie", "session=1"), ("Authorization", "Bearer x"), ("X-Token", "y")]))
            .is_empty());
        let long = "a".repeat(MAX_VALUE + 1);
        assert!(playback_headers(&asked(&[
            ("User-Agent", "x\r\nCookie: stolen"),
            ("Referer", "  "),
            ("Origin", &long)
        ]))
        .is_empty());
        let trimmed = playback_headers(&asked(&[("Referer", " https://site.example/ ")]));
        assert_eq!(mpv_fields(&trimmed), ["Referer: https://site.example/"]);
    }
}
