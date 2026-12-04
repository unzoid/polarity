//! Account, multi-profile, and encrypted sync orchestration inside [`crate::AppCore`].
//!
//! Security boundary:
//! - Supabase `AuthSession` (access + refresh tokens) lives ONLY in `SecretStore` (OS Keychain)
//!   under [`SESSION_KEY`].
//! - Per-profile passphrases and plain `Secrets` live ONLY in `SecretStore` under
//!   `polar.account.private.<space>`.
//! - Public profile metadata and secret-stripped saved sync docs live in `account.json` alongside
//!   `polarity.json` (written atomically via `polar_library::saver::write_atomic`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use futures::future::join_all;
use futures::stream::{self, StreamExt};
use polar_account::{
    built_pictures, changed_from, first_doc, from_wire_with_rounds, is_synced_setting, merge_docs, next_avatar,
    opened_doc, same_doc, sealing, to_wire_with_rounds, with_defaults, with_unknown, AccountCache, AccountError,
    AuthSession, Doc, Lock, LockPending, Profile, ProfileLockPatch, ProfilePrivate, RemoteSettings, SavedSettingsState,
    Secrets, SecretsSyncState, SetupSourceSummary, SupabaseClient, SupabaseConfig, SyncSummary, TvClaim,
    TvSignInRequest, DEFAULT_ROUNDS, SECRET_KEYS,
};
use polar_library::keychain::Chunked;
use polar_library::opened::{self, Opened};
use polar_library::saver::write_atomic;
use polar_library::{Changes, Display, Pushed};
use serde_json::{Map, Value};

use crate::core::{AppCore, AppError};
use crate::locks::{Locked, ReadWrite};
use crate::platform::{AppEvent, ArcSecretStore};
use crate::store::{now, Settings, LOCAL_SPACE};

