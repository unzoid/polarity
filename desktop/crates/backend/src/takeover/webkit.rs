//! What a page kept in a web view of macOS or Linux, which is a database with one table. It is only read.

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const FILE: &str = "localstorage.sqlite3";
/// Older versions had a file for each page, with its address as the name.
const KIND: &str = "localstorage";
/// How deep below the folder of a web view it may lie.
const DEPTH: usize = 7;
/// Folders with very many files, none of which is one of these.
const OTHERS: [&str; 4] = ["WebKitCache", "CacheStorage", "NetworkCache", "downloads"];

/// All that the page kept in the web view whose files are somewhere in `web`.
pub fn read(web: &Path) -> anyhow::Result<HashMap<String, String>> {
    let mut files = Vec::new();
    if !web.try_exists()? {
        return Ok(HashMap::new());
    }
    look(web, DEPTH, &mut files)?;
    files.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    let mut unreadable = None;
    for (_, file) in files {
        match all(&file) {
            Ok(kept) if kept.keys().any(|key| key.starts_with("polar.")) => return Ok(kept),
            Ok(_) => {}
            Err(error) => unreadable = Some(error),
        }
    }
    if let Some(error) = unreadable {
        return Err(error.into());
    }
    Ok(HashMap::new())
}

fn look(folder: &Path, depth: usize, files: &mut Vec<(SystemTime, PathBuf)>) -> std::io::Result<()> {
    for file in std::fs::read_dir(folder)? {
        let file = file?;
        let (path, name) = (file.path(), file.file_name());
        if file.file_type()?.is_dir() {
            if depth > 0 && !OTHERS.iter().any(|other| name == *other) {
                look(&path, depth - 1, files)?;
            }
        } else if name == FILE || path.extension().is_some_and(|kind| kind == KIND) {
            // What came last is in a file of its own beside it.
            let mut beside = path.clone().into_os_string();
            beside.push("-wal");
            let changed = |path: &Path| path.metadata().and_then(|about| about.modified()).ok();
            files.push((changed(&path).max(changed(beside.as_ref())).unwrap_or(SystemTime::UNIX_EPOCH), path));
        }
    }
    Ok(())
}

fn all(file: &Path) -> rusqlite::Result<HashMap<String, String>> {
    let kept = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    kept.busy_timeout(Duration::from_secs(3))?;
    let mut all = kept.prepare("SELECT key, value FROM ItemTable")?;
    let pairs = all.query_map([], |row| Ok((row.get(0)?, text(row.get_ref(1)?))))?;
    pairs.collect()
}

fn text(value: ValueRef) -> String {
    let bytes = match value {
        ValueRef::Text(text) => return String::from_utf8_lossy(text).into_owned(),
        ValueRef::Blob(bytes) => bytes,
        _ => return String::new(),
    };
    let units: Vec<_> = bytes.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::web;
    use super::*;

    /// A file as a web view has it, which stays open.
    pub fn write(file: &Path, all: &HashMap<String, String>) -> Connection {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let open = Connection::open(file).unwrap();
        open.pragma_update(None, "journal_mode", "WAL").unwrap();
        open.execute_batch("CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL)")
            .unwrap();
        for (name, value) in all {
            let units: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
            open.execute("INSERT INTO ItemTable VALUES (?1, ?2)", (name, units)).unwrap();
        }
        open
    }

    #[test]
    fn the_last_page_of_ours_is_found_among_all_others() {
        let root = std::env::temp_dir().join(format!("polarity-webkit-{}", std::process::id()));
        assert!(read(&root).unwrap().is_empty());
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(FILE), "not a database").unwrap();
        assert!(read(&root).is_err());
        std::fs::remove_file(root.join(FILE)).unwrap();
        let one = |name: &str, value: &str| HashMap::from([(name.to_owned(), value.to_owned())]);
        let written = web();
        // Some of it is only in the file beside each, as long as they are open.
        let _open = [
            write(&root.join("LocalStorage/tauri_localhost_0.localstorage"), &one("polar.volume", "0.1")),
            write(&root.join("WebsiteData/Default/a/a/LocalStorage/localstorage.sqlite3"), &written),
            write(&root.join("WebsiteData/Default/b/b/LocalStorage/localstorage.sqlite3"), &one("else", "0.2")),
            write(&root.join("NetworkCache/localstorage.sqlite3"), &one("polar.volume", "0.3")),
        ];
        std::fs::write(root.join("WebsiteData/Default/localstorage.sqlite3"), "not one").unwrap();
        let before = SystemTime::now() - Duration::from_secs(60);
        for beside in ["", "-wal"] {
            let file = root.join(format!("LocalStorage/tauri_localhost_0.localstorage{beside}"));
            std::fs::File::options().write(true).open(file).unwrap().set_modified(before).unwrap();
        }
        assert_eq!(read(&root).unwrap(), written);
        drop(_open);
        std::fs::remove_dir_all(root).ok();
    }
}
