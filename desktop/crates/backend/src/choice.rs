//! What somebody wants to see of all sources, and how many there are of each.

use crate::sources::{FEATURES, Source};
use crate::words::t;
use std::collections::HashMap;

/// How good the picture is, as people say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    Uhd,
    FullHd,
    Hd,
    /// Less than that, or not told.
    Low,
}

impl Quality {
    pub const ALL: [Self; 4] = [Self::Uhd, Self::FullHd, Self::Hd, Self::Low];

    pub fn of(source: &Source) -> Self {
        match source.lines.unwrap_or(0) {
            1441.. => Self::Uhd,
            1080.. => Self::FullHd,
            720.. => Self::Hd,
            _ => Self::Low,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Uhd => "4K",
            Self::FullHd => "1080p",
            Self::Hd => "720p",
            Self::Low => "SD",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Best,
    Quality,
    Largest,
    Smallest,
}

impl Order {
    pub const ALL: [Self; 4] = [Self::Best, Self::Quality, Self::Largest, Self::Smallest];

    pub fn title(self) -> &'static str {
        match self {
            Self::Best => t("Best match"),
            Self::Quality => t("Highest quality"),
            Self::Largest => t("Largest file"),
            Self::Smallest => t("Smallest file"),
        }
    }

    /// As the settings write it.
    pub fn from_settings(name: &str) -> Self {
        match name {
            "quality" => Self::Quality,
            "sizeDesc" => Self::Largest,
            "sizeAsc" => Self::Smallest,
            _ => Self::Best,
        }
    }
}

/// How large a file may be, in gigabytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub title: &'static str,
    from: u64,
    to: Option<u64>,
}

impl Range {
    // In every language.
    pub const ALL: [Self; 4] = [
        Self { title: "Under 2 GB", from: 0, to: Some(2_000_000_000) },
        Self { title: "2 to 8 GB", from: 2_000_000_000, to: Some(8_000_000_000) },
        Self { title: "8 to 20 GB", from: 8_000_000_000, to: Some(20_000_000_000) },
        Self { title: "Over 20 GB", from: 20_000_000_000, to: None },
    ];

    /// Files that don't tell their size are in every range.
    fn has(&self, bytes: Option<u64>) -> bool {
        bytes.is_none_or(|bytes| bytes >= self.from && self.to.is_none_or(|to| bytes < to))
    }
}

/// Stands for more than one language in a file.
pub const MANY: &str = "multi";

/// The name of a language, as it is chosen by.
pub fn language(code: &str) -> String {
    if code == MANY { t("Multi-audio").to_owned() } else { crate::languages::name_of(code) }
}

/// Files that say nothing about their language are mostly English.
fn languages(source: &Source) -> &[&'static str] {
    if source.languages.is_empty() { &["en"] } else { &source.languages }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub order: Order,
    pub quality: Option<Quality>,
    pub addon: Option<String>,
    pub language: Option<&'static str>,
    pub group: Option<String>,
    pub size: Option<Range>,
    /// All of them have to be there.
    pub features: Vec<&'static str>,
    /// What fails the filters comes last instead of going away. Another quality or add-on goes away all the same.
    pub keeps_unwanted: bool,
}

/// Bitmask of predicates a source failed.
const FAIL_QUALITY: u8 = 1 << 0;
const FAIL_ADDON: u8 = 1 << 1;
const FAIL_LANGUAGE: u8 = 1 << 2;
const FAIL_GROUP: u8 = 1 << 3;
const FAIL_SIZE: u8 = 1 << 4;
const FAIL_FEATURE: u8 = 1 << 5;

fn feature_index(feature: &str) -> Option<usize> {
    Some(match feature {
        "Dolby Vision" => 0,
        "HDR10+" => 1,
        "HDR" => 2,
        "HEVC" => 3,
        "AV1" => 4,
        "H.264" => 5,
        "10-bit" => 6,
        "Remux" => 7,
        "BluRay" => 8,
        "WEB" => 9,
        "Atmos" => 10,
        "TrueHD" => 11,
        "DTS:X" => 12,
        "DTS-HD" => 13,
        "7.1" => 14,
        "5.1" => 15,
        "IMAX" => 16,
        _ => return None,
    })
}

