//! The words of the app in other languages. English is what stands in the code, and each other language has a
//! file with the same words in it. A word without a translation stays English.
//!
//! The language is chosen once, before anything is shown.

use crate::say;
use chrono::{Datelike as _, NaiveDate, Weekday};
use std::collections::HashMap;
use std::fmt::{Display, Write as _};
use std::sync::OnceLock;

/// The languages there are, by their tags and as they call themselves.
pub const LANGUAGES: [(&str, &str); 25] = [
    ("en", "English"),
    ("nl", "Nederlands"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português (Brasil)"),
    ("da", "Dansk"),
    ("nb", "Norsk bokmål"),
    ("sv", "Svenska"),
    ("fi", "Suomi"),
    ("pl", "Polski"),
    ("cs", "Čeština"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("tr", "Türkçe"),
    ("id", "Bahasa Indonesia"),
    ("vi", "Tiếng Việt"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("th", "ไทย"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh-Hans", "简体中文"),
    ("zh-Hant", "繁體中文"),
];

const FILES: [(&str, &str); 24] = [
    ("nl", include_str!("../words/nl.json")),
    ("de", include_str!("../words/de.json")),
    ("fr", include_str!("../words/fr.json")),
    ("es", include_str!("../words/es.json")),
    ("it", include_str!("../words/it.json")),
    ("pt", include_str!("../words/pt.json")),
    ("ar", include_str!("../words/ar.json")),
    ("cs", include_str!("../words/cs.json")),
    ("da", include_str!("../words/da.json")),
    ("fi", include_str!("../words/fi.json")),
    ("hi", include_str!("../words/hi.json")),
    ("id", include_str!("../words/id.json")),
    ("ja", include_str!("../words/ja.json")),
    ("ko", include_str!("../words/ko.json")),
    ("nb", include_str!("../words/nb.json")),
    ("pl", include_str!("../words/pl.json")),
    ("ru", include_str!("../words/ru.json")),
    ("sv", include_str!("../words/sv.json")),
    ("th", include_str!("../words/th.json")),
    ("tr", include_str!("../words/tr.json")),
    ("uk", include_str!("../words/uk.json")),
    ("vi", include_str!("../words/vi.json")),
    ("zh-Hans", include_str!("../words/zh-Hans.json")),
    ("zh-Hant", include_str!("../words/zh-Hant.json")),
];

type Words = HashMap<&'static str, &'static str>;

static CHOSEN: OnceLock<(&'static str, Words)> = OnceLock::new();

/// The language that comes closest to a tag such as `nl-BE`. Nothing stands for that of Windows.
pub fn tag_of(tag: &str) -> &'static str {
    let system;
    let tag = if tag.is_empty() {
        system = of_system();
        system.as_str()
    } else {
        tag
    };
    let mut parts = tag.split(['-', '_', '.']);
    let own = match parts.next().unwrap_or_default() {
        // Taiwan, Hong Kong and Macao write the old signs.
        own if own.eq_ignore_ascii_case("zh") => {
            let is_old = parts.any(|part| ["hant", "tw", "hk", "mo"].iter().any(|old| part.eq_ignore_ascii_case(old)));
            if is_old { "zh-Hant" } else { "zh-Hans" }
        }
        own if own.eq_ignore_ascii_case("no") || own.eq_ignore_ascii_case("nn") => "nb",
        own => own,
    };
    LANGUAGES.iter().find(|(name, _)| name.eq_ignore_ascii_case(own)).map_or("en", |(name, _)| *name)
}

/// Speaks the language with this tag from now on. Only the first call counts.
pub fn choose(tag: &str) {
    let own = tag_of(tag);
    let found = FILES.iter().find(|(name, _)| *name == own);
    CHOSEN.get_or_init(|| found.map_or(("en", Words::new()), |(name, file)| (*name, read(file))));
}

fn read(file: &'static str) -> Words {
    // It is part of the app, and a test reads all of them.
    serde_json::from_str::<HashMap<String, String>>(file)
        .unwrap_or_default()
        .into_iter()
        .map(|(english, own)| (&*english.leak(), &*turned(own).leak()))
        .collect()
}

/// Where the first Arabic sign is.
fn arabic_in(words: &str) -> Option<usize> {
    words.find(|sign| matches!(sign, '\u{0600}'..='\u{06ff}'))
}

/// Counts as an Arabic letter, and nobody sees it.
const TURN: &str = "\u{200f}";

/// A line goes the way of its first letter. One of Arabic that begins with a name or a number of ours gets a sign
/// nobody sees, so that it still begins at the right.
fn turned(words: String) -> String {
    match arabic_in(&words) {
        Some(at) if words[..at].contains(|sign: char| sign == '{' || sign.is_alphabetic()) => format!("{TURN}{words}"),
        _ => words,
    }
}

/// Facts on one line, with a sign such as ` · ` between them.
pub fn joined(facts: &[impl AsRef<str>], between: &str) -> String {
    let facts: Vec<_> = facts.iter().map(AsRef::as_ref).collect();
    let line = facts.join(between);
    match arabic_in(&line) {
        // Two names would go from left to right together with what is between them.
        Some(_) => turned(facts.join(&format!("{TURN}{between}"))),
        None => line,
    }
}

/// Such as `2 h 16 min`.
pub fn duration(minutes: u64) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => say!("{} min", minutes),
        (hours, 0) => say!("{} h", hours),
        (hours, minutes) => say!("{} h {} min", hours, minutes),
    }
}

/// The tag of the language that is spoken.
pub fn spoken() -> &'static str {
    CHOSEN.get().map_or("en", |(name, _)| name)
}

/// The same in the language of the user. What stands after a `|` only tells two meanings apart.
pub fn t(english: &str) -> &str {
    let own = CHOSEN.get().and_then(|(_, words)| words.get(english).copied());
    own.unwrap_or_else(|| english.split_once('|').map_or(english, |(words, _)| words))
}

/// Whether lines, and with them the whole window, go from right to left.
pub fn is_right_to_left() -> bool {
    spoken() == "ar"
}

/// The fonts of Windows, macOS and Linux for the letters of the language, where Inter lacks them.
pub fn fonts() -> &'static [&'static str] {
    match spoken() {
        "ja" => &["Yu Gothic UI", "Hiragino Sans", "Noto Sans CJK JP"],
        "ko" => &["Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR"],
        "zh-Hans" => &["Microsoft YaHei UI", "PingFang SC", "Noto Sans CJK SC"],
        "zh-Hant" => &["Microsoft JhengHei UI", "PingFang TC", "Noto Sans CJK TC"],
        "ar" => &["Segoe UI", "SF Arabic", "Geeza Pro", "Noto Sans Arabic"],
        "hi" => &["Nirmala UI", "Kohinoor Devanagari", "Noto Sans Devanagari"],
        "th" => &["Leelawadee UI", "Thonburi", "Noto Sans Thai"],
        _ => &[],
    }
}

