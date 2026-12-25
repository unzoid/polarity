//! What happened, in a file for when something goes wrong. No link, path of a home or key gets into it.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

pub const NAME: &str = "polarity.log";
const BEFORE: &str = "polarity.before.log";
/// How large the file gets, and the one before it.
const MOST: usize = 1 << 20;

/// Writes to the file, and to whoever started the app from a console.
#[derive(Clone)]
pub struct Log {
    pages: Arc<Mutex<Pages>>,
    homes: Option<Arc<[Box<str>; 3]>>,
    stderr_dead: Arc<AtomicBool>,
}

struct Pages {
    folder: PathBuf,
    file: File,
    written: usize,
}

impl Pages {
    /// A new file. The one that was there is kept beside it.
    fn turn(folder: &Path) -> io::Result<File> {
        let path = folder.join(NAME);
        if path.exists() {
            std::fs::rename(&path, folder.join(BEFORE)).ok();
        }
        File::create(path)
    }

    fn write(&mut self, bytes: &[u8]) {
        // What happened last is what one looks for.
        if self.written + bytes.len() > MOST
            && let Ok(file) = Self::turn(&self.folder)
        {
            (self.file, self.written) = (file, 0);
        }
        self.file.write_all(bytes).ok();
        self.written += bytes.len();
    }
}

impl Log {
    /// Begins a new file. That of the last time is kept beside it.
    pub fn open(folder: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let pages = Pages { file: Pages::turn(folder)?, folder: folder.to_owned(), written: 0 };
        // Paths inside of other messages have their backslashes doubled or turned to slashes.
        let home = std::env::home_dir().and_then(|home| home.into_os_string().into_string().ok());
        let homes = home.filter(|home| home.len() > 3).map(|home| {
            Arc::new([
                home.replace('\\', "\\\\").into_boxed_str(),
                home.replace('\\', "/").into_boxed_str(),
                home.into_boxed_str(),
            ])
        });
        Ok(Self { pages: Arc::new(Mutex::new(pages)), homes, stderr_dead: Arc::new(AtomicBool::new(false)) })
    }

    /// One message, whole.
    pub fn line(&self) -> Line {
        Line { log: self.clone(), text: Vec::with_capacity(192) }
    }
}

pub struct Line {
    log: Log,
    text: Vec<u8>,
}

impl Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let raw = String::from_utf8_lossy(&self.text);
        let text = clean_with(&raw, self.log.homes.as_deref());
        let bytes = text.as_bytes();
        if !self.log.stderr_dead.load(Ordering::Relaxed) && io::stderr().write_all(bytes).is_err() {
            self.log.stderr_dead.store(true, Ordering::Relaxed);
        }
        self.log.pages.lock().unwrap_or_else(PoisonError::into_inner).write(bytes);
    }
}

fn has_key_run(text: &str) -> bool {
    let mut run = 0usize;
    let mut has_digit = false;
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() {
            run += 1;
            has_digit |= byte.is_ascii_digit();
            if run >= 24 && has_digit {
                return true;
            }
        } else {
            run = 0;
            has_digit = false;
        }
    }
    false
}