/// What there is to choose, each with how many sources it would leave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub qualities: Vec<(Quality, usize)>,
    pub addons: Vec<(String, usize)>,
    pub languages: Vec<(&'static str, usize)>,
    pub groups: Vec<(String, usize)>,
    pub sizes: Vec<(Range, usize)>,
    pub features: Vec<(&'static str, usize)>,
}

impl Choice {
    /// Returns a bitmask of which filters `source` failed (0 means all passed).
    fn fail_mask(&self, source: &Source, quality: Quality, own_languages: &[&'static str]) -> u8 {
        let mut fails = 0u8;
        if self.features.iter().any(|feature| !source.features.contains(feature)) {
            fails |= FAIL_FEATURE;
        }
        if self.quality.is_some_and(|wanted| quality != wanted) {
            fails |= FAIL_QUALITY;
        }
        if self.addon.as_deref().is_some_and(|wanted| source.addon != wanted) {
            fails |= FAIL_ADDON;
        }
        if self.language.is_some_and(|wanted| !own_languages.contains(&wanted) && !own_languages.contains(&MANY)) {
            fails |= FAIL_LANGUAGE;
        }
        if self.group.is_some() && source.group != self.group {
            fails |= FAIL_GROUP;
        }
        if self.size.is_some_and(|wanted| !wanted.has(source.bytes)) {
            fails |= FAIL_SIZE;
        }
        fails
    }

    /// The places of all that are wanted, in their order. `sources` come best first.
    pub fn sift(&self, sources: &[Source]) -> Vec<usize> {
        let mut left = Vec::with_capacity(if self.filters() == 0 && self.quality.is_none() && self.addon.is_none() {
            sources.len()
        } else {
            0
        });
        let mut unwanted = Vec::new();
        for (index, source) in sources.iter().enumerate() {
            match self.fail_mask(source, Quality::of(source), languages(source)) {
                0 => left.push(index),
                fails if self.keeps_unwanted && fails & (FAIL_QUALITY | FAIL_ADDON) == 0 => unwanted.push(index),
                _ => {}
            }
        }
        let size = |index: &usize| sources[*index].bytes;
        for some in [&mut left, &mut unwanted] {
            match self.order {
                Order::Best => {}
                Order::Quality => some.sort_by_key(|index| std::cmp::Reverse((sources[*index].lines, size(index)))),
                Order::Largest => some.sort_by_key(|index| std::cmp::Reverse(size(index))),
                Order::Smallest => some.sort_by_key(|index| size(index).unwrap_or(u64::MAX)),
            }
        }
        left.append(&mut unwanted);
        left
    }

    /// Asks for those of the features in `wants` that leave something of `sources`, the first ones before others.
    pub fn want(&mut self, wants: &[String], sources: &[Source]) {
        self.features.clear();
        for feature in FEATURES.into_iter().filter(|feature| wants.iter().any(|want| want == feature)) {
            self.features.push(feature);
            let is_there =
                sources.iter().any(|source| self.fail_mask(source, Quality::of(source), languages(source)) == 0);
            if !is_there {
                self.features.pop();
            }
        }
    }

    /// Everything has the same place in its list whatever is chosen, so that nothing moves away from the mouse.
    pub fn counts(&self, sources: &[Source]) -> Counts {
        let mut qualities = [Count::default(); 4];
        let mut addons: Vec<(&str, Count)> = Vec::new();
        let mut languages_counted: HashMap<&'static str, Count> = HashMap::new();
        let mut groups_counted: HashMap<&str, Count> = HashMap::new();
        let mut sizes = [Count::default(); 4];
        let mut features_counted = [Count::default(); FEATURES.len()];

        for source in sources {
            let quality = Quality::of(source);
            let own_languages = languages(source);
            let fails = self.fail_mask(source, quality, own_languages);

            qualities[quality as usize].bump(fails & !FAIL_QUALITY == 0);

            let pass_addon = fails & !FAIL_ADDON == 0;
            let addon = source.addon.as_str();
            match addons.iter_mut().find(|(other, _)| *other == addon) {
                Some((_, count)) => count.bump(pass_addon),
                None => addons.push((addon, Count::new(pass_addon))),
            }

            // A file with many languages is there for each of them, so it is counted once and added to all.
            let pass_lang = fails & !FAIL_LANGUAGE == 0;
            let has_many = own_languages.contains(&MANY);
            for &code in own_languages {
                languages_counted.entry(code).or_default().bump(pass_lang && (code == MANY || !has_many));
            }

            if let Some(group) = source.group.as_deref() {
                groups_counted.entry(group).or_default().bump(fails & !FAIL_GROUP == 0);
            }

            if let Some(bytes) = source.bytes {
                let pass_size = fails & !FAIL_SIZE == 0;
                for (idx, range) in Range::ALL.iter().enumerate() {
                    if range.has(Some(bytes)) {
                        sizes[idx].bump(pass_size);
                        break;
                    }
                }
            }

            let pass_all = fails == 0;
            for &feature in &source.features {
                if let Some(idx) = feature_index(feature) {
                    features_counted[idx].bump(pass_all);
                }
            }
        }

        let many = languages_counted.get(MANY).map_or(0, |count| count.left);
        let mut languages: Vec<_> = languages_counted
            .into_iter()
            .map(|(code, mut count)| {
                if code != MANY {
                    count.left += many;
                }
                (code, count)
            })
            .collect();
        languages.sort_by_cached_key(|(code, count)| (std::cmp::Reverse(count.all), language(code)));

        let mut groups: Vec<_> = groups_counted.into_iter().collect();
        groups.sort_by(|(one, few), (other, many)| many.all.cmp(&few.all).then_with(|| one.cmp(other)));

        Counts {
            qualities: Quality::ALL
                .into_iter()
                .filter(|&quality| qualities[quality as usize].all > 0)
                .map(|quality| (quality, qualities[quality as usize].left))
                .collect(),
            addons: addons.into_iter().map(|(addon, count)| (addon.to_owned(), count.left)).collect(),
            languages: languages.into_iter().map(|(code, count)| (code, count.left)).collect(),
            groups: groups.into_iter().map(|(group, count)| (group.to_owned(), count.left)).collect(),
            sizes: Range::ALL
                .into_iter()
                .enumerate()
                .filter(|(idx, _)| sizes[*idx].all > 0)
                .map(|(idx, range)| (range, sizes[idx].left))
                .collect(),
            features: FEATURES
                .into_iter()
                .enumerate()
                // What all of them have is nothing to choose by.
                .filter(|(idx, feature)| {
                    self.features.contains(feature) || (1..sources.len()).contains(&features_counted[*idx].all)
                })
                .map(|(idx, feature)| (feature, features_counted[idx].left))
                .collect(),
        }
    }

    /// How many things are chosen that are not seen at a glance.
    pub fn filters(&self) -> usize {
        usize::from(self.language.is_some())
            + usize::from(self.group.is_some())
            + usize::from(self.size.is_some())
            + self.features.len()
    }

    /// Everything is wanted, in the same order as before.
    pub fn clear(&mut self) {
        *self = Self { order: self.order, keeps_unwanted: self.keeps_unwanted, ..Self::default() };
    }
}

#[derive(Clone, Copy, Default)]
struct Count {
    all: usize,
    /// Those that pass.
    left: usize,
}

impl Count {
    fn new(passes: bool) -> Self {
        Self { all: 1, left: usize::from(passes) }
    }

    fn bump(&mut self, passes: bool) {
        self.all += 1;
        self.left += usize::from(passes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines, gigabytes, add-on, group, languages and features.
    type Row = (u16, f64, &'static str, &'static str, &'static [&'static str], &'static [&'static str]);

    fn sources() -> Vec<Source> {
        let rows: [Row; 5] = [
            (2160, 30.0, "One", "Alpha", &["en"], &["HDR", "HEVC"]),
            (1080, 9.0, "Two", "Alpha", &["en", "multi"], &["HEVC"]),
            (1080, 1.5, "One", "Beta", &["nl"], &["H.264"]),
            (720, 0.8, "Two", "Gamma", &[], &[]),
            (0, 0.0, "Two", "", &["en"], &[]),
        ];
        rows.into_iter()
            .map(|(lines, gigabytes, addon, group, languages, features)| Source {
                lines: Some(lines).filter(|lines| *lines > 0),
                bytes: Some((gigabytes * 1e9) as u64).filter(|bytes| *bytes > 0),
                addon: addon.into(),
                group: Some(group.to_owned()).filter(|group| !group.is_empty()),
                languages: languages.to_vec(),
                features: features.to_vec(),
                ..Source::default()
            })
            .collect()
    }

    #[test]
    fn only_what_is_chosen_is_left() {
        let sources = sources();
        let left = |choice: Choice| choice.sift(&sources);
        assert_eq!(left(Choice::default()), [0, 1, 2, 3, 4]);
        assert_eq!(left(Choice { quality: Some(Quality::FullHd), ..Choice::default() }), [1, 2]);
        assert_eq!(left(Choice { quality: Some(Quality::Low), ..Choice::default() }), [4]);
        assert_eq!(left(Choice { language: Some("nl"), ..Choice::default() }), [1, 2], "the second has many languages");
        assert_eq!(left(Choice { language: Some("en"), ..Choice::default() }), [0, 1, 3, 4]);
        assert_eq!(left(Choice { size: Some(Range::ALL[0]), ..Choice::default() }), [2, 3, 4], "one does not tell");
        let choice = Choice { addon: Some("One".into()), features: vec!["HEVC", "HDR"], ..Choice::default() };
        assert_eq!(left(choice), [0]);
    }

    #[test]
    fn they_are_sorted_as_asked() {
        let sources = sources();
        let left = |order| Choice { order, ..Choice::default() }.sift(&sources);
        assert_eq!(left(Order::Quality), [0, 1, 2, 3, 4]);
        assert_eq!(left(Order::Largest), [0, 1, 2, 3, 4]);
        assert_eq!(left(Order::Smallest), [3, 2, 1, 0, 4], "what does not tell its size is last");
    }

    #[test]
    fn a_count_tells_how_many_would_be_left() {
        let sources = sources();
        let choice = Choice { addon: Some("Two".into()), quality: Some(Quality::FullHd), ..Choice::default() };
        let counts = choice.counts(&sources);
        assert_eq!(counts.qualities, [(Quality::Uhd, 0), (Quality::FullHd, 1), (Quality::Hd, 1), (Quality::Low, 1)]);
        assert_eq!(counts.addons, [("One".to_owned(), 1), ("Two".to_owned(), 1)]);
        for (code, count) in counts.languages {
            assert_eq!(Choice { language: Some(code), ..choice.clone() }.sift(&sources).len(), count, "{code}");
        }
        for (group, count) in counts.groups {
            assert_eq!(Choice { group: Some(group), ..choice.clone() }.sift(&sources).len(), count);
        }
        assert_eq!(
            counts.features.iter().map(|(_, count)| count).sum::<usize>(),
            1,
            "the only one left has one of them"
        );
        let all = Choice::default().counts(&sources);
        assert_eq!(all.features, [("HDR", 1), ("HEVC", 2), ("H.264", 1)]);
        let places = |counts: Counts| {
            let groups: Vec<_> = counts.groups.into_iter().map(|(group, _)| group).collect();
            (counts.languages.into_iter().map(|(code, _)| code).collect::<Vec<_>>(), groups, counts.features.len())
        };
        assert_eq!(places(choice.counts(&sources)), places(all.clone()), "nothing changes its place");
        assert_eq!(all.sizes.iter().map(|(_, count)| *count).collect::<Vec<_>>(), [2, 1, 1]);
    }

    #[test]
    fn clearing_keeps_the_order() {
        let mut choice =
            Choice { order: Order::Largest, group: Some("Alpha".into()), features: vec!["HDR"], ..Choice::default() };
        assert_eq!(choice.filters(), 2);
        choice.clear();
        assert_eq!(choice, Choice { order: Order::Largest, ..Choice::default() });
    }
}
