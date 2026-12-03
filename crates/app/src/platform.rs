//! Platform boundaries injected into [`crate::AppCore`] so `crates/app` stays 100% Tauri-free.

use std::path::PathBuf;
use std::sync::Arc;

use polar_addon::probe::ProbeEvent;
pub use polar_library::keychain::{SecretStore, StoreError};

/// Directories supplied by the host shell (macOS/iOS sandbox, Tauri app dirs, or temp dirs in tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub downloads_dir: PathBuf,
}

impl PlatformPaths {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf, downloads_dir: PathBuf) -> Self {
        Self { data_dir, cache_dir, downloads_dir }
    }

    /// Derives default `cache/` and `downloads/` subdirectories beneath `root`.
    pub fn under(root: PathBuf) -> Self {
        Self { cache_dir: root.join("cache"), downloads_dir: root.join("downloads"), data_dir: root }
    }
}

/// Object-safe wrapper around any [`SecretStore`] so [`polar_library::vault::Vault`] can store
/// either native OS Keychain bridges (Swift `Security.framework`, desktop `keyring`, Android
/// Keystore) or in-memory test stores uniformly.
#[derive(Clone)]
pub struct ArcSecretStore(Arc<dyn SecretStore + Send + Sync>);

impl ArcSecretStore {
    pub fn new(inner: Arc<dyn SecretStore + Send + Sync>) -> Self {
        Self(inner)
    }

    pub fn unavailable() -> Self {
        Self(Arc::new(NoopSecretStore))
    }
}

impl SecretStore for ArcSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.0.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        self.0.set(name, value)
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        self.0.delete(name)
    }
}

/// Fallback store used when the host has no keychain wired.
pub struct NoopSecretStore;

impl SecretStore for NoopSecretStore {
    fn get(&self, _name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Err(StoreError::Unavailable("no keychain configured".into()))
    }

    fn set(&self, _name: &str, _value: &[u8]) -> Result<(), StoreError> {
        Err(StoreError::Unavailable("no keychain configured".into()))
    }

    fn delete(&self, _name: &str) -> Result<(), StoreError> {
        Err(StoreError::Unavailable("no keychain configured".into()))
    }
}

/// Events pushed by [`crate::AppCore`] to whichever UI shell hosts it.
#[derive(Debug, Clone)]
pub enum AppEvent {
    Probe { id: u32, event: ProbeEvent },
    LibraryChanged,
    ProgressChanged { meta_id: String },
    AddonsChanged,
    SettingsChanged,
    AccountChanged,
    PlaylistsChanged,
    DownloadsChanged,
    PartyChanged,
    TrackersChanged,
}

/// Host callback receiving asynchronous core notifications.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: AppEvent);
}

/// Event sink that drops all events (used when no UI listener is attached).
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit(&self, _event: AppEvent) {}
}
