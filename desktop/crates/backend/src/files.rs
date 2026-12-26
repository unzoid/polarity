//! Films from the user's own computer. They are known by where they are, and nobody else is asked about them.

use crate::sources::Source;
use crate::title::{Kind, Title};
use std::path::{Path, PathBuf};

const FILMS: &[&str] = &[
    "mkv", "mp4", "m4v", "mov", "webm", "avi", "wmv", "flv", "ts", "m2ts", "mts", "mpg", "mpeg", "vob", "ogv", "3gp",
    "divx",
];
const SUBTITLES: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "sup"];
/// What the id of such a title begins with.
const MARK: &str = "file:";

fn is_one_of(path: &Path, known: &[&str]) -> bool {
    path.extension()
        .and_then(|end| end.to_str())
        .is_some_and(|end| known.iter().any(|known| known.eq_ignore_ascii_case(end)))
}

pub fn is_film(path: &Path) -> bool {
    is_one_of(path, FILMS)
}

pub fn is_subtitles(path: &Path) -> bool {
    is_one_of(path, SUBTITLES)
}

/// The file a title is, if it is one.
pub fn path_of(id: &str) -> Option<&Path> {
    id.strip_prefix(MARK).map(Path::new)
}

/// The films before and after one in its folder, by their names as people sort them.
pub fn beside(path: &Path) -> [Option<PathBuf>; 2] {
    let Some(files) = path.parent().and_then(|folder| std::fs::read_dir(folder).ok()) else { return [None, None] };
    let mut films: Vec<_> = files.filter_map(|file| Some(file.ok()?.path())).filter(|file| is_film(file)).collect();
    films.sort_by_cached_key(|film| sorted_by(film));
    let Some(own) = films.iter().position(|film| film == path) else { return [None, None] };
    [own.checked_sub(1), Some(own + 1)].map(|index| films.get(index?).cloned())
}

/// Letters and numbers in turn, so that 10 comes after 9.
fn sorted_by(film: &Path) -> Vec<(String, u64)> {
    let mut parts = vec![(String::new(), 0_u64)];
    let mut in_number = false;
    for letter in film.file_stem().unwrap_or_default().to_string_lossy().chars().flat_map(char::to_lowercase) {
        if let Some(digit) = letter.to_digit(10) {
            let number = &mut parts.last_mut().expect("there is always one").1;
            *number = number.saturating_mul(10).saturating_add(digit.into());
            in_number = true;
        } else {
            if std::mem::take(&mut in_number) {
                parts.push((String::new(), 0));
            }
            parts.last_mut().expect("there is always one").0.push(letter);
        }
    }
    parts
}

/// Whether two files look like parts of one thing, which are told apart by a number.
pub fn is_series(one: &Path, other: &Path) -> bool {
    let [one, other] = [one, other].map(sorted_by);
    let same = one.iter().zip(&other).take_while(|(one, other)| one == other).count();
    let named = one.iter().take(same + 1).any(|(letters, _)| letters.chars().any(char::is_alphabetic));
    named && one.get(same).zip(other.get(same)).is_some_and(|(one, other)| one.0 == other.0)
}

/// The user's own folder for videos.
#[cfg(windows)]
pub fn videos() -> PathBuf {
    static VIDEOS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    VIDEOS
        .get_or_init(|| {
            use windows::Win32::System::Com::CoTaskMemFree;
            use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
            // SAFETY: The text ends with a zero, and is copied before it is given back.
            let known = unsafe {
                SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok().and_then(|text| {
                    let path = text.to_string().ok();
                    CoTaskMemFree(Some(text.0.cast()));
                    path
                })
            };
            known.map_or_else(|| std::env::home_dir().unwrap_or_default().join("Videos"), PathBuf::from)
        })
        .clone()
}

#[cfg(not(windows))]
pub fn videos() -> PathBuf {
    static VIDEOS: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    VIDEOS.get_or_init(|| std::env::home_dir().unwrap_or_default().join("Videos")).clone()
}

impl Title {
    pub fn of_file(path: &Path) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        // Names of releases have dots where others have spaces.
        let name = if name.contains(' ') { name.into_owned() } else { name.replace(['.', '_'], " ") };
        Self {
            kind: Kind::Movie,
            id: format!("{MARK}{}", path.display()),
            name,
            imdb: None,
            tmdb: None,
            year: None,
            rating: None,
            genres: Vec::new(),
            overview: None,
            certification: None,
            wide: vec![format!("{}{}", crate::pictures::FILM, path.display())],
            logo: None,
            anime: false,
            note: None,
            airs: None,
            is_written: false,
            season: None,
        }
    }

    pub fn is_file(&self) -> bool {
        path_of(&self.id).is_some()
    }
}

impl Source {
    pub fn of_file(path: PathBuf) -> Self {
        Self { file: Some(path), ..Self::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_found_again_by_the_id_of_its_title() {
        let folder = if cfg!(windows) { r"D:\Films\" } else { "/films/" };
        let file = format!("{folder}Big.Buck.Bunny.2008.1080p.MKV");
        let path = Path::new(&file);
        assert!(is_film(path) && !is_subtitles(path));
        let title = Title::of_file(path);
        assert_eq!(title.name, "Big Buck Bunny 2008 1080p");
        assert_eq!(path_of(&title.id), Some(path));
        assert!(title.is_file() && title.art_key().is_none(), "nobody is asked for its pictures");
        assert_eq!(title.wide, [format!("film:{file}")]);
        assert_eq!(Title::of_file(Path::new("Our trip v1.2.mp4")).name, "Our trip v1.2");
        assert_eq!(path_of("tt0111161"), None);
        assert!(!is_film(Path::new("list.m3u")) && !is_film(Path::new("mkv")));
    }

    #[test]
    fn films_of_a_folder_follow_each_other() {
        let folder = std::env::temp_dir().join(format!("polarity-beside-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["Show 10.mkv", "show 9.mkv", "Show 2.mp4", "Show 9.srt", "Another.mkv"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let of =
            |name: &str| beside(&folder.join(name)).map(|film| Some(film?.file_name()?.to_string_lossy().into_owned()));
        assert_eq!(of("show 9.mkv"), [Some("Show 2.mp4".into()), Some("Show 10.mkv".into())]);
        assert_eq!(of("Another.mkv"), [None, Some("Show 2.mp4".into())]);
        assert_eq!(of("Show 10.mkv")[1], None);
        assert_eq!(of("gone.mkv"), [None, None]);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_parts_of_one_thing_follow_by_themselves() {
        let is = |one: &str, other: &str| is_series(Path::new(one), Path::new(other));
        assert!(is("Test.Show.S01E01.First.1080p.mkv", "Test.Show.S01E02.Second.1080p.mkv"));
        assert!(is("Trip part 1.mp4", "Trip part 2.mp4"));
        assert!(!is("Alpha.mkv", "Beta.mkv"));
        assert!(!is("Test 1.mkv", "Other 2.mkv"));
        assert!(!is("2001.mkv", "2002.mkv"), "a name without letters tells nothing");
    }
}
