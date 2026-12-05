//! Franchise season label disambiguation (`src/lib/anime/seasonLabels.ts`) and animefillerlist
//! title slugging (`src/lib/anime/episodeFlags.ts`).

fn norm_word_into(w: &str, out: &mut String) {
    out.clear();
    for c in w.chars().filter(|c| c.is_alphanumeric()) {
        for lc in c.to_lowercase() {
            out.push(lc);
        }
    }
}

fn norm_word(w: &str) -> String {
    let mut out = String::with_capacity(w.len());
    norm_word_into(w, &mut out);
    out
}

fn trim_leading_sep(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—' | '~' | '|' | ',' | '.'))
        .trim()
}

/// Zero-allocation check for bare labels like `"2"`, `"II"`, `"Part 2"`, `"2nd Season"`, `"The Movie"`.
fn is_bare_label(s: &str) -> bool {
    let mut iter = s.split_whitespace();
    let Some(mut first) = iter.next() else { return false };
    if first.eq_ignore_ascii_case("the") {
        let Some(next) = iter.next() else { return false };
        first = next;
    }
    let second = iter.next();
    if iter.next().is_some() {
        return false;
    }
    let is_num_or_roman = |t: &str| {
        !t.is_empty()
            && (t.bytes().all(|b| b.is_ascii_digit())
                || t.bytes().all(|b| matches!(b.to_ascii_lowercase(), b'i' | b'v' | b'x')))
    };
    let is_ordinal = |t: &str| {
        let b = t.as_bytes();
        if b.len() < 3 {
            return false;
        }
        let suf = &b[b.len() - 2..];
        let has_suf = suf.eq_ignore_ascii_case(b"st")
            || suf.eq_ignore_ascii_case(b"nd")
            || suf.eq_ignore_ascii_case(b"rd")
            || suf.eq_ignore_ascii_case(b"th");
        has_suf && b[..b.len() - 2].iter().all(|c| c.is_ascii_digit())
    };
    let is_noun = |t: &str| {
        t.eq_ignore_ascii_case("part")
            || t.eq_ignore_ascii_case("cour")
            || t.eq_ignore_ascii_case("season")
            || t.eq_ignore_ascii_case("movie")
            || t.eq_ignore_ascii_case("film")
            || t.eq_ignore_ascii_case("chapter")
            || t.eq_ignore_ascii_case("vol")
            || t.eq_ignore_ascii_case("vol.")
            || t.eq_ignore_ascii_case("volume")
    };
    match second {
        None => is_num_or_roman(first) || is_noun(first),
        Some(b) => (is_noun(first) && is_num_or_roman(b)) || (is_ordinal(first) && is_noun(b)),
    }
}

#[inline]
fn starts_with_generic_keyword(s: &str) -> bool {
    const KEYWORDS: [&str; 4] = ["season", "part", "cour", "movie"];
    let bytes = s.as_bytes();
    KEYWORDS.iter().any(|&kw| {
        let k = kw.len();
        bytes.len() >= k
            && s.is_char_boundary(k)
            && s[..k].eq_ignore_ascii_case(kw)
            && (bytes.len() == k || bytes[k] == b' ')
    })
}

fn strip_prefix_words(title: &str, want: &[String], scratch: &mut String) -> (String, usize) {
    let words: Vec<&str> = title.split_whitespace().collect();
    let (mut n, mut b) = (0usize, 0usize);
    while n < words.len() && b < want.len() {
        norm_word_into(words[n], scratch);
        if scratch.is_empty() {
            n += 1;
        } else if scratch.as_str() == want[b].as_str() {
            n += 1;
            b += 1;
        } else {
            break;
        }
    }
    if b == 0 || n >= words.len() {
        return (String::new(), b);
    }
    // Single allocation for the remaining words, then trim leading separators in place.
    let cap: usize = words[n..].iter().map(|w| w.len() + 1).sum();
    let mut joined = String::with_capacity(cap);
    for (idx, w) in words[n..].iter().enumerate() {
        if idx > 0 {
            joined.push(' ');
        }
        joined.push_str(w);
    }
    let trimmed = trim_leading_sep(&joined);
    if trimmed.len() != joined.len() {
        let start = trimmed.as_ptr() as usize - joined.as_ptr() as usize;
        let len = trimmed.len();
        joined.drain(start + len..);
        joined.drain(..start);
    }
    (joined, b)
}

