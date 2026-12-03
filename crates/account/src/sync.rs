//! Account sync state models persisted per profile (public sync metadata + Keychain-only
//! secrets/passphrase lock) and pure settings-sync helpers.

use serde::{Deserialize, Serialize};

use crate::secrets::Secrets;
use crate::settings_doc::{Doc, Lock, LockPending};
use crate::supabase::Profile;

/// Public per-profile sync metadata (safe to store alongside `polarity.json` — contains NO secrets
/// and NO passphrase; secrets/lock live in [`ProfilePrivate`] in the OS Keychain).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSettingsState {
    pub doc: Doc,
    pub updated_at: u64,
}

/// Sensitive per-profile sync state stored exclusively in the OS Keychain.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePrivate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Secrets>,
    #[serde(default)]
    pub lock: Lock,
    #[serde(default)]
    pub missing_addons: Vec<String>,
}

/// Public account state cached on disk (profiles list, active profile id, settings owner,
/// per-profile saved sync docs without secrets). Session tokens & passphrases NEVER live here.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountCache {
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile_id: Option<String>,
    /// Whose settings the global store currently holds (`"local"` or a profile id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_owner: Option<String>,
    #[serde(default)]
    pub saved_settings: std::collections::HashMap<String, SavedSettingsState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at_ms: Option<u64>,
}

/// How a profile's synced keys and add-on links are currently protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretsSyncState {
    Plain,
    Sealed,
    Locked,
}

impl SecretsSyncState {
    pub fn compute(has_unopened: bool, lock: &Lock) -> Self {
        if has_unopened {
            return Self::Locked;
        }
        if lock.passphrase.as_deref().is_some_and(|p| !p.is_empty()) && lock.pending != Some(LockPending::Remove) {
            Self::Sealed
        } else {
            Self::Plain
        }
    }
}

/// Summary of a completed account sync round.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncSummary {
    pub pulled_library: u32,
    pub pulled_progress: u32,
    pub pulled_links: u32,
    pub pushed_library: u32,
    pub pushed_progress: u32,
    pub pushed_links: u32,
    pub settings_changed: bool,
    pub secrets_locked: bool,
    pub hydrated_titles: u32,
    pub warnings: Vec<String>,
}

/// A local setup (guest or another profile) whose keys and add-ons can be copied into the active profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupSourceSummary {
    pub space_id: String,
    pub label: String,
    pub key_count: u32,
    pub addon_count: u32,
}
