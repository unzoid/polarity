//! Safe, collision-free file names for player screenshots.

use std::path::{Path, PathBuf};

const TITLE_MAX: usize = 80;

pub fn shot_name(title: &str, at: f64) -> String {
    let clean: String =
        title.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let mut words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > TITLE_MAX {
        words = words.chars().take(TITLE_MAX).collect::<String>().trim_end().to_owned();
    }
    let words = words.trim_end_matches(['.', ' ']).trim_start_matches('.').to_owned();
    let stem = words.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    let title = if words.is_empty() || reserved { "Screenshot" } else { &words };
    let secs = if at.is_finite() && at > 0.0 { at as u64 } else { 0 };
    format!("{title} {:02}.{:02}.{:02}.jpg", secs / 3600, secs / 60 % 60, secs % 60)
}

pub fn unused_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "jpg"));
    (2..).map(|n| dir.join(format!("{stem} ({n}).{ext}"))).find(|p| !p.exists()).expect("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_sanitizes_shot_names() {
        for (title, at, want) in [
            ("Big Buck Bunny", 754.6, "Big Buck Bunny 00.12.34.jpg"),
            ("S1:E2 · A Title", 3725.0, "S1 E2 · A Title 01.02.05.jpg"),
            ("Film", f64::NAN, "Film 00.00.00.jpg"),
            ("...", 1.0, "Screenshot 00.00.01.jpg"),
            ("CON", 1.0, "Screenshot 00.00.01.jpg"),
            ("com1", 1.0, "Screenshot 00.00.01.jpg"),
            ("Console", 1.0, "Console 00.00.01.jpg"),
            ("Ends with a dot.", 1.0, "Ends with a dot 00.00.01.jpg"),
        ] {
            assert_eq!(shot_name(title, at), want);
        }
        for evil in ["../../x", "..\\..\\x", "C:\\Windows\\x", "a/b", "\u{0}x\n"] {
            let name = shot_name(evil, 1.0);
            assert!(!name.contains(['/', '\\', ':']) && !name.starts_with('.') && !name.contains('\u{0}'), "{name}");
        }
        assert!(shot_name(&"x".repeat(500), 1.0).len() < 100);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("polar-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unused_path(&dir, "Film 00.00.01.jpg");
        assert_eq!(first, dir.join("Film 00.00.01.jpg"));
        std::fs::write(&first, b"x").unwrap();
        assert_eq!(unused_path(&dir, "Film 00.00.01.jpg"), dir.join("Film 00.00.01 (2).jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