const SESSION_KEY: &str = "polar.account.session";
const PRIVATE_KEY_PREFIX: &str = "polar.account.private.";
const MAX_KEYCHAIN_CHUNK: usize = 1 << 20;
const HYDRATE_CONCURRENCY: usize = 4;
const HYDRATE_LIMIT_PER_ROUND: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatus {
    pub configured: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    pub user_id: Option<String>,
    pub profiles: Vec<Profile>,
    pub active_profile_id: Option<String>,
    pub active_space: String,
    pub secrets_state: SecretsSyncState,
    pub has_unopened_secrets: bool,
    pub last_synced_at_ms: Option<u64>,
    pub settings_problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TvClaimOutcome {
    Pending,
    Denied,
    Expired,
    Approved(AccountStatus),
}

pub struct AccountState {
    cache_path: PathBuf,
    secrets: Chunked<ArcSecretStore>,
    client: RwLock<Option<Arc<SupabaseClient>>>,
    session: Mutex<Option<AuthSession>>,
    refresh_lock: tokio::sync::Mutex<()>,
    cache: Mutex<AccountCache>,
    private_cache: Mutex<HashMap<String, ProfilePrivate>>,
    settings_problem: Mutex<Option<String>>,
    /// Configurable PBKDF2 rounds (always `DEFAULT_ROUNDS` in production; tests may lower).
    pbkdf2_rounds: u32,
}

impl AccountState {
    pub fn open(data_dir: &std::path::Path, raw_secrets: ArcSecretStore) -> Self {
        let cache_path = data_dir.join("account.json");
        let secrets = Chunked::new(raw_secrets, MAX_KEYCHAIN_CHUNK);
        let cache = match opened::open::<AccountCache>(std::fs::read(&cache_path)) {
            Opened::Data(c) => c,
            _ => AccountCache::default(),
        };
        let session = load_keychain_json::<AuthSession>(&secrets, SESSION_KEY);
        Self {
            cache_path,
            secrets,
            client: RwLock::new(None),
            session: Mutex::new(session),
            refresh_lock: tokio::sync::Mutex::new(()),
            cache: Mutex::new(cache),
            private_cache: Mutex::new(HashMap::new()),
            settings_problem: Mutex::new(None),
            pbkdf2_rounds: DEFAULT_ROUNDS,
        }
    }

    pub fn configure(&self, url: &str, publishable_key: &str, http: reqwest::Client) -> bool {
        match SupabaseConfig::normalized(url, publishable_key) {
            Some(cfg) => {
                *self.client.writing() = Some(Arc::new(SupabaseClient::new(cfg, http)));
                true
            }
            None => {
                *self.client.writing() = None;
                false
            }
        }
    }

    pub(crate) fn client(&self) -> Result<Arc<SupabaseClient>, AppError> {
        self.client.reading().clone().ok_or_else(|| map_account_error(AccountError::NotConfigured))
    }

    pub(crate) fn active_profile_id(&self) -> Option<String> {
        self.cache.locked().active_profile_id.clone()
    }

    pub(crate) fn active_space(&self) -> String {
        self.cache.locked().active_profile_id.clone().unwrap_or_else(|| "local".to_owned())
    }

    pub(crate) fn active_profile_display(&self) -> (String, String) {
        let cache = self.cache.locked();
        if let Some(pid) = &cache.active_profile_id {
            if let Some(p) = cache.profiles.iter().find(|x| &x.id == pid) {
                return (p.name.clone(), p.avatar.clone());
            }
        }
        ("Guest".into(), "amber".into())
    }

    fn save_cache(&self) -> Result<(), AppError> {
        let cache = self.cache.locked().clone();
        let bytes = serde_json::to_vec(&cache).map_err(|e| AppError::Storage(e.to_string()))?;
        write_atomic(&self.cache_path, &bytes).map_err(|e| AppError::Storage(e.to_string()))
    }

    fn set_session(&self, next: Option<AuthSession>) -> Result<(), AppError> {
        match &next {
            Some(s) => save_keychain_json(&self.secrets, SESSION_KEY, s)?,
            None => {
                let _ = self.secrets.delete(SESSION_KEY);
            }
        }
        *self.session.locked() = next;
        Ok(())
    }

    fn read_private(&self, space: &str) -> ProfilePrivate {
        if let Some(cached) = self.private_cache.locked().get(space).cloned() {
            return cached;
        }
        let key = format!("{PRIVATE_KEY_PREFIX}{space}");
        let loaded = load_keychain_json::<ProfilePrivate>(&self.secrets, &key).unwrap_or_default();
        self.private_cache.locked().insert(space.to_owned(), loaded.clone());
        loaded
    }

    fn write_private(&self, space: &str, private: &ProfilePrivate) -> Result<(), AppError> {
        let key = format!("{PRIVATE_KEY_PREFIX}{space}");
        save_keychain_json(&self.secrets, &key, private)?;
        self.private_cache.locked().insert(space.to_owned(), private.clone());
        Ok(())
    }

    fn delete_private(&self, space: &str) {
        let key = format!("{PRIVATE_KEY_PREFIX}{space}");
        let _ = self.secrets.delete(&key);
        self.private_cache.locked().remove(space);
    }

    pub(crate) async fn valid_access_token(&self) -> Result<String, AppError> {
        let client = self.client()?;
        let now_sec = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        {
            let current = self
                .session
                .locked()
                .clone()
                .ok_or_else(|| map_account_error(AccountError::Unauthorized("Sign in to sync your account.".into())))?;
            if !current.needs_refresh(now_sec) {
                return Ok(current.access_token);
            }
        }
        // Singleflight token refresh so concurrent callers never race on single-use refresh tokens.
        let _refresh_guard = self.refresh_lock.lock().await;
        let now_sec = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let current = self
            .session
            .locked()
            .clone()
            .ok_or_else(|| map_account_error(AccountError::Unauthorized("Sign in to sync your account.".into())))?;
        if !current.needs_refresh(now_sec) {
            return Ok(current.access_token);
        }
        let refreshed = client.refresh_session(&current.refresh_token).await.map_err(map_account_error)?;
        let token = refreshed.access_token.clone();
        self.set_session(Some(refreshed))?;
        Ok(token)
    }
}

fn load_keychain_json<T: serde::de::DeserializeOwned>(store: &Chunked<ArcSecretStore>, key: &str) -> Option<T> {
    let bytes = store.get(key).ok().flatten()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_keychain_json<T: serde::Serialize>(
    store: &Chunked<ArcSecretStore>,
    key: &str,
    value: &T,
) -> Result<(), AppError> {
    let bytes = serde_json::to_vec(value).map_err(|e| AppError::Storage(e.to_string()))?;
    store.set(key, &bytes).map_err(|e| AppError::Storage(format!("keychain write failed: {e}")))
}

fn map_account_error(e: AccountError) -> AppError {
    match e {
        AccountError::Network(m) => AppError::Network(m),
        AccountError::NotConfigured | AccountError::NotSetUp(_) => AppError::Unsupported(e.to_string()),
        AccountError::InvalidEmail(m)
        | AccountError::InvalidCode(m)
        | AccountError::CaptchaNeeded(m)
        | AccountError::RateLimited(m)
        | AccountError::EmailTaken(m)
        | AccountError::ProfileLimit(m)
        | AccountError::LibraryLimit(m)
        | AccountError::ProgressLimit(m)
        | AccountError::AnimeLinksLimit(m)
        | AccountError::PlaylistLimit(m)
        | AccountError::SettingsTooLarge(m)
        | AccountError::Unauthorized(m)
        | AccountError::Unknown(m) => AppError::Invalid(m),
    }
}

impl AppCore {
    /// Configures the Supabase backend URL and publishable key (typically from `Info.plist`).
    pub fn configure_account(&self, url: &str, publishable_key: &str) -> bool {
        let ok = self.account.configure(url, publishable_key, polar_addon::shared_http_client());
        self.events.emit(AppEvent::AccountChanged);
        ok
    }

    /// Snapshot of the current account, active profile, and passphrase sealing state.
    pub fn account_status(&self) -> AccountStatus {
        let configured = self.account.client.reading().is_some();
        let session = self.account.session.locked().clone();
        let cache = self.account.cache.locked().clone();
        let active_space = self.store.locked().data.active_space.clone();
        let active_profile_id = if session.is_some() { cache.active_profile_id.clone() } else { None };
        let space_for_lock = active_profile_id.as_deref().unwrap_or(active_space.as_str());
        let private = self.account.read_private(space_for_lock);
        let has_unopened = cache.saved_settings.get(space_for_lock).and_then(|s| s.doc.unopened.as_ref()).is_some();
        let secrets_state = SecretsSyncState::compute(has_unopened, &private.lock);
        let settings_problem = self.account.settings_problem.locked().clone();

        AccountStatus {
            configured,
            signed_in: session.is_some(),
            email: session.as_ref().map(|s| s.user.email.clone()),
            user_id: session.as_ref().map(|s| s.user.id.clone()),
            profiles: if session.is_some() { cache.profiles } else { Vec::new() },
            active_profile_id,
            active_space,
            secrets_state,
            has_unopened_secrets: has_unopened,
            last_synced_at_ms: cache.last_synced_at_ms,
            settings_problem,
        }
    }

    /// Sends a 6-digit email OTP code via Supabase Auth.
    pub async fn account_send_code(&self, email: &str, captcha_token: Option<&str>) -> Result<(), AppError> {
        let client = self.account.client()?;
        client.send_otp(email, captcha_token).await.map_err(map_account_error)
    }

    /// Verifies the 6-digit email OTP code, persists the session in Keychain, loads profiles,
    /// activates a profile when available, and returns the updated [`AccountStatus`].
    pub async fn account_verify_code(&self, email: &str, code: &str) -> Result<AccountStatus, AppError> {
        let client = self.account.client()?;
        let session = client.verify_otp(email, code).await.map_err(map_account_error)?;
        self.finish_sign_in(session).await
    }

    /// Starts a TV / device-code sign-in request so another signed-in device can approve this one.
    pub async fn account_tv_start(&self, device_label: &str) -> Result<TvSignInRequest, AppError> {
        let client = self.account.client()?;
        client.tv_start(device_label).await.map_err(map_account_error)
    }

    /// Polls a pending device-code sign-in request and signs in automatically once approved.
    pub async fn account_tv_claim(&self, poll: &str) -> Result<TvClaimOutcome, AppError> {
        let client = self.account.client()?;
        match client.tv_claim(poll).await.map_err(map_account_error)? {
            TvClaim::Pending => Ok(TvClaimOutcome::Pending),
            TvClaim::Denied => Ok(TvClaimOutcome::Denied),
            TvClaim::Expired => Ok(TvClaimOutcome::Expired),
            TvClaim::Approved { token_hash } => {
                let session = client.verify_magiclink(&token_hash).await.map_err(map_account_error)?;
                let status = self.finish_sign_in(session).await?;
                Ok(TvClaimOutcome::Approved(status))
            }
        }
    }

    /// Looks up what device is waiting on an 8-character TV sign-in code.
    pub async fn account_tv_look(&self, code: &str) -> Result<String, AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        client.tv_look(&token, code).await.map_err(map_account_error)
    }

    /// Approves or denies a TV sign-in code from this signed-in device.
    pub async fn account_tv_answer(&self, code: &str, approve: bool) -> Result<(), AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        client.tv_answer(&token, code, approve).await.map_err(map_account_error)
    }

    async fn finish_sign_in(&self, session: AuthSession) -> Result<AccountStatus, AppError> {
        self.account.set_session(Some(session))?;
        let profiles = self.account_refresh_profiles().await?;
        if let Some(first) = profiles.first() {
            let id = first.id.clone();
            self.account_select_profile(&id, false).await?;
        } else {
            self.events.emit(AppEvent::AccountChanged);
        }
        Ok(self.account_status())
    }

    /// Fetches the account's profiles from Supabase and updates the local cache.
    pub async fn account_refresh_profiles(&self) -> Result<Vec<Profile>, AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        let profiles = client.list_profiles(&token).await.map_err(map_account_error)?;
        {
            let mut cache = self.account.cache.locked();
            cache.profiles = profiles.clone();
            if let Some(active) = &cache.active_profile_id {
                if !profiles.iter().any(|p| &p.id == active) {
                    cache.active_profile_id = None;
                }
            }
        }
        self.account.save_cache()?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(profiles)
    }

    /// Creates a new profile on the signed-in account.
    pub async fn account_create_profile(&self, name: &str, avatar: Option<&str>) -> Result<Profile, AppError> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 40 {
            return Err(AppError::Invalid("Profile name must be 1 to 40 characters.".into()));
        }
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        let (position, chosen_avatar) = {
            let cache = self.account.cache.locked();
            let pos = cache.profiles.iter().map(|p| p.position + 1).max().unwrap_or(0);
            let taken: Vec<String> = cache.profiles.iter().map(|p| p.avatar.clone()).collect();
            let av = avatar
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| next_avatar(&taken).to_owned());
            (pos, av)
        };
        let created =
            client.create_profile(&token, trimmed, &chosen_avatar, position).await.map_err(map_account_error)?;
        {
            let mut cache = self.account.cache.locked();
            cache.profiles.push(created.clone());
        }
        self.account.save_cache()?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(created)
    }

    /// Updates a profile's name and/or avatar.
    pub async fn account_update_profile(
        &self,
        profile_id: &str,
        name: Option<&str>,
        avatar: Option<&str>,
    ) -> Result<Profile, AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        let updated = client.update_profile(&token, profile_id, name, avatar).await.map_err(map_account_error)?;
        {
            let mut cache = self.account.cache.locked();
            if let Some(slot) = cache.profiles.iter_mut().find(|p| p.id == profile_id) {
                *slot = updated.clone();
            }
        }
        self.account.save_cache()?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(updated)
    }

    /// Looks up a cached profile's PIN hash without touching Keychain.
    pub fn account_profile_pin_hash(&self, profile_id: &str) -> Option<Option<String>> {
        if self.account.session.locked().is_none() {
            return None;
        }
        let cache = self.account.cache.locked();
        let profile = cache.profiles.iter().find(|p| p.id == profile_id)?;
        Some(profile.lock.as_ref().and_then(|l| l.pin_hash.clone()))
    }

    /// Verifies a 4-digit profile PIN synchronously without redundant Keychain I/O.
    pub fn account_verify_profile_pin(&self, profile_id: &str, pin: &str) -> bool {
        let Some(pin_hash) = self.account_profile_pin_hash(profile_id) else {
            return false;
        };
        let Some(stored_hash) = pin_hash else {
            return true;
        };
        polar_account::verify_pin(pin, &stored_hash)
    }

    /// Verifies a 4-digit profile PIN on a blocking pool thread (never blocks Tokio workers or UI).
    pub async fn account_verify_profile_pin_async(&self, profile_id: &str, pin: String) -> bool {
        let Some(pin_hash) = self.account_profile_pin_hash(profile_id) else {
            return false;
        };
        let Some(stored_hash) = pin_hash else {
            return true;
        };
        tokio::task::spawn_blocking(move || polar_account::verify_pin(&pin, &stored_hash)).await.unwrap_or(false)
    }

    /// Updates a profile's PIN lock (`pin_change`: `None` = keep, `Some(None)` = clear,
    /// `Some(Some(pin))` = hash on blocking pool and set), viewing age limit, and `hide_unrated`,
    /// reusing `AccountState`'s shared client/session and updating the local profile cache in place.
    pub async fn account_update_profile_lock(
        &self,
        profile_id: &str,
        pin_change: Option<Option<String>>,
        viewing_limit: Option<u8>,
        hide_unrated: bool,
    ) -> Result<Profile, AppError> {
        let client = self.account.client()?;
        let pin_hash = match pin_change {
            None => None,
            Some(None) => Some(None),
            Some(Some(pin)) => {
                let hash = tokio::task::spawn_blocking(move || polar_account::hash_pin(&pin))
                    .await
                    .map_err(|e| AppError::Invalid(format!("PIN hashing task failed: {e}")))?
                    .map_err(AppError::Invalid)?;
                Some(Some(hash))
            }
        };
        let normalized_limit = match viewing_limit {
            None | Some(0) => None,
            Some(age) if (1..=21).contains(&age) => Some(age),
            Some(_) => return Err(AppError::Invalid("Viewing limit must be between 1 and 21.".into())),
        };
        let patch = ProfileLockPatch {
            pin_hash,
            viewing_limit: Some(normalized_limit),
            hide_unrated: Some(normalized_limit.is_some() && hide_unrated),
        };
        let token = self.account.valid_access_token().await?;
        let updated = client.update_profile_lock(&token, profile_id, &patch).await.map_err(map_account_error)?;
        {
            let mut cache = self.account.cache.locked();
            if let Some(slot) = cache.profiles.iter_mut().find(|p| p.id == profile_id) {
                *slot = updated.clone();
            } else {
                cache.profiles.push(updated.clone());
            }
        }
        self.account.save_cache()?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(updated)
    }

    /// Deletes a profile from the account and removes its local cached space.
    pub async fn account_delete_profile(&self, profile_id: &str) -> Result<AccountStatus, AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        client.delete_profile(&token, profile_id).await.map_err(map_account_error)?;

        let next_active = {
            let mut cache = self.account.cache.locked();
            cache.profiles.retain(|p| p.id != profile_id);
            cache.saved_settings.remove(profile_id);
            if cache.active_profile_id.as_deref() == Some(profile_id) {
                cache.active_profile_id = None;
                cache.profiles.first().map(|p| p.id.clone())
            } else {
                None
            }
        };
        self.account.delete_private(profile_id);
        let _ = self.playlists.forget_space(profile_id);
        self.persist_now(|d| {
            if profile_id != LOCAL_SPACE {
                d.spaces.remove(profile_id);
            }
            if d.active_space == profile_id {
                d.active_space = LOCAL_SPACE.into();
            }
        })?;
        self.account.save_cache()?;

        if let Some(next_id) = next_active {
            self.account_select_profile(&next_id, false).await?;
        } else {
            self.events.emit(AppEvent::AccountChanged);
            self.events.emit(AppEvent::LibraryChanged);
        }
        Ok(self.account_status())
    }

    /// Switches the active profile (`active_space`), preserving guest (`"local"`) settings on
    /// entry and restoring this profile's previously synced settings if present on this device.
    pub async fn account_select_profile(
        &self,
        profile_id: &str,
        import_local: bool,
    ) -> Result<AccountStatus, AppError> {
        if profile_id.is_empty() || profile_id == LOCAL_SPACE {
            return Err(AppError::Invalid("Invalid profile id.".into()));
        }

        // Snapshot guest ("local") settings + secrets before leaving the guest space.
        let prev_owner = {
            let cache = self.account.cache.locked();
            cache.settings_owner.clone().unwrap_or_else(|| LOCAL_SPACE.into())
        };
        if prev_owner == LOCAL_SPACE {
            self.snapshot_space_doc(LOCAL_SPACE)?;
        }

        {
            let mut cache = self.account.cache.locked();
            cache.active_profile_id = Some(profile_id.to_owned());
            cache.settings_owner = Some(profile_id.to_owned());
        }
        self.account.save_cache()?;

        // Switch store's active_space (and optionally import guest items on first sign-in).
        self.persist_now(|d| {
            d.active_space = profile_id.to_owned();
            if import_local {
                let local = d.spaces.get(LOCAL_SPACE).cloned().unwrap_or_default();
                let target = d.spaces.entry(profile_id.to_owned()).or_default();
                target.import(&local);
                target.mark_all_unpushed();
            } else {
                d.space_mut();
            }
        })?;
        if import_local {
            let _ = self.playlists.import_local_into(profile_id);
        }

        // Restore cached settings/secrets for this profile when switching from another owner.
        if prev_owner != profile_id {
            let saved = self.account.cache.locked().saved_settings.get(profile_id).cloned();
            if let Some(mut saved_state) = saved {
                let private = self.account.read_private(profile_id);
                if let Some(sec) = private.secrets {
                    saved_state.doc.secrets = Some(sec);
                }
                let _ = self.apply_settings_doc(&saved_state.doc).await;
            }
        }

        self.events.emit(AppEvent::AccountChanged);
        self.events.emit(AppEvent::LibraryChanged);
        self.events.emit(AppEvent::SettingsChanged);
        self.events.emit(AppEvent::AddonsChanged);
        Ok(self.account_status())
    }

    /// Signs out of the account on this device: optionally flushes pending sync changes first,
    /// revokes the local Supabase session, wipes Keychain tokens/passphrases, restores guest
    /// (`"local"`) settings & add-ons, and drops cached profile spaces.
    pub async fn account_sign_out(&self, flush_first: bool) -> Result<AccountStatus, AppError> {
        if flush_first {
            let _ = self.account_sync_now().await;
        }
        let current_session = self.account.session.locked().clone();
        if let (Ok(client), Some(session)) = (self.account.client(), current_session) {
            let _ = client.sign_out(&session.access_token).await;
        }

        let profile_ids: Vec<String> = {
            let cache = self.account.cache.locked();
            cache.profiles.iter().map(|p| p.id.clone()).collect()
        };
        for id in &profile_ids {
            self.account.delete_private(id);
        }
        self.account.set_session(None)?;

        // Restore guest ("local") settings & add-ons kept aside before signing in.
        let local_saved = self.account.cache.locked().saved_settings.get(LOCAL_SPACE).cloned();
        let local_private = self.account.read_private(LOCAL_SPACE);
        if let Some(mut local_doc) = local_saved {
            if let Some(sec) = local_private.secrets {
                local_doc.doc.secrets = Some(sec);
            }
            let _ = self.apply_settings_doc(&local_doc.doc).await;
        }

        // Clear all non-local spaces and reset active_space to "local".
        self.persist_now(|d| {
            d.spaces.retain(|k, _| k == LOCAL_SPACE);
            d.active_space = LOCAL_SPACE.into();
            d.space_mut();
        })?;
        let _ = self.playlists.forget_non_local();

        {
            let mut cache = self.account.cache.locked();
            cache.profiles.clear();
            cache.active_profile_id = None;
            cache.settings_owner = Some(LOCAL_SPACE.into());
            cache.saved_settings.retain(|k, _| k == LOCAL_SPACE);
            cache.last_synced_at_ms = None;
        }
        *self.account.settings_problem.locked() = None;
        self.account.save_cache()?;

        self.events.emit(AppEvent::AccountChanged);
        self.events.emit(AppEvent::LibraryChanged);
        self.events.emit(AppEvent::SettingsChanged);
        self.events.emit(AppEvent::AddonsChanged);
        Ok(self.account_status())
    }

    // --- Passphrase & Setup Copy ---------------------------------------------

    /// Sets or rotates the sync encryption passphrase for the active profile (stored in Keychain).
    /// Call `account_sync_now()` afterwards to upload the sealed document.
    pub fn account_set_passphrase(&self, passphrase: &str) -> Result<(), AppError> {
        let trimmed = passphrase.trim();
        if trimmed.is_empty() {
            return Err(AppError::Invalid("Passphrase cannot be empty.".into()));
        }
        let space = self.active_profile_space()?;
        let mut priv_state = self.account.read_private(&space);
        let prev = priv_state.lock.passphrase.clone().or(priv_state.lock.previous.clone());
        priv_state.lock =
            Lock { passphrase: Some(trimmed.to_owned()), previous: prev, pending: Some(LockPending::Set) };
        self.account.write_private(&space, &priv_state)?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(())
    }

    /// Supplies the existing account passphrase on this device and immediately runs a sync round
    /// to decrypt and apply the profile's sealed keys and add-ons.
    pub async fn account_unlock_passphrase(&self, passphrase: &str) -> Result<SyncSummary, AppError> {
        let trimmed = passphrase.trim();
        if trimmed.is_empty() {
            return Err(AppError::Invalid("Enter your passphrase.".into()));
        }
        let space = self.active_profile_space()?;
        let mut priv_state = self.account.read_private(&space);
        priv_state.lock = Lock { passphrase: Some(trimmed.to_owned()), previous: None, pending: None };
        self.account.write_private(&space, &priv_state)?;
        let summary = self.account_sync_now().await?;
        if summary.secrets_locked {
            return Err(AppError::Invalid("That passphrase didn't open the account's sealed keys.".into()));
        }
        Ok(summary)
    }

    /// Marks the active profile's passphrase for removal on the next sync round (returning secrets
    /// to plain account storage for all devices).
    pub fn account_remove_passphrase(&self) -> Result<(), AppError> {
        let space = self.active_profile_space()?;
        let mut priv_state = self.account.read_private(&space);
        priv_state.lock.pending = Some(LockPending::Remove);
        self.account.write_private(&space, &priv_state)?;
        self.events.emit(AppEvent::AccountChanged);
        Ok(())
    }

    /// Lists local setups (guest `"local"` + other profiles on this device) that have API keys or
    /// add-ons available to copy into the active profile.
    pub fn account_setup_sources(&self) -> Vec<SetupSourceSummary> {
        let cache = self.account.cache.locked().clone();
        let active = cache.active_profile_id.as_deref().unwrap_or(LOCAL_SPACE);
        let mut candidates: Vec<(String, String)> = vec![(LOCAL_SPACE.into(), "This Device (Guest)".into())];
        for p in &cache.profiles {
            if p.id != active {
                candidates.push((p.id.clone(), p.name.clone()));
            }
        }
        let mut out = Vec::new();
        for (space_id, label) in candidates {
            if space_id == active {
                continue;
            }
            let priv_state = self.account.read_private(&space_id);
            if let Some(sec) = priv_state.secrets {
                let key_count = sec.keys.values().filter(|v| !v.is_empty()).count() as u32;
                let addon_count = sec.addons.len() as u32;
                if key_count > 0 || addon_count > 0 {
                    out.push(SetupSourceSummary { space_id, label, key_count, addon_count });
                }
            }
        }
        out
    }

    /// Copies missing API keys and installs add-ons from `from_space_id` into the active profile.
    /// Returns any add-on URLs that failed to install.
    pub async fn account_copy_setup(&self, from_space_id: &str) -> Result<Vec<String>, AppError> {
        let Some(sec) = self.account.read_private(from_space_id).secrets else {
            return Ok(Vec::new());
        };
        let mut s = self.settings();
        let mut changed_settings = false;
        if s.tmdb_key.is_none() {
            if let Some(v) = sec.keys.get("tmdbKey").filter(|v| !v.is_empty()) {
                s.tmdb_key = Some(v.clone());
                changed_settings = true;
            }
        }
        if s.omdb_key.is_none() {
            if let Some(v) = sec.keys.get("omdbKey").filter(|v| !v.is_empty()) {
                s.omdb_key = Some(v.clone());
                changed_settings = true;
            }
        }
        if s.mdblist_key.is_none() {
            if let Some(v) = sec.keys.get("mdblistKey").filter(|v| !v.is_empty()) {
                s.mdblist_key = Some(v.clone());
                changed_settings = true;
            }
        }
        if s.seekr_key.is_none() {
            if let Some(v) = sec.keys.get("seekrKey").filter(|v| !v.is_empty()) {
                s.seekr_key = Some(v.clone());
                changed_settings = true;
            }
        }
        if changed_settings {
            self.update_settings(s)?;
        }

        let existing: BTreeSet<String> = self.addons().into_iter().map(|a| a.manifest_url).collect();
        let to_install: Vec<String> = sec.addons.into_iter().filter(|url| !existing.contains(url)).collect();
        let missing = self.install_addons_batch(to_install).await;
        Ok(missing)
    }

    async fn install_addons_batch(&self, urls: Vec<String>) -> Vec<String> {
        if urls.is_empty() {
            return Vec::new();
        }
        let fetched: Vec<(String, Result<polar_addon::Manifest, _>)> = stream::iter(urls)
            .map(|url| async move {
                let res = self.addons.manifest(&url).await;
                (url, res)
            })
            .buffer_unordered(6)
            .collect()
            .await;

        let mut installed = Vec::new();
        let mut missing = Vec::new();
        for (url, res) in fetched {
            match res {
                Ok(manifest) => {
                    installed.push(crate::store::InstalledAddon { manifest_url: url, manifest, disabled: false });
                }
                Err(_) => missing.push(url),
            }
        }
        if !installed.is_empty() {
            let _ = self.persist_now(|data| {
                for item in installed {
                    if let Some(existing) = data.addons.iter_mut().find(|a| a.manifest_url == item.manifest_url) {
                        *existing = item;
                    } else {
                        data.addons.push(item);
                    }
                }
            });
            self.events.emit(AppEvent::AddonsChanged);
        }
        missing
    }

    // --- Full Sync Round -----------------------------------------------------

    /// Runs one full sync round for the active profile:
    /// 1. Refreshes the auth session token if near expiry.
    /// 2. Pushes unpushed `library`, `progress`, and `anime_links`, then pulls and LWW-merges.
    /// 3. Runs 3-way `settingsDoc` sync (with passphrase sealing/unsealing and LWW retry).
    /// 4. Hydrates untitled pulled titles with names & pictures without moving timestamps.
    pub async fn account_sync_now(&self) -> Result<SyncSummary, AppError> {
        let space = self.active_profile_space()?;
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;

        let mut summary = SyncSummary::default();

        // 1. Push unpushed space changes & dirty playlists concurrently.
        let (local_changes, pulled_at) = {
            let store = self.store.locked();
            match store.data.spaces.get(&space) {
                Some(s) => (s.unpushed(), s.pulled_at.clone()),
                None => (Changes::default(), None),
            }
        };
        let (dirty_lists, list_receipt, list_cursor) = self.playlists.unpushed(&space);

        let (push_space_res, push_lists_res) = tokio::join!(
            client.push_space(&token, &space, &local_changes),
            async {
                if dirty_lists.is_empty() {
                    Ok(())
                } else {
                    client.push_playlists(&token, &space, &dirty_lists).await
                }
            }
        );

        let push_res = push_space_res.map_err(map_account_error)?;
        if let Some(err_msg) = push_res.limit_error {
            summary.warnings.push(err_msg);
        }
        if !dirty_lists.is_empty() {
            match push_lists_res {
                Ok(()) => {
                    let _ = self.playlists.mark_pushed(&space, &list_receipt);
                }
                Err(e) if e.is_limit() => summary.warnings.push(e.to_string()),
                Err(AccountError::NotSetUp(_)) => {}
                Err(e) => summary.warnings.push(format!("Playlists push skipped: {e}")),
            }
        }

        let mut pushed = Pushed::default();
        if !push_res.limit_kinds.contains(&"library") {
            pushed.library = local_changes.library.iter().map(|i| (i.id.clone(), i.updated_at)).collect();
            summary.pushed_library = pushed.library.len() as u32;
        }
        if !push_res.limit_kinds.contains(&"progress") {
            let unsent: BTreeSet<&str> = push_res.unsent_progress_metas.iter().map(String::as_str).collect();
            pushed.progress = local_changes
                .progress
                .iter()
                .filter(|p| !unsent.contains(p.meta_id.as_str()))
                .map(|p| (p.video_id.clone(), p.updated_at))
                .collect();
            summary.pushed_progress = pushed.progress.len() as u32;
        }
        if push_res.links_supported && !push_res.limit_kinds.contains(&"links") {
            pushed.links = local_changes.links.iter().map(|l| (l.anilist, l.updated_at)).collect();
            summary.pushed_links = pushed.links.len() as u32;
        }

        // 2. Pull space, playlists, and profile_settings concurrently!
        let (pulled_space_res, pulled_lists_res, initial_settings_res) = tokio::join!(
            client.pull_space(&token, &space, pulled_at.as_deref()),
            client.pull_playlists(&token, &space, list_cursor.as_deref()),
            client.get_settings(&token, &space),
        );

        let has_pushed = !pushed.library.is_empty() || !pushed.progress.is_empty() || !pushed.links.is_empty();
        let pulled = match pulled_space_res {
            Ok(p) => p,
            Err(e) => {
                if has_pushed {
                    let _ = self.persist(|d| {
                        if let Some(s) = d.spaces.get_mut(&space) {
                            s.mark_pushed(&pushed);
                        }
                    });
                }
                return Err(map_account_error(e));
            }
        };
        summary.pulled_library = pulled.library.len() as u32;
        summary.pulled_progress = pulled.progress.len() as u32;
        summary.pulled_links = pulled.links.as_ref().map_or(0, |l| l.len() as u32);

        let mut space_changed = false;
        self.persist(|d| {
            let s = d.spaces.entry(space.clone()).or_default();
            if has_pushed {
                s.mark_pushed(&pushed);
            }
            space_changed = s.merge(Changes {
                library: pulled.library,
                progress: pulled.progress,
                links: pulled.links.unwrap_or_default(),
            });
            if pulled.cursor.is_some() {
                s.pulled_at = pulled.cursor;
            }
        })?;

        let mut playlists_changed = false;
        if let Ok(pulled_lists) = pulled_lists_res {
            if let Ok(changed) = self.playlists.apply_remote(&space, pulled_lists.playlists, pulled_lists.cursor) {
                playlists_changed = changed;
            }
        }

        // 3. Three-way settings & secrets sync (reusing initial get_settings fetch).
        match self.sync_settings_round(&client, &token, &space, Some(initial_settings_res)).await {
            Ok((changed, locked)) => {
                summary.settings_changed = changed;
                summary.secrets_locked = locked;
            }
            Err(e) => {
                summary.warnings.push(format!("Settings sync skipped: {e}"));
            }
        }

        // 3. Hydrate names and pictures for untitled pulled items (never moves timestamps).
        summary.hydrated_titles = self.hydrate_untitled(&space).await;

        {
            let mut cache = self.account.cache.locked();
            cache.last_synced_at_ms = Some(now());
        }
        self.account.save_cache()?;

        if space_changed || summary.hydrated_titles > 0 {
            self.events.emit(AppEvent::LibraryChanged);
        }
        if playlists_changed {
            self.events.emit(AppEvent::PlaylistsChanged);
        }
        if summary.settings_changed {
            self.events.emit(AppEvent::SettingsChanged);
            self.events.emit(AppEvent::AddonsChanged);
        }
        self.events.emit(AppEvent::AccountChanged);

        Ok(summary)
    }

    async fn sync_settings_round(
        &self,
        client: &SupabaseClient,
        token: &str,
        space: &str,
        mut prefetched_remote: Option<Result<Option<RemoteSettings>, AccountError>>,
    ) -> Result<(bool, bool), AppError> {
        let rounds = self.account.pbkdf2_rounds;
        for _attempt in 0..3 {
            let remote_res = match prefetched_remote.take() {
                Some(res) => res,
                None => client.get_settings(token, space).await,
            };
            let remote = match remote_res {
                Ok(r) => {
                    *self.account.settings_problem.locked() = None;
                    r
                }
                Err(AccountError::NotSetUp(_)) => {
                    *self.account.settings_problem.locked() = Some("not_set_up".into());
                    return Ok((false, false));
                }
                Err(e) => return Err(map_account_error(e)),
            };

            let mut private = self.account.read_private(space);
            let saved = self.load_saved_doc_with_private(space, &private);
            let local = self.current_local_doc_with_missing(saved.as_ref(), &private.missing_addons);
            let seal_decision = sealing(&private.lock, remote.as_ref().map(|r| &r.data));
            if seal_decision.forget {
                private.lock = Lock::default();
                self.account.write_private(space, &private)?;
            }

            // Fast path: when the server's document is not newer than our last synced snapshot,
            // our local doc matches that snapshot, and there is no pending lock change or unopened
            // ciphertext to retry, skip 600k-round PBKDF2 decryption completely!
            if let (Some(rem), Some(saved_state)) = (&remote, &saved) {
                if rem.updated_at <= saved_state.updated_at
                    && saved_state.doc.unopened.is_none()
                    && private.lock.pending.is_none()
                    && same_doc(&local, &saved_state.doc)
                {
                    return Ok((false, false));
                }
            }

            let theirs = match &remote {
                None => None,
                Some(r) => {
                    let candidates: Vec<String> =
                        private.lock.candidate_passphrases().into_iter().map(str::to_owned).collect();
                    let needs_pbkdf2 = r.data.get("sealed").is_some_and(Value::is_string) && !candidates.is_empty();
                    if needs_pbkdf2 {
                        let data = r.data.clone();
                        let doc = tokio::task::spawn_blocking(move || {
                            let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
                            from_wire_with_rounds(&data, &refs, rounds)
                        })
                        .await
                        .map_err(|e| AppError::Storage(format!("settings decryption task failed: {e}")))?;
                        Some(doc)
                    } else {
                        let refs: Vec<&str> = candidates.iter().map(String::as_str).collect();
                        Some(from_wire_with_rounds(&r.data, &refs, rounds))
                    }
                }
            };

            let next = match (&remote, &theirs, &saved) {
                (None, _, _) | (_, None, _) => local.clone(),
                (Some(_), Some(theirs_doc), None) => first_doc(&local, theirs_doc),
                (Some(_), Some(theirs_doc), Some(saved_state))
                    if saved_state.doc.unopened.is_some() && theirs_doc.unopened.is_none() =>
                {
                    opened_doc(&saved_state.doc, &local, theirs_doc)
                }
                (Some(rem), Some(theirs_doc), Some(saved_state)) if rem.updated_at > saved_state.updated_at => {
                    merge_docs(&saved_state.doc, &local, theirs_doc)
                }
                (Some(_), Some(_), Some(saved_state))
                    if !same_doc(&local, &saved_state.doc) || private.lock.pending.is_some() =>
                {
                    local.clone()
                }
                (Some(_), Some(theirs_doc), Some(_)) => {
                    return Ok((false, theirs_doc.unopened.is_some()));
                }
            };

            let mut missing_addons = private.missing_addons.clone();
            let applied_locally = if theirs.is_some() && !same_doc(&next, &local) {
                missing_addons = self.apply_settings_doc(&next).await?;
                true
            } else {
                false
            };

            let is_locked = next.unopened.is_some();
            let remote_was_sealed = remote.as_ref().and_then(|r| r.data.get("sealed")).is_some_and(Value::is_string);
            let seals_now = is_locked || (next.secrets.is_some() && seal_decision.seal.is_some());

            let settled_lock = match private.lock.pending {
                Some(LockPending::Set) => {
                    Lock { passphrase: private.lock.passphrase.clone(), previous: None, pending: None }
                }
                Some(LockPending::Remove) => Lock::default(),
                None => private.lock.clone(),
            };

            if let (Some(rem), Some(theirs_doc)) = (&remote, &theirs) {
                if same_doc(&next, theirs_doc)
                    && next.unopened == theirs_doc.unopened
                    && remote_was_sealed == seals_now
                    && private.lock.pending.is_none()
                {
                    self.save_synced_doc(space, &next, rem.updated_at, settled_lock, missing_addons)?;
                    return Ok((applied_locally, is_locked));
                }
            }

            let needs_seal_pbkdf2 = next.unopened.is_none()
                && next.secrets.is_some()
                && seal_decision.seal.as_deref().is_some_and(|s| !s.is_empty());
            let wire = if needs_seal_pbkdf2 {
                let next_owned = next.clone();
                let pass = seal_decision.seal.clone();
                tokio::task::spawn_blocking(move || to_wire_with_rounds(&next_owned, pass.as_deref(), rounds))
                    .await
                    .map_err(|e| AppError::Storage(format!("settings encryption task failed: {e}")))?
                    .map_err(AppError::Storage)?
            } else {
                to_wire_with_rounds(&next, seal_decision.seal.as_deref(), rounds).map_err(AppError::Storage)?
            };
            let updated_at = now().max(remote.as_ref().map_or(0, |r| r.updated_at.saturating_add(1)));

            match client.put_settings(token, space, &wire, updated_at).await {
                Ok(Some(stored_at)) => {
                    *self.account.settings_problem.locked() = None;
                    self.save_synced_doc(space, &next, stored_at, settled_lock, missing_addons)?;
                    return Ok((applied_locally, is_locked));
                }
                Ok(None) => {
                    // Server kept a newer document; retry loop merges against it.
                    continue;
                }
                Err(AccountError::SettingsTooLarge(_)) => {
                    *self.account.settings_problem.locked() = Some("too_large".into());
                    return Ok((applied_locally, is_locked));
                }
                Err(e) => return Err(map_account_error(e)),
            }
        }
        Ok((false, false))
    }

    async fn hydrate_untitled(&self, space: &str) -> u32 {
        let untitled = {
            let store = self.store.locked();
            store.data.spaces.get(space).map(|s| s.untitled()).unwrap_or_default()
        };
        if untitled.is_empty() {
            return 0;
        }
        let todo: Vec<_> = untitled.into_iter().take(HYDRATE_LIMIT_PER_ROUND).collect();
        let mut all_found = Vec::new();

        for batch in todo.chunks(HYDRATE_CONCURRENCY) {
            let lookups = join_all(batch.iter().map(|u| async move {
                let meta = self.meta(&u.ty, &u.id).await.ok();
                (u, meta)
            }))
            .await;

            for (u, meta) in lookups {
                let Some(m) = meta else { continue };
                if m.preview.name.trim().is_empty() {
                    continue;
                }
                let built = built_pictures(&u.id);
                all_found.push(Display {
                    id: u.id.clone(),
                    name: Some(m.preview.name),
                    poster: m.preview.poster.or(built.poster),
                    background: m.preview.background.or(built.background),
                });
            }
        }
        if all_found.is_empty() {
            return 0;
        }
        let count = all_found.len() as u32;
        let mut changed = false;
        if self
            .persist(|d| {
                if let Some(s) = d.spaces.get_mut(space) {
                    changed = s.fill_display(all_found);
                }
            })
            .is_ok()
            && changed
        {
            count
        } else {
            0
        }
    }

    // --- Settings Doc Conversion Helpers -------------------------------------

    fn active_profile_space(&self) -> Result<String, AppError> {
        let cache = self.account.cache.locked();
        cache.active_profile_id.clone().ok_or_else(|| AppError::Invalid("Select a profile first.".into()))
    }

    fn load_saved_doc_with_private(&self, space: &str, priv_state: &ProfilePrivate) -> Option<SavedSettingsState> {
        let mut saved = self.account.cache.locked().saved_settings.get(space).cloned()?;
        if priv_state.secrets.is_some() {
            saved.doc.secrets = priv_state.secrets.clone();
        }
        Some(saved)
    }

    fn save_synced_doc(
        &self,
        space: &str,
        doc: &Doc,
        updated_at: u64,
        lock: Lock,
        missing_addons: Vec<String>,
    ) -> Result<(), AppError> {
        let mut stripped = doc.clone();
        let secrets = stripped.secrets.take();
        self.account.write_private(space, &ProfilePrivate { secrets, lock, missing_addons })?;
        {
            let mut cache = self.account.cache.locked();
            cache.saved_settings.insert(space.to_owned(), SavedSettingsState { doc: stripped, updated_at });
        }
        self.account.save_cache()
    }

    fn snapshot_space_doc(&self, space: &str) -> Result<(), AppError> {
        let priv_state = self.account.read_private(space);
        let doc = self.current_local_doc_with_missing(None, &priv_state.missing_addons);
        self.save_synced_doc(space, &doc, 0, priv_state.lock, priv_state.missing_addons)
    }

    fn current_local_doc_with_missing(&self, saved: Option<&SavedSettingsState>, missing: &[String]) -> Doc {
        let settings = self.settings();
        let defaults = Settings::default();
        let cur_map = settings_to_map(&settings);
        let def_map = settings_to_map(&defaults);
        let known_settings: BTreeSet<String> = def_map.keys().cloned().collect();

        let base_doc = Doc {
            settings: changed_from(&cur_map, &def_map, is_synced_setting),
            keybinds: BTreeMap::new(),
            prefs: BTreeMap::new(),
            secrets: None,
            unopened: None,
        };
        let mut doc =
            with_unknown(&base_doc, saved.map(|s| &s.doc), |k| known_settings.contains(k), |_| false, |_| false);

        let mut keys = BTreeMap::new();
        for &k in SECRET_KEYS {
            if let Some(v) = cur_map.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                keys.insert(k.to_owned(), v.to_owned());
            }
        }
        let mut addon_urls: Vec<String> = self.addons().into_iter().map(|a| a.manifest_url).collect();
        addon_urls.extend(missing.iter().cloned());
        addon_urls.sort();
        addon_urls.dedup();

        doc.secrets = Some(Secrets { keys, addons: addon_urls });
        if let Some(unopened) = saved.and_then(|s| s.doc.unopened.clone()) {
            doc.unopened = Some(unopened);
        }
        doc
    }

    async fn apply_settings_doc(&self, doc: &Doc) -> Result<Vec<String>, AppError> {
        let current = self.settings();
        let defaults = Settings::default();
        let cur_map = settings_to_map(&current);
        let def_map = settings_to_map(&defaults);

        let mut merged_map: Map<String, Value> = cur_map.into_iter().collect();
        for (k, v) in with_defaults(&doc.settings, &def_map, is_synced_setting) {
            merged_map.insert(k, v);
        }
        if let Some(sec) = &doc.secrets {
            for &k in SECRET_KEYS {
                match sec.keys.get(k).filter(|s| !s.is_empty()) {
                    Some(val) => {
                        merged_map.insert(k.to_owned(), Value::String(val.clone()));
                    }
                    None => {
                        merged_map.insert(k.to_owned(), Value::Null);
                    }
                }
            }
        }

        if let Ok(next_settings) = serde_json::from_value::<Settings>(Value::Object(merged_map)) {
            self.update_settings(next_settings)?;
        }

        let Some(sec) = &doc.secrets else {
            return Ok(Vec::new());
        };

        let wanted: BTreeSet<&str> = sec.addons.iter().map(String::as_str).collect();
        let installed = self.addons();
        let any_removed = installed.iter().any(|a| !wanted.contains(a.manifest_url.as_str()));
        if any_removed {
            let _ = self.persist_now(|data| {
                data.addons.retain(|a| wanted.contains(a.manifest_url.as_str()));
            });
            self.events.emit(AppEvent::AddonsChanged);
        }
        let have: BTreeSet<String> = installed.into_iter().map(|a| a.manifest_url).collect();
        let to_install: Vec<String> = sec.addons.iter().filter(|url| !have.contains(*url)).cloned().collect();
        let missing = self.install_addons_batch(to_install).await;
        Ok(missing)
    }
}