/// Which of the forms after each other in a translation is for this many. One in English has words of its own,
/// so `1` is never asked here for a language where it is a form of its own only there.
fn form_for(language: &str, count: u64) -> usize {
    let (last, tens) = (count % 10, count % 100);
    match language {
        "ru" | "uk" => match last {
            1 if tens != 11 => 0,
            2..=4 if !(12..=14).contains(&tens) => 1,
            _ => 2,
        },
        "pl" => usize::from(!(2..=4).contains(&last) || (12..=14).contains(&tens)),
        "cs" => usize::from(!(2..=4).contains(&count)),
        "ar" => match tens {
            _ if count == 2 => 0,
            3..=10 => 1,
            11..=99 => 2,
            _ => 3,
        },
        _ => 0,
    }
}

/// One of the forms in a translation such as `фильм|фильма|фильмов`, or the last there is.
fn form(words: &str, at: usize) -> &str {
    words.split('|').nth(at).or_else(|| words.rsplit('|').next()).unwrap_or(words)
}

/// The words for more than one, in the form for this many.
pub fn more(english: &'static str, count: &dyn Display) -> String {
    let count = count.to_string();
    fill(form(t(english), form_for(spoken(), count.parse().unwrap_or_default())), &[&count], &[])
}

/// The language the system is in.
pub fn of_system() -> String {
    #[cfg(windows)]
    {
        let mut tag = [0; 85];
        // SAFETY: Writes into the room it is given.
        let length = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut tag) };
        String::from_utf16_lossy(&tag[..usize::try_from(length.saturating_sub(1)).unwrap_or(0).min(tag.len())])
    }
    #[cfg(not(windows))]
    sys_locale::get_locale().unwrap_or_default()
}

/// Such as `Ada, Bo and Cy`.
pub fn list(names: &[impl AsRef<str>]) -> String {
    let names: Vec<_> = names.iter().map(AsRef::as_ref).collect();
    match &names[..] {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => say!("{first} and {last}"; first = joined(first, comma()), last = last),
    }
}

/// What stands between the parts of a list.
pub fn comma() -> &'static str {
    match spoken() {
        "ja" | "zh-Hans" | "zh-Hant" => "、",
        "ar" => "، ",
        _ => ", ",
    }
}

