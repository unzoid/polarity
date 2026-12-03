//! Franchise season label disambiguation (`src/lib/anime/seasonLabels.ts`) and animefillerlist
//! title slugging (`src/lib/anime/episodeFlags.ts`).

fn norm_word(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn trim_leading_sep(s: &str) -> &str {
    s.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—' | '~' | '|' | ',' | '.'))
        .trim()
}

fn is_bare_label(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    let lower = lower.strip_prefix("the ").unwrap_or(&lower).trim();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let is_num_or_roman = |t: &str| {
        !t.is_empty() && (t.chars().all(|c| c.is_ascii_digit()) || t.chars().all(|c| matches!(c, 'i' | 'v' | 'x')))
    };
    let is_ordinal = |t: &str| {
        let stripped = t
            .strip_suffix("st")
            .or_else(|| t.strip_suffix("nd"))
            .or_else(|| t.strip_suffix("rd"))
            .or_else(|| t.strip_suffix("th"));
        stripped.is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
    };
    let is_noun =
        |t: &str| matches!(t, "part" | "cour" | "season" | "movie" | "film" | "chapter" | "vol" | "vol." | "volume");
    match tokens.as_slice() {
        [a] => is_num_or_roman(a) || is_noun(a),
        [a, b] => (is_noun(a) && is_num_or_roman(b)) || (is_ordinal(a) && is_noun(b)),
        _ => false,
    }
}

fn strip_prefix_words(title: &str, base: &str) -> (String, usize) {
    let want: Vec<String> = base.split_whitespace().map(norm_word).filter(|w| !w.is_empty()).collect();
    let words: Vec<&str> = title.split_whitespace().collect();
    let mut n = 0usize;
    let mut b = 0usize;
    while n < words.len() && b < want.len() {
        let w = norm_word(words[n]);
        if w.is_empty() {
            n += 1;
        } else if w == want[b] {
            n += 1;
            b += 1;
        } else {
            break;
        }
    }
    if b == 0 {
        return (String::new(), 0);
    }
    let joined = words[n..].join(" ");
    (trim_leading_sep(&joined).to_owned(), b)
}

/// Computes distinct tab labels for entries in an anime franchise, ported from
/// `distinctLabels` in `src/lib/anime/seasonLabels.ts`.
pub fn distinct_labels(titles: &[Vec<Option<String>>], fallbacks: &[String]) -> Vec<String> {
    let base = titles.first().map(Vec::as_slice).unwrap_or(&[]);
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
                let Some(first) = base.get(k).and_then(|o| o.as_deref()).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let (rest, shared) = strip_prefix_words(own, first);
                if shared > 0 {
                    return if rest.is_empty() { fallback } else { rest };
                }
            }
            variants.first().and_then(|o| o.as_deref()).filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or(fallback)
        })
        .collect();

    initial
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let arc = initial[1.min(i)..i]
                .iter()
                .filter(|p| {
                    let low = p.to_ascii_lowercase();
                    let starts_generic = ["season", "part", "cour", "movie"]
                        .iter()
                        .any(|kw| low == *kw || low.starts_with(&format!("{kw} ")));
                    !starts_generic && label.starts_with(&format!("{p} "))
                })
                .max_by_key(|p| p.len());

            if let Some(arc_prefix) = arc {
                let rest = trim_leading_sep(&label[arc_prefix.len()..]);
                if !rest.is_empty() && !is_bare_label(rest) {
                    return rest.to_owned();
                }
            }
            label.clone()
        })
        .collect()
}

/// Converts a show title into an `animefillerlist.com` slug (`"Kazeori: Arashi-hen"` → `"kazeori-arashi-hen"`).
pub fn filler_slug(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut prev_dash = true;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !ch.is_whitespace() && ('\u{0300}'..='\u{036f}').contains(&ch) {
            // Skip combining diacritical marks without splitting words.
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<Option<String>> {
        items.iter().map(|s| Some((*s).into())).collect()
    }

    #[test]
    fn distinct_labels_strips_shared_franchise_prefix_and_arc_subparts() {
        let titles = vec![
            v(&["Tower of Glass"]),
            v(&["Tower of Glass Season 2"]),
            v(&["Tower of Glass: Endless Keep"]),
            v(&["Tower of Glass: Endless Keep - The Parting"]),
            v(&["Tower of Glass: Endless Keep Part 2"]),
            v(&["Unrelated Spin-Off"]),
        ];
        let fallbacks: Vec<String> = (1..=6).map(|i| format!("Season {i}")).collect();
        let labels = distinct_labels(&titles, &fallbacks);
        assert_eq!(
            labels,
            vec!["Season 1", "Season 2", "Endless Keep", "The Parting", "Endless Keep Part 2", "Unrelated Spin-Off"]
        );
    }

    #[test]
    fn filler_slug_normalizes_titles() {
        assert_eq!(filler_slug("Kazeori: Arashi-hen"), "kazeori-arashi-hen");
        assert_eq!(filler_slug("  Show!! 2026  "), "show-2026");
    }
}