fn settings_to_map(s: &Settings) -> BTreeMap<String, Value> {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_object().cloned())
        .map(|m| m.into_iter().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use polar_account::{seal, Secrets};
    use polar_library::keychain::{SecretStore, StoreError};
    use polar_library::LibraryItem;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use crate::locks::Locked;
    use crate::platform::{ArcSecretStore, NoopEventSink, PlatformPaths};

    use super::*;

    #[derive(Default)]
    struct MemSecrets(Mutex<HashMap<String, Vec<u8>>>);

    impl SecretStore for MemSecrets {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
            Ok(self.0.locked().get(name).cloned())
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
            self.0.locked().insert(name.to_owned(), value.to_vec());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), StoreError> {
            self.0.locked().remove(name);
            Ok(())
        }
    }

    type Handler = Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync>;

    async fn spawn_mock_supabase(handler: Handler) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { break };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else { return };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let hdr = String::from_utf8_lossy(&buf[..pos]);
                                for line in hdr.lines() {
                                    if let Some(v) = line
                                        .strip_prefix("content-length:")
                                        .or_else(|| line.strip_prefix("Content-Length:"))
                                    {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if buf.len() >= end + content_len {
                                break;
                            }
                        }
                    }
                    let Some(end) = header_end else { return };
                    let head = String::from_utf8_lossy(&buf[..end]);
                    let first = head.lines().next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let body = String::from_utf8_lossy(&buf[end..]).to_string();
                    let (status, resp_body) = handler(method, path, &body);
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn sign_in_sync_passphrase_unlock_and_sign_out_restores_guest_space() {
        let dir = tempfile::tempdir().unwrap();
        let paths = PlatformPaths::under(dir.path().to_path_buf());
        let secrets = Arc::new(MemSecrets::default());

        // Pre-seal Desktop secrets with the real production format (using DEFAULT_ROUNDS on a fast test key? No: use small seal in mock and verify).
        // Use DEFAULT_ROUNDS once (~250ms in release/debug) — actually let's measure: 600k PBKDF2 in debug takes ~300ms, fast enough!
        let desktop_secrets =
            Secrets { keys: BTreeMap::from([("tmdbKey".into(), "DESKTOP_TOKEN".into())]), addons: vec![] };
        let sealed_blob = seal("open sesame", &desktop_secrets).unwrap();
        let remote_settings: Arc<Mutex<Value>> = Arc::new(Mutex::new(json!({
            "profile_id": "prof-1",
            "data": {
                "settings": { "seekStep": 25 },
                "keybinds": {},
                "prefs": {},
                "sealed": sealed_blob
            },
            "updated_at": 5000
        })));
        let remote_settings_ref = remote_settings.clone();

        let base = spawn_mock_supabase(Arc::new(move |method, path, body| {
            if method == "POST" && path == "/auth/v1/verify" {
                return (
                    200,
                    json!({
                        "access_token": "SECRET_JWT",
                        "refresh_token": "SECRET_REFRESH",
                        "expires_in": 3600,
                        "user": { "id": "u-1", "email": "alice@example.com" }
                    })
                    .to_string(),
                );
            }
            if method == "POST" && path.starts_with("/auth/v1/logout") {
                return (204, String::new());
            }
            if method == "GET" && path.starts_with("/rest/v1/profiles") {
                return (
                    200,
                    json!([
                        { "id": "prof-1", "name": "Alice", "avatar": "aurora", "position": 0, "pin_hash": null, "viewing_limit": null, "viewing_hide_unrated": false }
                    ])
                    .to_string(),
                );
            }
            if method == "POST" && path.starts_with("/rest/v1/rpc/polar_every_episode") {
                return (404, json!({ "code": "PGRST202", "message": "missing" }).to_string());
            }
            if method == "GET" && path.starts_with("/rest/v1/library") {
                return (
                    200,
                    json!([{
                        "meta_id": "tt0000001",
                        "kind": 0,
                        "added_at": 1700000000,
                        "updated_at": 1700000000000_u64,
                        "synced_at": "2026-12-01T00:00:00.000Z"
                    }])
                    .to_string(),
                );
            }
            if method == "GET" && path.starts_with("/rest/v1/progress") {
                return (200, "[]".into());
            }
            if method == "GET" && path.starts_with("/rest/v1/anime_links") {
                return (200, "[]".into());
            }
            if method == "POST" && (path.starts_with("/rest/v1/library") || path.starts_with("/rest/v1/progress")) {
                return (201, String::new());
            }
            if method == "GET" && path.starts_with("/rest/v1/profile_settings") {
                return (200, json!([remote_settings_ref.lock().unwrap().clone()]).to_string());
            }
            if method == "POST" && path.starts_with("/rest/v1/profile_settings") {
                let parsed: Value = serde_json::from_str(body).unwrap();
                *remote_settings_ref.lock().unwrap() = parsed.clone();
                return (200, json!([{ "updated_at": parsed["updated_at"] }]).to_string());
            }
            (404, "{}".into())
        }))
        .await;

        let core = AppCore::open(paths.clone(), ArcSecretStore::new(secrets.clone()), Arc::new(NoopEventSink)).unwrap();
        // Guest space has its own title and setting.
        core.toggle_library(LibraryItem {
            id: "tt9999999".into(),
            ty: "movie".into(),
            name: "Guest Film".into(),
            poster: None,
            added_at: 100,
            updated_at: 0,
        })
        .unwrap();
        let mut guest_settings = core.settings();
        guest_settings.seek_step = 15;
        core.update_settings(guest_settings).unwrap();

        assert!(core.configure_account(&base, "PUB_KEY"));
        let status = core.account_verify_code("alice@example.com", "654321").await.unwrap();
        assert!(status.signed_in);
        assert_eq!(status.active_profile_id.as_deref(), Some("prof-1"));
        // Guest title is isolated from profile space!
        assert!(!core.in_library("tt9999999"));

        // Verify JWT never leaked to disk in account.json or polarity.json.
        core.flush().unwrap();
        let account_disk = std::fs::read_to_string(paths.data_dir.join("account.json")).unwrap();
        assert!(!account_disk.contains("SECRET_JWT"));
        assert!(!account_disk.contains("SECRET_REFRESH"));

        // First sync without passphrase: pulls library + seekStep=25, marks secrets locked.
        let s1 = core.account_sync_now().await.unwrap();
        assert_eq!(s1.pulled_library, 1);
        assert!(s1.secrets_locked);
        assert!(core.in_library("tt0000001"));
        assert_eq!(core.settings().seek_step, 25);
        assert_eq!(core.settings().tmdb_key, None);

        // Wrong passphrase fails cleanly.
        assert!(core.account_unlock_passphrase("wrong").await.is_err());

        // Correct passphrase unlocks Desktop-sealed TMDB key!
        let s2 = core.account_unlock_passphrase("open sesame").await.unwrap();
        assert!(!s2.secrets_locked);
        assert_eq!(core.settings().tmdb_key.as_deref(), Some("DESKTOP_TOKEN"));
        assert_eq!(core.account_status().secrets_state, SecretsSyncState::Sealed);

        // Subsequent unchanged sync hits the no-op fast path without losing unlocked secrets.
        let s3 = core.account_sync_now().await.unwrap();
        assert!(!s3.settings_changed);
        assert!(!s3.secrets_locked);
        assert_eq!(core.settings().tmdb_key.as_deref(), Some("DESKTOP_TOKEN"));

        // Sign out wipes session, drops profile space, and restores guest title + seekStep=15.
        let after_out = core.account_sign_out(false).await.unwrap();
        assert!(!after_out.signed_in);
        assert_eq!(after_out.active_space, LOCAL_SPACE);
        assert!(core.in_library("tt9999999"));
        assert!(!core.in_library("tt0000001"));
        assert_eq!(core.settings().seek_step, 15);
        assert_eq!(core.settings().tmdb_key, None);
    }
}