/// The same with a large first letter, for where a line begins.
pub fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

/// `Today` as it is written within a line. Some languages write days and months large there too.
pub fn within(day: &str) -> String {
    let is_large = matches!(spoken(), "en" | "de" | "id" | "tr" | "vi") && ![t("Today"), t("Yesterday")].contains(&day);
    if is_large { day.to_owned() } else { day.to_lowercase() }
}

// In every language.
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

// In every language.
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

// In every language.
const SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May|short", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn weekday(day: NaiveDate) -> String {
    capital(t(WEEKDAYS[day.weekday().num_days_from_monday() as usize]))
}

/// The day a week begins with, as the system is set up.
pub fn first_weekday() -> Weekday {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
        use windows::core::PCWSTR;
        let mut digit = [0; 4];
        // SAFETY: Writes into the room it is given. No name stands for what the user has set.
        let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut digit)) };
        let first = (length > 0).then(|| char::from_u32(digit[0].into())?.to_digit(10)).flatten();
        first.and_then(|first| Weekday::try_from(first as u8).ok()).unwrap_or(Weekday::Mon)
    }
    #[cfg(not(windows))]
    {
        // As the Unicode CLDR has them, for the languages the app speaks.
        const SUNDAY: &[&str] = &[
            "BR", "CA", "CO", "HK", "ID", "IL", "IN", "JP", "KR", "MX", "PE", "PH", "PT", "SA", "TH", "TW", "US", "VE",
            "ZA",
        ];
        const SATURDAY: &[&str] = &["AE", "DZ", "EG", "IQ", "JO", "KW", "LY", "OM", "QA", "SD", "SY"];
        let tag = of_system();
        let region = tag.split(['-', '_', '.']).skip(1).find(|part| part.len() == 2).unwrap_or_default();
        match region {
            _ if SUNDAY.contains(&region) => Weekday::Sun,
            _ if SATURDAY.contains(&region) => Weekday::Sat,
            _ => Weekday::Mon,
        }
    }
}

/// Such as `21 – 27 December`, or `28 December – 3 January`.
pub fn span(first: NaiveDate, last: NaiveDate) -> String {
    let name = of_month(first);
    let from = day(first);
    let from = if first.month() == last.month() {
        from.trim_end_matches(name).trim_end().trim_end_matches(" de")
    } else {
        &from
    };
    format!("{from} – {}", day(last))
}

pub fn month(day: NaiveDate) -> String {
    capital(form(t(MONTHS[day.month0() as usize]), 0))
}

/// The month as it stands behind a day, for which some languages have a form of its own.
fn of_month(day: NaiveDate) -> &'static str {
    form(t(MONTHS[day.month0() as usize]), 1)
}

pub fn short_month(day: NaiveDate) -> &'static str {
    t(SHORT[day.month0() as usize])
}

/// Such as `3 May`.
pub fn day(day: NaiveDate) -> String {
    say!("{day} {month}"; day = day.day(), month = of_month(day))
}

/// Such as `3 May 2026`.
pub fn full_day(day: NaiveDate) -> String {
    say!("{day} {month} {year}"; day = day.day(), month = of_month(day), year = day.year())
}

// They come from elsewhere, and `t` finds them in the files.
// In every language.
#[allow(dead_code)]
const FROM_ELSEWHERE: &[&str] = &[
    // The genres of all catalogs.
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Thriller",
    "War",
    "Western",
    "Mecha",
    "Psychological",
    "Slice of Life",
    "Sports",
    "Supernatural",
    // How a show stands.
    "Returning Series",
    "Continuing",
    "Ended",
    "Canceled",
    "In Production",
    "Planned",
    "Upcoming",
    // What somebody in a party does.
    "Disconnected",
    "Reconnecting",
    "Away",
    "Loading",
    "Buffering",
    "Paused",
    "Watching",
    // What a server answers.
    "Something went wrong.",
    "Something went wrong. Try again.",
    "Can't reach the server. Check your connection.",
    "Too many attempts. Try again in a few minutes.",
    "Your sign-in expired. Sign in again.",
    "Your sign-in on this device has expired. Sign in again first.",
    "That code is wrong or has expired.",
    "That code is wrong or has expired. Check the code on the TV.",
    "That email address is already used by another account.",
    "An account can have up to 5 profiles.",
    "That watch party code isn't valid.",
    "Paste a link to a video.",
    "That link is too long.",
    "That isn't a link. Links start with https://",
    "Only web links (https://) can be watched together.",
    "This link has a sign-in in it. It would be shown to everyone, so it isn't shared.",
    "Friends didn't turn on. Try again.",
    "No one has that friend code. Check it with your friend.",
    "Friend lists are full at 50 friends (100 with requests and blocks), yours or theirs.",
    "You have 20 requests waiting for an answer. Withdraw one to send another.",
    "Too many friend codes nobody has were tried. Try again in an hour.",
    "That's a lot of invites at once. Try again in a few minutes.",
    "You aren't friends with that profile.",
    // What is in a party.
    "Only the host controls playback in this party.",
    "synced everyone",
    "was removed",
    "was removed by the host",
    "joined",
    "is now the host",
    "left",
];