/// Computes distinct tab labels for entries in an anime franchise, ported from `distinctLabels`.
pub fn distinct_labels(titles: &[Vec<Option<String>>], fallbacks: &[String]) -> Vec<String> {
    let base = titles.first().map(Vec::as_slice).unwrap_or(&[]);
    // Precompute normalized base title tokens once per variant `k` instead of recomputing per season.
    let base_norm: Vec<Option<Vec<String>>> = base
        .iter()
        .map(|opt| {
            opt.as_deref()
                .filter(|s| !s.is_empty())
                .map(|first| first.split_whitespace().map(norm_word).filter(|w| !w.is_empty()).collect())
        })
        .collect();

    let mut scratch = String::new();
    let initial: Vec<String> = titles
        .iter()
        .enumerate()
        .map(|(i, variants)| {
            let fallback = fallbacks.get(i).cloned().unwrap_or_else(|| format!("Season {}", i + 1));
            if i == 0 {
                return fallback;
            }
            for (k, own_opt) in variants.iter().enumerate() {
                let Some(own) = own_opt.as_deref().filter(|s| !s.is_empty()) else { continue };
                let Some(want) = base_norm.get(k).and_then(|o| o.as_deref()) else { continue };
                let (rest, shared) = strip_prefix_words(own, want, &mut scratch);
                if shared > 0 {
                    return if rest.is_empty() { fallback } else { rest };
                }
            }
            variants.first().and_then(|o| o.as_deref()).filter(|s| !s.is_empty()).map_or(fallback, str::to_owned)
        })
        .collect();

    // Precompute generic-prefix flags once in O(N) with zero allocations, eliminating 6 format!/allocs per (i, p) pair.
    let is_generic: Vec<bool> = initial.iter().map(|p| starts_with_generic_keyword(p)).collect();

    initial
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let start = 1.min(i);
            let arc = (start..i)
                .filter(|&j| {
                    !is_generic[j]
                        && label.strip_prefix(initial[j].as_str()).is_some_and(|rest| {
                            rest.starts_with(|c: char| {
                                c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—' | '~' | '|' | ',' | '.')
                            })
                        })
                })
                .map(|j| initial[j].as_str())
                .max_by_key(|p| p.len());
            arc.map(|p| trim_leading_sep(&label[p.len()..]))
                .filter(|rest| !rest.is_empty() && !is_bare_label(rest))
                .map_or_else(|| label.clone(), str::to_owned)
        })
        .collect()
}

fn fold_latin_char(ch: char) -> Option<char> {
    Some(match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' => {
            'a'
        }
        'ç' | 'ć' | 'č' | 'Ç' | 'Ć' | 'Č' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => {
            'e'
        }
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' => 'i',
        'ñ' | 'ń' | 'ň' | 'Ñ' | 'Ń' | 'Ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => {
            'o'
        }
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' => {
            'u'
        }
        'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'y',
        'š' | 'ś' | 'Š' | 'Ś' => 's',
        'ž' | 'ź' | 'ż' | 'Ž' | 'Ź' | 'Ż' => 'z',
        _ => return None,
    })
}

/// Converts a show title into an `animefillerlist.com` slug (`"Kazeori: Arashi-hen"` → `"kazeori-arashi-hen"`).
pub fn filler_slug(title: &str) -> String {
    let (mut out, mut prev_dash) = (String::with_capacity(title.len()), true);
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if let Some(folded) = fold_latin_char(ch) {
            out.push(folded);
            prev_dash = false;
        } else if !prev_dash && !('\u{0300}'..='\u{036f}').contains(&ch) {
            out.push('-');
            prev_dash = true;
        }
    }
    // `prev_dash` starts `true` so there is never a leading `'-'`, and at most one trailing `'-'`.
    if out.ends_with('-') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_labels_strips_shared_franchise_prefix_and_arc_subparts() {
        let titles: Vec<_> = [
            "Tower of Glass",
            "Tower of Glass Season 2",
            "Tower of Glass: Endless Keep",
            "Tower of Glass: Endless Keep - The Parting",
            "Tower of Glass: Endless Keep Part 2",
            "Unrelated Spin-Off",
        ]
        .into_iter()
        .map(|s| vec![Some(s.into())])
        .collect();
        let fallbacks: Vec<String> = (1..=6).map(|i| format!("Season {i}")).collect();
        assert_eq!(
            distinct_labels(&titles, &fallbacks),
            vec!["Season 1", "Season 2", "Endless Keep", "The Parting", "Endless Keep Part 2", "Unrelated Spin-Off"]
        );
    }

    #[test]
    fn distinct_labels_handles_cjk_and_utf8_without_panicking() {
        let titles: Vec<_> = [
            "物語シリーズ",
            "物語シリーズ 劇場版",
            "物語シリーズ 劇場版 第2期 Season",
            "物語シリーズ 劇場版 劇場版 Movie",
        ]
        .into_iter()
        .map(|s| vec![Some(s.into())])
        .collect();
        let fallbacks: Vec<String> = (1..=4).map(|i| format!("Season {i}")).collect();
        let labels = distinct_labels(&titles, &fallbacks);
        assert_eq!(labels.len(), 4);
        assert!(!is_bare_label("第2期 Season"));
        assert!(!is_bare_label("劇場版 Movie"));
        assert!(is_bare_label("2nd Season"));
    }

    #[test]
    fn filler_slug_normalizes_titles() {
        assert_eq!(filler_slug("Kazeori: Arashi-hen"), "kazeori-arashi-hen");
        assert_eq!(filler_slug("  Show!! 2026  "), "show-2026");
        assert_eq!(filler_slug("   ---   "), "");
        assert_eq!(filler_slug("Café Shōnen"), "cafe-shonen");
        assert_eq!(filler_slug("Kūgō: Duel"), "kugo-duel");
    }

    #[test]
    fn distinct_labels_strips_arc_prefix_followed_by_colon_separator() {
        let titles: Vec<_> = [
            "Tower of Glass",
            "Tower of Glass: Endless Keep",
            "Tower of Glass: Endless Keep: Parting",
        ]
        .into_iter()
        .map(|s| vec![Some(s.into())])
        .collect();
        let fallbacks: Vec<String> = (1..=3).map(|i| format!("Season {i}")).collect();
        assert_eq!(distinct_labels(&titles, &fallbacks), vec!["Season 1", "Endless Keep", "Parting"]);
    }
}
