//! A data file that moved between versions: the downloads list from roaming to local app data
//! (test report 1 item 29), `polar.json` renamed `polarity.json` (#40).
//!
//! [`take_over`] copies the old file to its new place once, then renames the old one to
//! `<name>.moved` so nothing is left that looks current but is read by nobody (re-test 2). The
//! copy is written whole or not at all ([`write_atomic`]), and the rename comes only after it
//! exists; a copy that fails leaves the old file as it was. [`take_over_or_keep`] says which file
//! to read afterwards.

use std::io;
use std::path::{Path, PathBuf};

use crate::saver::write_atomic;

/// What [`take_over`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum TakeOver {
    /// No old file (or it is the new one): nothing to do.
    Nothing,
    /// Copied to the new place, the old one renamed.
    Moved,
    /// The new place already had a list (an earlier version copied it): the old one renamed only.
    Retired,
}

/// The name the old file gets once the new one is in place.
pub fn retired_name(old: &Path) -> PathBuf {
    let mut name = old.file_name().unwrap_or_default().to_os_string();
    name.push(".moved");
    old.with_file_name(name)
}

/// Moves `old` to `new` as described in the module notes.
pub fn take_over(old: &Path, new: &Path) -> io::Result<TakeOver> {
    if old == new || !old.is_file() {
        return Ok(TakeOver::Nothing);
    }
    let done = if new.exists() {
        TakeOver::Retired
    } else {
        write_atomic(new, &std::fs::read(old)?)?;
        TakeOver::Moved
    };
    std::fs::rename(old, retired_name(old))?;
    Ok(done)
}

/// [`take_over`], then the file to read: the new one, unless the takeover failed before it existed
/// (the old file couldn't be read, the disk is full). Then the old one stays in use this time, so
/// the app reads it (or says it can't) rather than starting empty, and the next start tries again.
pub fn take_over_or_keep(old: &Path, new: &Path) -> (PathBuf, io::Result<TakeOver>) {
    let done = take_over(old, new);
    let path = if done.is_err() && !new.is_file() { old } else { new };
    (path.to_path_buf(), done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("polar-moved-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("old")).unwrap();
        dir
    }

    #[test]
    fn takeover_moves_retires_handles_failures_and_same_path() {
        let dir = scratch("all");
        let (old, new) = (dir.join("old/downloads.json"), dir.join("new/downloads.json"));
        std::fs::write(&old, b"[1]").unwrap();
        assert_eq!(take_over(&old, &old).unwrap(), TakeOver::Nothing);
        assert_eq!(take_over(&old, &new).unwrap(), TakeOver::Moved);
        assert_eq!(
            (std::fs::read(&new).unwrap(), !old.exists(), std::fs::read(retired_name(&old)).unwrap()),
            (b"[1]".to_vec(), true, b"[1]".to_vec())
        );
        assert_eq!(take_over(&old, &new).unwrap(), TakeOver::Nothing);

        // Existing destination keeps new file and retires old.
        let (old2, new2) = (dir.join("old/retire.json"), dir.join("new/retire.json"));
        std::fs::write(&old2, b"[old]").unwrap();
        std::fs::write(&new2, b"[new]").unwrap();
        assert_eq!(take_over(&old2, &new2).unwrap(), TakeOver::Retired);
        assert!(std::fs::read(&new2).unwrap() == b"[new]" && !old2.exists() && retired_name(&old2).exists());

        // Failed copy leaves old file intact and take_over_or_keep keeps old path.
        let old3 = dir.join("old/fail.json");
        std::fs::write(&old3, b"{}").unwrap();
        std::fs::write(dir.join("blocked"), b"").unwrap();
        assert!(
            take_over(&old3, &dir.join("blocked/fail.json")).is_err() && old3.exists() && !retired_name(&old3).exists()
        );
        let (path, done) = take_over_or_keep(&old3, &dir.join("blocked/polarity.json"));
        assert!(done.is_err() && path == old3 && old3.exists());

        // polar.json -> polarity.json rename + fresh dir.
        let (old4, new4) = (dir.join("old/polar.json"), dir.join("old/polarity.json"));
        std::fs::write(&old4, b"{\"version\":1}").unwrap();
        let (path, done) = take_over_or_keep(&old4, &new4);
        assert_eq!((path, done.unwrap()), (new4.clone(), TakeOver::Moved));
        assert!(std::fs::read(&new4).unwrap() == b"{\"version\":1}" && !old4.exists() && retired_name(&old4).exists());
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&new4).unwrap().permissions()) & 0o777,
            0o600
        );
        assert_eq!(take_over_or_keep(&old4, &new4).1.unwrap(), TakeOver::Nothing);
        let fresh = dir.join("fresh");
        assert_eq!(
            take_over_or_keep(&fresh.join("polar.json"), &fresh.join("polarity.json")).0,
            fresh.join("polarity.json")
        );
    }
}