/// Puts values into words. Those without a name go where `{}` stands, one after the other.
pub fn fill(words: &str, values: &[&dyn Display], named: &[(&str, &dyn Display)]) -> String {
    let mut all = String::with_capacity(words.len() + 16);
    let (mut rest, mut values) = (words, values.iter());
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, after)) = after.split_once('}') else { break };
        all.push_str(before);
        let value = if name.is_empty() {
            values.next()
        } else {
            named.iter().find(|(own, _)| *own == name).map(|(_, value)| value)
        };
        match value {
            Some(value) => {
                let _ = write!(&mut all, "{value}");
            }
            None => all.push_str(name),
        }
        rest = after;
    }
    all.push_str(rest);
    all
}

/// The words for one of something or for more, with their number.
#[macro_export]
macro_rules! many {
    ($count:expr; $one:literal, $more:literal) => {
        match $count {
            1 => $crate::words::t($one).to_owned(),
            count => $crate::words::more($more, &count),
        }
    };
}

/// Like `format!`, in the language of the user. Values with a name come after a `;`.
#[macro_export]
macro_rules! say {
    ($words:literal $(, $value:expr)* $(; $($name:ident = $named:expr),+)? $(,)?) => {
        $crate::words::fill($crate::words::t($words), &[$(&$value),*], &[$($((stringify!($name), &$named)),+)?])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_lines_begin_at_the_right() {
        assert_eq!(turned("نوع: {}".into()), "نوع: {}");
        assert_eq!(turned("{} دقيقة".into()), "\u{200f}{} دقيقة");
        assert_eq!(joined(&["Ada Lee", "Bo Chen"], "، "), "\u{200f}Ada Lee\u{200f}، Bo Chen");
        assert_eq!(joined(&["1080p", "HDR"], " · "), "1080p · HDR");
    }

    #[test]
    fn a_time_is_told_in_hours_and_minutes() {
        assert_eq!([22, 120, 136].map(duration), ["22 min", "2 h", "2 h 16 min"]);
    }

    #[test]
    fn values_go_where_they_belong() {
        let name = "Ada";
        assert_eq!(say!("{name} has {} of {}", 3, 4; name = name), "Ada has 3 of 4");
        assert_eq!(fill("{} von {name}", &[&3], &[("name", &"Ada")]), "3 von Ada");
        assert_eq!(fill("no {end", &[], &[]), "no {end");
        assert_eq!(
            (many!(1; "1 title", "{} titles"), many!(3; "1 title", "{} titles")),
            ("1 title".into(), "3 titles".into())
        );
        assert_eq!(
            ["nl-BE", "zh-CN", "zh_TW.UTF-8", "zh-Hant-HK", "no", "nn-NO", "xx"].map(tag_of),
            ["nl", "zh-Hans", "zh-Hant", "zh-Hant", "nb", "nb", "en"]
        );
        assert_eq!((t("Show|open"), list(&["Ada", "Bo", "Cy"])), ("Show", "Ada, Bo and Cy".into()));
    }

    #[test]
    fn numbers_choose_their_form() {
        let of = |language: &str, words: &str, counts: &[u64]| {
            counts.iter().map(|count| form(words, form_for(language, *count)).to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(
            of("ru", "a|b|c", &[0, 2, 5, 11, 12, 21, 22, 101, 111]),
            ["c", "b", "c", "c", "c", "a", "b", "a", "c"]
        );
        assert_eq!(of("pl", "b|c", &[0, 2, 5, 12, 21, 22]), ["c", "b", "c", "c", "c", "b"]);
        assert_eq!(of("cs", "b|c", &[0, 2, 4, 5, 22]), ["c", "b", "b", "c", "c"]);
        assert_eq!(
            of("ar", "a|b|c|d", &[0, 2, 3, 10, 11, 99, 100, 102, 103]),
            ["d", "a", "b", "b", "c", "c", "d", "d", "b"]
        );
        assert_eq!(of("ja", "a", &[0, 2, 5]), ["a", "a", "a"]);
        assert_eq!(
            (form("Januar", 1), form("styczeń|stycznia", 1), form("styczeń|stycznia", 0)),
            ("Januar", "stycznia", "styczeń")
        );
    }

    #[test]
    fn every_language_has_all_words_and_their_places() {
        let places = |words: &str| {
            let mut places: Vec<_> =
                words.split('{').skip(1).filter_map(|part| Some(part.split_once('}')?.0.to_owned())).collect();
            places.sort();
            places
        };
        let of = |tag: &str| read(FILES.iter().find(|(name, _)| *name == tag).unwrap().1);
        let first = of("nl");
        assert!(first.len() > 400);
        for (tag, _) in FILES {
            let words = of(tag);
            let missing: Vec<_> = first.keys().filter(|english| !words.contains_key(*english)).collect();
            assert!(missing.is_empty() && words.len() == first.len(), "{tag} lacks {missing:?}");
            for (english, own) in words {
                let forms: Vec<_> = own.split('|').collect();
                let most = match (tag, places(english).len()) {
                    // The months, which have none.
                    ("ru" | "uk" | "pl" | "cs" | "fi", 0) => 2,
                    ("ru" | "uk", 1) => 3,
                    ("pl" | "cs", 1) => 2,
                    ("ar", 1) => 4,
                    _ => 1,
                };
                assert!(forms.len() == 1 || forms.len() == most, "{tag}: {own}");
                // Two of something are one word in Arabic, without the number.
                let numbered = &forms[usize::from(tag == "ar" && forms.len() > 1)..];
                assert!(numbered.iter().all(|form| places(form) == places(english)), "{tag}: {own}");
                assert_eq!(english.starts_with(' '), own.starts_with(' '), "{tag}: {own}");
            }
        }
    }

    /// All words the code marks are in the files, and nothing else is.
    #[test]
    fn the_files_have_the_words_of_the_code() {
        let mut marked = std::collections::BTreeSet::new();
        let mut folders = vec![std::path::PathBuf::from("src"), "../app/src".into()];
        while let Some(folder) = folders.pop() {
            for file in std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()) {
                if file.is_dir() {
                    folders.push(file);
                    continue;
                }
                if file.extension().is_none_or(|kind| kind != "rs") {
                    continue;
                }
                let code = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
                let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
                for mark in ["t(", "say!("] {
                    for (at, _) in code.match_indices(mark) {
                        let is_other = code[..at]
                            .ends_with(|letter: char| letter.is_alphanumeric() || letter == '_' || letter == '.');
                        if let Some(words) =
                            code[at + mark.len()..].trim_start().strip_prefix('"').filter(|_| !is_other)
                        {
                            marked.insert(literal(words).0);
                        }
                    }
                }
                // Both words of `many!`, and all of a table except for the ids in it.
                for part in code.split("many!(").skip(1) {
                    marked.extend(literals(part).take(2));
                }
                for table in code.split("// In every language.\n").skip(1) {
                    let table = table.split(";\n").next().unwrap();
                    let is_said = |words: &String| {
                        table.contains("FROM_ELSEWHERE")
                            || words.starts_with(|letter: char| letter.is_uppercase() || letter.is_numeric())
                    };
                    marked.extend(literals(table).filter(is_said));
                }
            }
        }
        let known = read(FILES[0].1);
        let missing: Vec<_> = marked.iter().filter(|words| !known.contains_key(words.as_str())).collect();
        assert!(missing.is_empty(), "nobody translated {missing:#?}");
        let unused: Vec<_> = known.keys().filter(|words| !marked.contains(**words)).collect();
        assert!(unused.is_empty(), "nobody says {unused:#?}");
    }

    fn literals(code: &str) -> impl Iterator<Item = String> {
        let mut rest = code;
        std::iter::from_fn(move || {
            let (words, after) = literal(rest.split_once('"')?.1);
            rest = after;
            Some(words)
        })
    }

    /// What a literal means, from after its first quote, and what comes after it.
    fn literal(code: &str) -> (String, &str) {
        let (mut words, mut letters) = (String::new(), code.chars());
        while let Some(letter) = letters.next() {
            match letter {
                '"' => break,
                '\\' => match letters.next() {
                    // A line that goes on.
                    Some('\n' | '\r') => {
                        let rest = letters.as_str().trim_start();
                        letters = rest.chars();
                    }
                    Some('n') => words.push('\n'),
                    Some(other) => words.push(other),
                    None => break,
                },
                letter => words.push(letter),
            }
        }
        (words, letters.as_str())
    }
}