/// Leaves out what should not be passed on: all of a link but its host, hashes and keys, and whose
/// computer this is.
fn clean_with<'a>(text: &'a str, homes: Option<&[Box<str>; 3]>) -> Cow<'a, str> {
    let has_home = homes.is_some_and(|homes| homes.iter().any(|home| text.contains(home.as_ref())));
    let has_url_or_key = text.contains("://") || text.contains("magnet:") || has_key_run(text);
    if !has_home && !has_url_or_key {
        return Cow::Borrowed(text);
    }
    let mut owned = Cow::Borrowed(text);
    if has_home && let Some(homes) = homes {
        for home in homes {
            let home = home.as_ref();
            if owned.contains(home) {
                owned = Cow::Owned(owned.replace(home, "~"));
            }
        }
    }
    if !has_url_or_key {
        return owned;
    }
    let is_end = |letter: char| {
        letter.is_whitespace() || matches!(letter, '"' | '\'' | '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '`')
    };
    let mut cleaned = String::with_capacity(owned.len());
    for part in owned.split_inclusive(is_end) {
        let word = part.trim_end_matches(is_end);
        match word.split_once("://") {
            Some((scheme, rest)) => {
                let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
                let host = host.rsplit('@').next().unwrap_or_default();
                // Names of other computers at home have no such end.
                let is_public = host.rsplit_once('.').is_some_and(|(_, end)| {
                    end.len() > 1 && end.bytes().all(|letter| letter.is_ascii_alphabetic()) && end != "local"
                });
                cleaned.push_str(scheme);
                cleaned.push_str("://");
                cleaned.push_str(if is_public { host } else { "…" });
                if is_public && rest.len() > host.len() {
                    cleaned.push_str("/…");
                }
            }
            None if word.starts_with("magnet:") => cleaned.push_str("magnet:…"),
            None => push_without_keys(&mut cleaned, word),
        }
        cleaned.push_str(&part[word.len()..]);
    }
    Cow::Owned(cleaned)
}

#[cfg(test)]
fn clean(text: &str, home: Option<&str>) -> String {
    let homes = home.map(|home| {
        [
            home.replace('\\', "\\\\").into_boxed_str(),
            home.replace('\\', "/").into_boxed_str(),
            home.to_owned().into_boxed_str(),
        ]
    });
    clean_with(text, homes.as_ref()).into_owned()
}

/// Long runs of letters and digits are hashes or keys.
fn push_without_keys(cleaned: &mut String, word: &str) {
    for part in word.split_inclusive(|letter: char| !letter.is_ascii_alphanumeric()) {
        let run = part.trim_end_matches(|letter: char| !letter.is_ascii_alphanumeric());
        let is_key = run.len() >= 24 && run.bytes().any(|letter| letter.is_ascii_digit());
        cleaned.push_str(if is_key { "…" } else { run });
        cleaned.push_str(&part[run.len()..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_can_be_passed_on() {
        let clean = |text| clean(text, Some(r"C:\Users\somebody"));
        assert_eq!(
            clean("error sending request for url (https://user:word@api.example.org/key=abc/stream.json?token=1)\n"),
            "error sending request for url (https://api.example.org/…)\n"
        );
        assert_eq!(clean("GET http://192.168.1.20:7000/manifest.json failed"), "GET http://… failed");
        assert_eq!(clean("GET http://nas:7000/a"), "GET http://…");
        assert_eq!(clean("magnet:?xt=urn:btih:abc&dn=name gone"), "magnet:… gone");
        assert_eq!(clean("torrent 0123456789abcdef0123456789abcdef01234567: no peers"), "torrent …: no peers");
        assert_eq!(clean(r#"open "C:\\Users\\somebody\\a.json""#), r#"open "~\\a.json""#);
        assert_eq!(clean(r"open C:\Users\somebody\a.json, C:/Users/somebody/b"), r"open ~\a.json, ~/b");
        let plain = "2026-12-23T16:00:00.123456Z  WARN polarity::store: the list was not saved, os error 5\n";
        assert_eq!(clean(plain), plain);
    }

    #[test]
    fn the_file_of_the_last_time_is_kept() {
        let folder = std::env::temp_dir().join(format!("polarity-log-{}", std::process::id()));
        for text in ["first\n", "second\n"] {
            Log::open(&folder).unwrap().line().write_all(text.as_bytes()).unwrap();
        }
        assert_eq!(std::fs::read_to_string(folder.join(BEFORE)).unwrap(), "first\n");
        assert_eq!(std::fs::read_to_string(folder.join(NAME)).unwrap(), "second\n");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_newest_lines_are_always_there() {
        let folder = std::env::temp_dir().join(format!("polarity-log-full-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut pages = Pages { file: Pages::turn(&folder).unwrap(), folder: folder.clone(), written: 0 };
        let most = vec![b'a'; MOST - 4];
        for bytes in [&most[..], b"b\n", b"last\n", b"c\n"] {
            pages.write(bytes);
        }
        assert_eq!(std::fs::read(folder.join(BEFORE)).unwrap().len(), MOST - 2);
        assert_eq!(std::fs::read_to_string(folder.join(NAME)).unwrap(), "last\nc\n");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
