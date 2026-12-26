//! Tauri-free application core shared by Polarity's desktop, Android, and native Apple apps.

pub mod account;
pub mod anime;
pub mod calendar;
pub mod catalog;
pub mod core;
pub mod downloads;
pub mod episode_ratings;
pub mod friends;
pub mod imdb;
pub mod introdb;
pub mod locks;
pub mod notifications;
pub mod party;
pub mod platform;
pub mod playback;
pub mod playlists;
pub mod ratings;
pub mod seekr;
pub mod store;
pub mod title_match;
pub mod trackers;
pub mod trailers;

pub use crate::account::{AccountStatus, TvClaimOutcome};
pub use crate::core::{AppCore, AppError, SearchResults, StreamsResult, SubtitleOption};
pub use crate::platform::{AppEvent, ArcSecretStore, EventSink, NoopEventSink, NoopSecretStore, PlatformPaths};

/// Basic build and runtime metadata reported by the shared Rust core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreInfo {
    /// Workspace package version (e.g. `"0.22.0"`).
    pub version: String,
    /// Rust target operating system (`std::env::consts::OS`).
    pub target_os: String,
    /// Rust target CPU architecture (`std::env::consts::ARCH`).
    pub target_arch: String,
    /// Core workspace crates linked into this build.
    pub crates: Vec<String>,
}

/// Returns build and runtime metadata for the shared Polarity core.
pub fn core_info() -> CoreInfo {
    CoreInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        target_os: std::env::consts::OS.to_owned(),
        target_arch: std::env::consts::ARCH.to_owned(),
        crates: vec![
            "polar-app".to_owned(),
            "polar-account".to_owned(),
            "polar-addon".to_owned(),
            "polar-anime".to_owned(),
            "polar-index".to_owned(),
            "polar-library".to_owned(),
            "polar-party".to_owned(),
            "polar-player".to_owned(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_info_reports_version_target_and_crates() {
        let info = core_info();
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        assert!(!info.target_os.is_empty());
        assert!(!info.target_arch.is_empty());
        assert!(info.crates.iter().any(|c| c == "polar-app"));
        assert!(info.crates.iter().any(|c| c == "polar-player"));
    }
}
