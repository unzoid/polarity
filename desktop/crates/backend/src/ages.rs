//! From which age a title is, and who may see it. Only TMDB knows the ages, so without its key there are no limits.

use serde::{Deserialize, Serialize};

/// The limits somebody can choose.
pub const STEPS: [u8; 5] = [6, 9, 12, 14, 16];

/// What a viewer may see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub age: u8,
    /// Also hides what nobody gave an age.
    pub hides_unrated: bool,
}

impl Limit {
    pub fn allows(self, certification: Option<&str>) -> bool {
        match certification.and_then(age_of) {
            Some(age) => age <= self.age,
            None => !self.hides_unrated,
        }
    }
}

/// The age a certification means, in whatever country it is from.
fn age_of(certification: &str) -> Option<u8> {
    let name = certification.trim();
    const KNOWN: &[(&str, u8)] = &[
        ("G", 0),
        ("TV-Y", 0),
        ("TV-G", 0),
        ("U", 0),
        ("UC", 0),
        ("AL", 0),
        ("TP", 0),
        ("TV-Y7", 7),
        ("TV-Y7-FV", 7),
        ("PG", 8),
        ("TV-PG", 10),
        ("12A", 12),
        ("PG-13", 13),
        ("TV-14", 14),
        ("R", 17),
        ("TV-MA", 17),
        ("NC-17", 18),
        ("R18", 18),
    ];
    if let Some(&(_, age)) = KNOWN.iter().find(|(known, _)| name.eq_ignore_ascii_case(known)) {
        return Some(age);
    }
    let digits = name
        .get(..3)
        .filter(|prefix| prefix.eq_ignore_ascii_case("FSK"))
        .map_or(name, |_| &name[3..])
        .trim_start_matches([' ', '-']);
    let digits = digits.strip_suffix('+').unwrap_or(digits);
    digits
        .parse()
        .ok()
        .filter(|_| !digits.is_empty() && digits.len() <= 2 && digits.bytes().all(|digit| digit.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_of_many_countries_are_known() {
        let known = [
            ("PG-13", 13),
            ("tv-ma", 17),
            ("FSK 16", 16),
            ("FSK-6", 6),
            ("-10", 10),
            ("18+", 18),
            ("AL", 0),
            ("0", 0),
            ("12A", 12),
        ];
        for (name, age) in known {
            assert_eq!(age_of(name), Some(age), "{name}");
        }
        for name in ["", "NR", "Not Rated", "N/A", "-", "123", "+5"] {
            assert_eq!(age_of(name), None, "{name}");
        }
    }

    #[test]
    fn what_nobody_rated_is_hidden_if_somebody_wants_that() {
        let limit = Limit { age: 12, hides_unrated: true };
        assert!(
            limit.allows(Some("12A"))
                && !limit.allows(Some("PG-13"))
                && !limit.allows(None)
                && !limit.allows(Some("NR"))
        );
        assert!(Limit { hides_unrated: false, ..limit }.allows(None));
    }
}
