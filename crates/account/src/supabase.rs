//! Pure Rust Supabase REST client covering Auth (OTP + magiclink + refresh), Edge Functions
//! (`tv-sign-in`), Profiles CRUD, compact `library`/`progress`/`anime_links`/`playlists` sync,
//! and `profile_settings` LWW storage (`src/lib/account/supabase.ts`, `docs/supabase-storage.md`).

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Duration as ChronoDuration};
use polar_library::{AnimeLink, Changes, Progress, SyncLibraryItem};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::avatars::normalize_avatar;
use crate::progress_codec::{
    convert_library_pull_row, convert_link_pull_row, convert_playlist_pull_row, convert_progress_pull_row,
    to_library_push_rows, to_link_push_row, to_pg_hex, to_progress_push_rows, LibraryPullRow, LinkPullRow,
    PlaylistPullRow, PlaylistPushRow, ProgressPullRow, RemotePlaylist,
};
use crate::tv_sign_in::{normalize_tv_code, TvClaim, TvSignInRequest};
use crate::AccountError;

const PAGE_SIZE: usize = 1000;
const PULL_OVERLAP_MS: i64 = 10_000;
const EVERY_EPISODE_TTL: Duration = Duration::from_secs(10 * 60);

const LIBRARY_COLUMNS: &str = "meta_id,kind,added_at,updated_at,synced_at";
const PROGRESS_COLUMNS: &str = "meta_id,kind,entries,updated_at,synced_at";
const LINK_COLUMNS: &str = "anilist,canonical,mal,kitsu,deleted,updated_at,synced_at";
const PLAYLIST_COLUMNS: &str = "id,name,items,deleted,updated_at,synced_at";
const PROFILE_COLUMNS: &str = "id,name,avatar,position";
const PROFILE_LOCK_COLUMNS: &str = "id,name,avatar,position,pin_hash,viewing_limit,viewing_hide_unrated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupabaseConfig {
    pub url: String,
    pub publishable_key: String,
}

impl SupabaseConfig {
    pub fn normalized(url: &str, publishable_key: &str) -> Option<Self> {
        let url = url.trim().trim_end_matches('/');
        let key = publishable_key.trim();
        if url.is_empty() || key.is_empty() {
            return None;
        }
        if !(url.starts_with("https://") || url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost"))
        {
            return None;
        }
        Some(Self { url: url.to_owned(), publishable_key: key.to_owned() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountUser {
    pub id: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_email: Option<String>,
}

/// Persisted exclusively in the OS Keychain — never written to `polarity.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSession {
    pub access_token: String,
    pub refresh_token: String,
    /// Epoch seconds when `access_token` expires.
    pub expires_at: u64,
    pub user: AccountUser,
}

impl AuthSession {
    /// True when the access token is expired or within 60 seconds of expiring.
    pub fn needs_refresh(&self, now_sec: u64) -> bool {
        now_sec.saturating_add(60) >= self.expires_at
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLock {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewing_limit: Option<u8>,
    #[serde(default)]
    pub hide_unrated: bool,
}

/// Patch sent to Supabase `profiles` lock columns (`pin_hash`, `viewing_limit`, `viewing_hide_unrated`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileLockPatch {
    /// `Some(Some(hash))` sets PIN hash, `Some(None)` clears PIN, `None` leaves unchanged.
    pub pin_hash: Option<Option<String>>,
    /// `Some(Some(1..=21))` sets viewing age limit, `Some(None)` clears limit, `None` leaves unchanged.
    pub viewing_limit: Option<Option<u8>>,
    /// `Some(bool)` updates `viewing_hide_unrated`, `None` leaves unchanged.
    pub hide_unrated: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub position: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<ProfileLock>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendSettings {
    pub code: String,
    pub online: bool,
    pub watching: bool,
    pub join: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FriendRelationState {
    Pending,
    Accepted,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendEntry {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub state: FriendRelationState,
    pub incoming: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FriendRequestResult {
    Sent,
    Accepted,
    Already,
    Blocked,
}

#[derive(Debug, Clone)]
pub struct PulledSpace {
    pub library: Vec<SyncLibraryItem>,
    pub progress: Vec<Progress>,
    pub links: Option<Vec<AnimeLink>>,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PushSpaceResult {
    pub links_supported: bool,
    pub unsent_progress_metas: Vec<String>,
    pub limit_kinds: Vec<&'static str>,
    pub limit_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RemoteSettings {
    pub data: Map<String, Value>,
    pub updated_at: u64,
}

#[derive(Debug, Clone)]
pub struct PulledPlaylists {
    pub playlists: Vec<RemotePlaylist>,
    pub cursor: Option<String>,
}

pub struct SupabaseClient {
    config: SupabaseConfig,
    http: reqwest::Client,
    apikey_header: Option<HeaderValue>,
    anon_auth_header: Option<HeaderValue>,
    every_episode_cache: Mutex<Option<(bool, Instant)>>,
}

impl SupabaseClient {
    pub fn new(config: SupabaseConfig, http: reqwest::Client) -> Self {
        let apikey_header = HeaderValue::from_str(&config.publishable_key).ok();
        let anon_auth_header = HeaderValue::from_str(&format!("Bearer {}", config.publishable_key)).ok();
        Self { config, http, apikey_header, anon_auth_header, every_episode_cache: Mutex::new(None) }
    }

    pub fn config(&self) -> &SupabaseConfig {
        &self.config
    }

    fn base_headers(&self, access_token: Option<&str>) -> Result<HeaderMap, AccountError> {
        let mut h = HeaderMap::with_capacity(4);
        let apikey = match &self.apikey_header {
            Some(v) => v.clone(),
            None => HeaderValue::from_str(&self.config.publishable_key)
                .map_err(|e| AccountError::Unknown(format!("invalid publishable key: {e}")))?,
        };
        h.insert("apikey", apikey);
        let auth = match access_token {
            Some(tok) => HeaderValue::from_str(&format!("Bearer {tok}"))
                .map_err(|e| AccountError::Unknown(format!("invalid auth header: {e}")))?,
            None => match &self.anon_auth_header {
                Some(v) => v.clone(),
                None => HeaderValue::from_str(&format!("Bearer {}", self.config.publishable_key))
                    .map_err(|e| AccountError::Unknown(format!("invalid auth header: {e}")))?,
            },
        };
        h.insert(AUTHORIZATION, auth);
        h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(h)
    }

    // --- Auth (/auth/v1) -----------------------------------------------------

    /// Sends a 6-digit sign-in / sign-up code to `email` via Supabase Auth OTP.
    pub async fn send_otp(&self, email: &str, captcha_token: Option<&str>) -> Result<(), AccountError> {
        let mut body = json!({
            "email": email.trim(),
            "create_user": true,
        });
        if let Some(tok) = captcha_token.filter(|s| !s.is_empty()) {
            body["gotrue_meta_security"] = json!({ "captcha_token": tok });
        }
        let resp = self
            .http
            .post(format!("{}/auth/v1/otp", self.config.url))
            .headers(self.base_headers(None)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        if resp.status().is_success() {
            return Ok(());
        }
        let status = resp.status().as_u16();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        Err(map_auth_error(status, &payload))
    }

    /// Verifies a 6-digit email OTP code and returns the authenticated [`AuthSession`].
    pub async fn verify_otp(&self, email: &str, code: &str) -> Result<AuthSession, AccountError> {
        let clean_code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let body = json!({
            "email": email.trim(),
            "token": clean_code,
            "type": "email",
        });
        let resp = self
            .http
            .post(format!("{}/auth/v1/verify", self.config.url))
            .headers(self.base_headers(None)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_session_response(resp).await
    }

    /// Completes a TV / device-code sign-in using the one-time magic-link `token_hash`.
    pub async fn verify_magiclink(&self, token_hash: &str) -> Result<AuthSession, AccountError> {
        let body = json!({
            "token_hash": token_hash,
            "type": "magiclink",
        });
        let resp = self
            .http
            .post(format!("{}/auth/v1/verify", self.config.url))
            .headers(self.base_headers(None)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_session_response(resp).await
    }

    /// Exchanges a refresh token for a fresh [`AuthSession`].
    pub async fn refresh_session(&self, refresh_token: &str) -> Result<AuthSession, AccountError> {
        let body = json!({ "refresh_token": refresh_token });
        let resp = self
            .http
            .post(format!("{}/auth/v1/token?grant_type=refresh_token", self.config.url))
            .headers(self.base_headers(None)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_session_response(resp).await
    }

    /// Fetches the latest user record from the server.
    pub async fn get_user(&self, access_token: &str) -> Result<AccountUser, AccountError> {
        let resp = self
            .http
            .get(format!("{}/auth/v1/user", self.config.url))
            .headers(self.base_headers(Some(access_token))?)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        let status = resp.status().as_u16();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            parse_user(&payload)
                .ok_or_else(|| AccountError::Unauthorized("Your sign-in expired. Sign in again.".into()))
        } else {
            Err(map_auth_error(status, &payload))
        }
    }

    /// Signs out this device's session locally on Supabase Auth (`scope=local`).
    pub async fn sign_out(&self, access_token: &str) -> Result<(), AccountError> {
        let resp = self
            .http
            .post(format!("{}/auth/v1/logout?scope=local", self.config.url))
            .headers(self.base_headers(Some(access_token))?)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        if resp.status().is_success() || resp.status().as_u16() == 401 {
            return Ok(());
        }
        let status = resp.status().as_u16();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        Err(map_auth_error(status, &payload))
    }

    // --- TV / Device Sign-In Edge Function (/functions/v1/tv-sign-in) --------

    async fn tv_function(&self, access_token: Option<&str>, body: Value) -> Result<Map<String, Value>, AccountError> {
        let resp = self
            .http
            .post(format!("{}/functions/v1/tv-sign-in", self.config.url))
            .headers(self.base_headers(access_token)?)
            .json(&body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        let status = resp.status().as_u16();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(payload.as_object().cloned().unwrap_or_default());
        }
        let code = payload.get("error").and_then(Value::as_str);
        Err(map_tv_error(status, code))
    }

    pub async fn tv_start(&self, device_label: &str) -> Result<TvSignInRequest, AccountError> {
        let r = self.tv_function(None, json!({ "action": "start", "device": device_label })).await?;
        let code = r.get("code").and_then(Value::as_str).filter(|s| !s.is_empty());
        let poll = r.get("poll").and_then(Value::as_str).filter(|s| !s.is_empty());
        let expires_in = r.get("expiresIn").and_then(Value::as_u64);
        match (code, poll, expires_in) {
            (Some(code), Some(poll), Some(secs)) => {
                let now_ms = now_epoch_ms();
                Ok(TvSignInRequest {
                    code: code.to_owned(),
                    poll: poll.to_owned(),
                    expires_at_ms: now_ms.saturating_add(secs.saturating_mul(1000)),
                })
            }
            _ => Err(AccountError::Unknown("The server's answer didn't make sense.".into())),
        }
    }

    pub async fn tv_claim(&self, poll: &str) -> Result<TvClaim, AccountError> {
        let r = self.tv_function(None, json!({ "action": "claim", "poll": poll })).await?;
        let state = r.get("state").and_then(Value::as_str).unwrap_or("expired");
        if state == "approved" {
            if let Some(hash) = r.get("tokenHash").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                return Ok(TvClaim::Approved { token_hash: hash.to_owned() });
            }
        }
        Ok(match state {
            "pending" => TvClaim::Pending,
            "denied" => TvClaim::Denied,
            _ => TvClaim::Expired,
        })
    }

    pub async fn tv_look(&self, access_token: &str, code: &str) -> Result<String, AccountError> {
        let r =
            self.tv_function(Some(access_token), json!({ "action": "look", "code": normalize_tv_code(code) })).await?;
        Ok(r.get("device").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("a device").to_owned())
    }

    pub async fn tv_answer(&self, access_token: &str, code: &str, approve: bool) -> Result<(), AccountError> {
        let _ = self
            .tv_function(
                Some(access_token),
                json!({ "action": "answer", "code": normalize_tv_code(code), "approve": approve }),
            )
            .await?;
        Ok(())
    }

    // --- Profiles (/rest/v1/profiles) ----------------------------------------

    pub async fn list_profiles(&self, access_token: &str) -> Result<Vec<Profile>, AccountError> {
        let query = |cols: &str| {
            format!(
                "{}/rest/v1/profiles?select={}&order=position.asc,created_at.asc",
                self.config.url,
                urlencoding::encode(cols)
            )
        };
        let rows = match self.pg_get_json(access_token, &query(PROFILE_LOCK_COLUMNS), None).await {
            Ok(v) => v,
            Err(AccountError::NotSetUp(_)) => self.pg_get_json(access_token, &query(PROFILE_COLUMNS), None).await?,
            Err(e) => return Err(e),
        };
        Ok(rows.as_array().map(|arr| arr.iter().filter_map(parse_profile).collect()).unwrap_or_default())
    }

    pub async fn create_profile(
        &self,
        access_token: &str,
        name: &str,
        avatar: &str,
        position: i32,
    ) -> Result<Profile, AccountError> {
        let body = json!({
            "name": name.trim(),
            "avatar": normalize_avatar(avatar),
            "position": position,
        });
        let url_lock =
            format!("{}/rest/v1/profiles?select={}", self.config.url, urlencoding::encode(PROFILE_LOCK_COLUMNS));
        let res = match self.pg_post_json(access_token, &url_lock, &body, "return=representation").await {
            Ok(v) => v,
            Err(AccountError::NotSetUp(_)) => {
                let url_plain =
                    format!("{}/rest/v1/profiles?select={}", self.config.url, urlencoding::encode(PROFILE_COLUMNS));
                self.pg_post_json(access_token, &url_plain, &body, "return=representation").await?
            }
            Err(e) => return Err(e),
        };
        res.as_array()
            .and_then(|arr| arr.first())
            .and_then(parse_profile)
            .ok_or_else(|| AccountError::Unknown("Server did not return the created profile.".into()))
    }

    pub async fn update_profile(
        &self,
        access_token: &str,
        profile_id: &str,
        name: Option<&str>,
        avatar: Option<&str>,
    ) -> Result<Profile, AccountError> {
        let mut patch = Map::new();
        if let Some(n) = name {
            patch.insert("name".into(), Value::String(n.trim().to_owned()));
        }
        if let Some(a) = avatar {
            patch.insert("avatar".into(), Value::String(normalize_avatar(a).to_owned()));
        }
        let body = Value::Object(patch);
        let url_lock = format!(
            "{}/rest/v1/profiles?id=eq.{}&select={}",
            self.config.url,
            urlencoding::encode(profile_id),
            urlencoding::encode(PROFILE_LOCK_COLUMNS)
        );
        let res = match self.pg_patch_json(access_token, &url_lock, &body, "return=representation").await {
            Ok(v) => v,
            Err(AccountError::NotSetUp(_)) => {
                let url_plain = format!(
                    "{}/rest/v1/profiles?id=eq.{}&select={}",
                    self.config.url,
                    urlencoding::encode(profile_id),
                    urlencoding::encode(PROFILE_COLUMNS)
                );
                self.pg_patch_json(access_token, &url_plain, &body, "return=representation").await?
            }
            Err(e) => return Err(e),
        };
        res.as_array()
            .and_then(|arr| arr.first())
            .and_then(parse_profile)
            .ok_or_else(|| AccountError::Unknown("Profile not found.".into()))
    }

    /// Updates a profile's PIN hash, viewing age limit (`1..=21`), and `viewing_hide_unrated` columns.
    /// Does not fall back on unmigrated servers (returns `AccountError::NotSetUp`).
    pub async fn update_profile_lock(
        &self,
        access_token: &str,
        profile_id: &str,
        patch: &ProfileLockPatch,
    ) -> Result<Profile, AccountError> {
        let mut body = Map::new();
        if let Some(pin_change) = &patch.pin_hash {
            match pin_change {
                Some(hash) if !hash.is_empty() => {
                    body.insert("pin_hash".into(), Value::String(hash.clone()));
                }
                _ => {
                    body.insert("pin_hash".into(), Value::Null);
                }
            }
        }
        let mut cleared_limit = false;
        if let Some(limit_change) = patch.viewing_limit {
            match limit_change {
                Some(age) if (1..=21).contains(&age) => {
                    body.insert("viewing_limit".into(), Value::Number(age.into()));
                }
                Some(_) => {
                    return Err(AccountError::Unknown("Viewing limit must be between 1 and 21.".into()));
                }
                None => {
                    body.insert("viewing_limit".into(), Value::Null);
                    cleared_limit = true;
                }
            }
        }
        if let Some(hide) = patch.hide_unrated {
            body.insert("viewing_hide_unrated".into(), Value::Bool(if cleared_limit { false } else { hide }));
        } else if cleared_limit {
            body.insert("viewing_hide_unrated".into(), Value::Bool(false));
        }

        let url = format!(
            "{}/rest/v1/profiles?id=eq.{}&select={}",
            self.config.url,
            urlencoding::encode(profile_id),
            urlencoding::encode(PROFILE_LOCK_COLUMNS)
        );
        let res = self.pg_patch_json(access_token, &url, &Value::Object(body), "return=representation").await?;
        res.as_array()
            .and_then(|arr| arr.first())
            .and_then(parse_profile)
            .ok_or_else(|| AccountError::Unknown("Profile not found.".into()))
    }

    pub async fn delete_profile(&self, access_token: &str, profile_id: &str) -> Result<(), AccountError> {
        let url = format!("{}/rest/v1/profiles?id=eq.{}", self.config.url, urlencoding::encode(profile_id));
        let resp = self
            .http
            .delete(url)
            .headers(self.base_headers(Some(access_token))?)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        if resp.status().is_success() {
            return Ok(());
        }
        let status = resp.status().as_u16();
        let payload: Value = resp.json().await.unwrap_or(Value::Null);
        Err(map_pg_error(status, &payload))
    }

    // --- Space Sync (library, progress, anime_links) -------------------------

    pub async fn server_keeps_every_episode(&self, access_token: &str) -> bool {
        if let Ok(guard) = self.every_episode_cache.lock() {
            if let Some((cached, at)) = *guard {
                if at.elapsed() < EVERY_EPISODE_TTL {
                    return cached;
                }
            }
        }
        let url = format!("{}/rest/v1/rpc/polar_every_episode", self.config.url);
        let res = self.pg_post_json(access_token, &url, &json!({}), "").await;
        match res {
            Ok(Value::Bool(b)) => {
                if let Ok(mut guard) = self.every_episode_cache.lock() {
                    *guard = Some((b, Instant::now()));
                }
                b
            }
            Ok(_) => {
                if let Ok(mut guard) = self.every_episode_cache.lock() {
                    *guard = Some((false, Instant::now()));
                }
                false
            }
            Err(AccountError::NotSetUp(_)) => {
                if let Ok(mut guard) = self.every_episode_cache.lock() {
                    *guard = Some((false, Instant::now()));
                }
                false
            }
            Err(_) => self.every_episode_cache.lock().ok().and_then(|g| g.map(|(v, _)| v)).unwrap_or(false),
        }
    }

    pub async fn pull_space(
        &self,
        access_token: &str,
        profile_id: &str,
        cursor: Option<&str>,
    ) -> Result<PulledSpace, AccountError> {
        let since = cursor.and_then(cursor_with_overlap);
        let (lib_res, prog_res, links_res) = tokio::join!(
            self.pull_all_typed::<LibraryPullRow>(
                access_token,
                "library",
                "meta_id",
                profile_id,
                since.as_deref(),
                LIBRARY_COLUMNS,
            ),
            self.pull_all_typed::<ProgressPullRow>(
                access_token,
                "progress",
                "meta_id",
                profile_id,
                since.as_deref(),
                PROGRESS_COLUMNS,
            ),
            self.pull_all_typed::<LinkPullRow>(
                access_token,
                "anime_links",
                "anilist",
                profile_id,
                since.as_deref(),
                LINK_COLUMNS,
            ),
        );
        let lib_rows = lib_res?;
        let prog_rows = prog_res?;
        let link_rows = match links_res {
            Ok(rows) => Some(rows),
            Err(AccountError::NotSetUp(_)) => None,
            Err(e) => return Err(e),
        };

        let mut next_cursor = cursor.map(str::to_owned);
        let mut advance = |at: Option<&str>| {
            if let Some(at) = at {
                if next_cursor.as_deref().is_none_or(|cur| at > cur) {
                    next_cursor = Some(at.to_owned());
                }
            }
        };
        for r in &lib_rows {
            advance(r.synced_at.as_deref());
        }
        for r in &prog_rows {
            advance(r.synced_at.as_deref());
        }
        if let Some(rows) = &link_rows {
            for r in rows {
                advance(r.synced_at.as_deref());
            }
        }

        let library = lib_rows.into_iter().filter_map(convert_library_pull_row).collect();
        let progress = prog_rows.into_iter().filter_map(convert_progress_pull_row).flatten().collect();
        let links = link_rows.map(|rows| rows.into_iter().filter_map(convert_link_pull_row).collect());

        Ok(PulledSpace { library, progress, links, cursor: next_cursor })
    }

    pub async fn push_space(
        &self,
        access_token: &str,
        profile_id: &str,
        changes: &Changes,
    ) -> Result<PushSpaceResult, AccountError> {
        let lib_fut = async {
            if changes.library.is_empty() {
                return Ok(None);
            }
            let lib_rows = to_library_push_rows(profile_id, &changes.library);
            self.upsert_chunked(access_token, "library", "profile_id,meta_id", &lib_rows).await
        };

        let prog_fut = async {
            if changes.progress.is_empty() {
                return Ok((None, Vec::new()));
            }
            let every_ep = self.server_keeps_every_episode(access_token).await;
            let (prog_rows, unsent) = to_progress_push_rows(profile_id, &changes.progress, every_ep);
            let limit = self.upsert_chunked(access_token, "progress", "profile_id,meta_id", &prog_rows).await?;
            Ok((limit, unsent))
        };

        let links_fut = async {
            if changes.links.is_empty() {
                return Ok((true, None));
            }
            let link_rows: Vec<_> = changes.links.iter().map(|l| to_link_push_row(profile_id, l)).collect();
            match self.upsert_chunked(access_token, "anime_links", "profile_id,anilist", &link_rows).await {
                Ok(limit) => Ok((true, limit)),
                Err(AccountError::NotSetUp(_)) => Ok((false, None)),
                Err(e) => Err(e),
            }
        };

        let (lib_res, prog_res, links_res) = tokio::join!(lib_fut, prog_fut, links_fut);

        let mut out = PushSpaceResult { links_supported: true, ..Default::default() };
        if let Some(err) = lib_res? {
            out.limit_kinds.push("library");
            if out.limit_error.is_none() {
                out.limit_error = Some(err);
            }
        }
        let (prog_limit, unsent) = prog_res?;
        out.unsent_progress_metas = unsent;
        if let Some(err) = prog_limit {
            out.limit_kinds.push("progress");
            if out.limit_error.is_none() {
                out.limit_error = Some(err);
            }
        }
        let (links_supported, links_limit) = links_res?;
        out.links_supported = links_supported;
        if let Some(err) = links_limit {
            out.limit_kinds.push("links");
            if out.limit_error.is_none() {
                out.limit_error = Some(err);
            }
        }

        Ok(out)
    }

    async fn upsert_chunked<T: Serialize>(
        &self,
        access_token: &str,
        table: &str,
        on_conflict: &str,
        rows: &[T],
    ) -> Result<Option<String>, AccountError> {
        if rows.is_empty() {
            return Ok(None);
        }
        let url = format!("{}/rest/v1/{}?on_conflict={}", self.config.url, table, urlencoding::encode(on_conflict));
        for chunk in rows.chunks(500) {
            let res = self
                .pg_post_json(access_token, &url, chunk, "resolution=merge-duplicates,return=minimal")
                .await;
            match res {
                Ok(_) => {}
                Err(e) if e.is_limit() => return Ok(Some(e.to_string())),
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    // --- Settings Document (/rest/v1/profile_settings) -----------------------

    pub async fn get_settings(
        &self,
        access_token: &str,
        profile_id: &str,
    ) -> Result<Option<RemoteSettings>, AccountError> {
        let url = format!(
            "{}/rest/v1/profile_settings?profile_id=eq.{}&select=data,updated_at&limit=1",
            self.config.url,
            urlencoding::encode(profile_id)
        );
        let value = self.pg_get_json(access_token, &url, None).await?;
        let Some(row) = value.as_array().and_then(|arr| arr.first()) else {
            return Ok(None);
        };
        let Some(data) = row.get("data").and_then(Value::as_object).cloned() else {
            return Ok(None);
        };
        let updated_at = row.get("updated_at").and_then(Value::as_u64).unwrap_or(0);
        Ok(Some(RemoteSettings { data, updated_at }))
    }

    /// Upserts `profile_settings` and returns the stored `updated_at`, or `None` when the LWW
    /// trigger rejected the write because the server holds a newer document.
    pub async fn put_settings(
        &self,
        access_token: &str,
        profile_id: &str,
        data: &Map<String, Value>,
        updated_at: u64,
    ) -> Result<Option<u64>, AccountError> {
        let url = format!("{}/rest/v1/profile_settings?on_conflict=profile_id&select=updated_at", self.config.url);
        let body = json!({
            "profile_id": profile_id,
            "data": data,
            "updated_at": updated_at,
        });
        let value =
            self.pg_post_json(access_token, &url, &body, "resolution=merge-duplicates,return=representation").await?;
        let Some(row) = value.as_array().and_then(|arr| arr.first()) else {
            return Ok(None);
        };
        Ok(Some(row.get("updated_at").and_then(Value::as_u64).unwrap_or(updated_at)))
    }

    // --- Playlists (/rest/v1/playlists) --------------------------------------

    pub async fn pull_playlists(
        &self,
        access_token: &str,
        profile_id: &str,
        cursor: Option<&str>,
    ) -> Result<PulledPlaylists, AccountError> {
        let since = cursor.and_then(cursor_with_overlap);
        let rows = self
            .pull_all_typed::<PlaylistPullRow>(
                access_token,
                "playlists",
                "id",
                profile_id,
                since.as_deref(),
                PLAYLIST_COLUMNS,
            )
            .await?;
        let mut next_cursor = cursor.map(str::to_owned);
        for r in &rows {
            if let Some(at) = r.synced_at.as_deref() {
                if next_cursor.as_deref().is_none_or(|cur| at > cur) {
                    next_cursor = Some(at.to_owned());
                }
            }
        }
        let playlists = rows.into_iter().filter_map(convert_playlist_pull_row).collect();
        Ok(PulledPlaylists { playlists, cursor: next_cursor })
    }

    pub async fn push_playlists(
        &self,
        access_token: &str,
        profile_id: &str,
        playlists: &[RemotePlaylist],
    ) -> Result<(), AccountError> {
        if playlists.is_empty() {
            return Ok(());
        }
        let rows: Vec<PlaylistPushRow<'_>> = playlists
            .iter()
            .map(|p| PlaylistPushRow {
                id: &p.id,
                profile_id,
                name: &p.name,
                items: to_pg_hex(&p.items),
                deleted: p.deleted,
                updated_at: p.updated_at,
            })
            .collect();
        let url = format!("{}/rest/v1/playlists?on_conflict=id", self.config.url);
        for chunk in rows.chunks(200) {
            let _ = self
                .pg_post_json(access_token, &url, chunk, "resolution=merge-duplicates,return=minimal")
                .await?;
        }
        Ok(())
    }

    // --- Friends (/rest/v1/rpc/friend_*) -------------------------------------

    pub async fn rpc(&self, access_token: &str, name: &str, args: &Value) -> Result<Value, AccountError> {
        let url = format!("{}/rest/v1/rpc/{}", self.config.url, urlencoding::encode(name));
        self.pg_post_json(access_token, &url, args, "").await
    }

    pub async fn friend_settings(
        &self,
        access_token: &str,
        profile_id: &str,
    ) -> Result<Option<FriendSettings>, AccountError> {
        let rows = self.rpc(access_token, "friend_settings", &json!({ "p": profile_id })).await?;
        Ok(rows.as_array().and_then(|arr| arr.iter().find_map(parse_friend_settings)))
    }

    pub async fn friend_on(&self, access_token: &str, profile_id: &str) -> Result<FriendSettings, AccountError> {
        let _ = self.rpc(access_token, "friend_on", &json!({ "p": profile_id })).await?;
        self.friend_settings(access_token, profile_id)
            .await?
            .ok_or_else(|| AccountError::Unknown("Friends didn't turn on. Try again.".into()))
    }

    pub async fn friend_default_on(
        &self,
        access_token: &str,
        profile_id: &str,
    ) -> Result<Option<FriendSettings>, AccountError> {
        match self.rpc(access_token, "friend_default_on", &json!({ "p": profile_id })).await {
            Ok(v) if v.as_str().is_some() => self.friend_settings(access_token, profile_id).await,
            Ok(_) => Ok(None),
            Err(AccountError::NotSetUp(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn friend_off(&self, access_token: &str, profile_id: &str) -> Result<(), AccountError> {
        let _ = self.rpc(access_token, "friend_off", &json!({ "p": profile_id })).await?;
        Ok(())
    }

    pub async fn friend_reset_code(&self, access_token: &str, profile_id: &str) -> Result<String, AccountError> {
        let val = self.rpc(access_token, "friend_code_reset", &json!({ "p": profile_id })).await?;
        val.as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| AccountError::Unknown("Server did not return a new friend code.".into()))
    }

    pub async fn friend_set_privacy(
        &self,
        access_token: &str,
        profile_id: &str,
        online: bool,
        watching: bool,
        joinable: bool,
    ) -> Result<(), AccountError> {
        let _ = self
            .rpc(
                access_token,
                "friend_privacy",
                &json!({
                    "p": profile_id,
                    "show_online": online,
                    "show_watching": watching,
                    "joinable": joinable,
                }),
            )
            .await?;
        Ok(())
    }

    pub async fn friend_list(&self, access_token: &str, profile_id: &str) -> Result<Vec<FriendEntry>, AccountError> {
        let rows = self.rpc(access_token, "friend_list", &json!({ "p": profile_id })).await?;
        Ok(rows.as_array().map(|arr| arr.iter().filter_map(parse_friend_entry).collect()).unwrap_or_default())
    }

    pub async fn friend_request(
        &self,
        access_token: &str,
        profile_id: &str,
        code: &str,
    ) -> Result<FriendRequestResult, AccountError> {
        let val = self.rpc(access_token, "friend_request", &json!({ "p": profile_id, "friend_code": code })).await?;
        match val.as_str().unwrap_or("") {
            "unknown" => Err(AccountError::Unknown("No profile has that friend code.".into())),
            "accepted" => Ok(FriendRequestResult::Accepted),
            "already" => Ok(FriendRequestResult::Already),
            "blocked" => Ok(FriendRequestResult::Blocked),
            _ => Ok(FriendRequestResult::Sent),
        }
    }

    pub async fn friend_respond(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
        accept: bool,
    ) -> Result<(), AccountError> {
        let _ = self
            .rpc(access_token, "friend_respond", &json!({ "p": profile_id, "other": other_id, "accept": accept }))
            .await?;
        Ok(())
    }

    pub async fn friend_remove(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
    ) -> Result<(), AccountError> {
        let _ = self.rpc(access_token, "friend_remove", &json!({ "p": profile_id, "other": other_id })).await?;
        Ok(())
    }

    pub async fn friend_block(&self, access_token: &str, profile_id: &str, other_id: &str) -> Result<(), AccountError> {
        let _ = self.rpc(access_token, "friend_block", &json!({ "p": profile_id, "other": other_id })).await?;
        Ok(())
    }

    pub async fn friend_unblock(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
    ) -> Result<(), AccountError> {
        let _ = self.rpc(access_token, "friend_unblock", &json!({ "p": profile_id, "other": other_id })).await?;
        Ok(())
    }

    pub async fn friend_invite(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
        party_code: &str,
    ) -> Result<(), AccountError> {
        let _ = self
            .rpc(access_token, "friend_invite", &json!({ "p": profile_id, "other": other_id, "party": party_code }))
            .await?;
        Ok(())
    }

    // --- Low-level PostgREST helpers -----------------------------------------

    async fn pull_all_typed<T: serde::de::DeserializeOwned>(
        &self,
        access_token: &str,
        table: &str,
        key: &str,
        profile_id: &str,
        since: Option<&str>,
        columns: &str,
    ) -> Result<Vec<T>, AccountError> {
        let mut url = format!(
            "{}/rest/v1/{}?select={}&profile_id=eq.{}&order=synced_at.asc,{}.asc",
            self.config.url,
            table,
            urlencoding::encode(columns),
            urlencoding::encode(profile_id),
            urlencoding::encode(key),
        );
        if let Some(s) = since {
            url.push_str("&synced_at=gt.");
            url.push_str(&urlencoding::encode(s));
        }
        let mut out = Vec::new();
        let mut from = 0usize;
        loop {
            let range = format!("{}-{}", from, from + PAGE_SIZE - 1);
            let page: Vec<T> = self.pg_get_typed(access_token, &url, Some(&range)).await?;
            let count = page.len();
            out.extend(page);
            if count < PAGE_SIZE {
                return Ok(out);
            }
            from += PAGE_SIZE;
        }
    }

    async fn pg_get_typed<T: serde::de::DeserializeOwned + Default>(
        &self,
        access_token: &str,
        url: &str,
        range: Option<&str>,
    ) -> Result<T, AccountError> {
        let mut headers = self.base_headers(Some(access_token))?;
        if let Some(r) = range {
            headers.insert("Range-Unit", HeaderValue::from_static("items"));
            headers.insert("Range", HeaderValue::from_str(r).map_err(|e| AccountError::Unknown(e.to_string()))?);
        }
        let resp = self
            .http
            .get(url)
            .headers(headers)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_pg_response_typed(resp).await
    }

    async fn pg_get_json(&self, access_token: &str, url: &str, range: Option<&str>) -> Result<Value, AccountError> {
        let mut headers = self.base_headers(Some(access_token))?;
        if let Some(r) = range {
            headers.insert("Range-Unit", HeaderValue::from_static("items"));
            headers.insert("Range", HeaderValue::from_str(r).map_err(|e| AccountError::Unknown(e.to_string()))?);
        }
        let resp = self
            .http
            .get(url)
            .headers(headers)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_pg_response(resp).await
    }

    async fn pg_post_json<T: Serialize + ?Sized>(
        &self,
        access_token: &str,
        url: &str,
        body: &T,
        prefer: &str,
    ) -> Result<Value, AccountError> {
        let mut headers = self.base_headers(Some(access_token))?;
        if !prefer.is_empty() {
            headers.insert("Prefer", HeaderValue::from_str(prefer).map_err(|e| AccountError::Unknown(e.to_string()))?);
        }
        let resp = self
            .http
            .post(url)
            .headers(headers)
            .json(body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_pg_response(resp).await
    }

    async fn pg_patch_json<T: Serialize + ?Sized>(
        &self,
        access_token: &str,
        url: &str,
        body: &T,
        prefer: &str,
    ) -> Result<Value, AccountError> {
        let mut headers = self.base_headers(Some(access_token))?;
        if !prefer.is_empty() {
            headers.insert("Prefer", HeaderValue::from_str(prefer).map_err(|e| AccountError::Unknown(e.to_string()))?);
        }
        let resp = self
            .http
            .patch(url)
            .headers(headers)
            .json(body)
            .send()
            .await
            .map_err(|_| AccountError::Network("Can't reach the server. Check your connection.".into()))?;
        parse_pg_response(resp).await
    }
}

// --- Parsing & Error Mapping -------------------------------------------------

fn cursor_with_overlap(cursor: &str) -> Option<String> {
    let dt = DateTime::parse_from_rfc3339(cursor).ok()?;
    let shifted = dt - ChronoDuration::milliseconds(PULL_OVERLAP_MS);
    Some(shifted.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn now_epoch_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn now_epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn parse_friend_settings(v: &Value) -> Option<FriendSettings> {
    let obj = v.as_object()?;
    let code = obj.get("code")?.as_str()?.trim();
    if code.is_empty() {
        return None;
    }
    Some(FriendSettings {
        code: code.to_owned(),
        online: obj.get("show_online").and_then(Value::as_bool).unwrap_or(true),
        watching: obj.get("show_watching").and_then(Value::as_bool).unwrap_or(true),
        join: obj.get("joinable").and_then(Value::as_bool).unwrap_or(true),
    })
}

fn parse_friend_entry(v: &Value) -> Option<FriendEntry> {
    let obj = v.as_object()?;
    let id = obj.get("id")?.as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let state = match obj.get("state")?.as_str()? {
        "pending" => FriendRelationState::Pending,
        "accepted" => FriendRelationState::Accepted,
        "blocked" => FriendRelationState::Blocked,
        _ => return None,
    };
    Some(FriendEntry {
        id: id.to_owned(),
        name: obj.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
        avatar: normalize_avatar(obj.get("avatar").and_then(Value::as_str).unwrap_or("")).to_owned(),
        state,
        incoming: obj.get("incoming").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn parse_user(v: &Value) -> Option<AccountUser> {
    let obj = v.as_object()?;
    let id = obj.get("id")?.as_str()?.to_owned();
    if id.is_empty() {
        return None;
    }
    let email = obj.get("email").and_then(Value::as_str).unwrap_or("").to_owned();
    let new_email = obj.get("new_email").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
    Some(AccountUser { id, email, new_email })
}

async fn parse_session_response(resp: reqwest::Response) -> Result<AuthSession, AccountError> {
    let status = resp.status().as_u16();
    let payload: Value = resp.json().await.unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        return Err(map_auth_error(status, &payload));
    }
    // Supabase `/verify` returns `{ access_token, refresh_token, expires_in, expires_at, user }`
    // or `{ session: { ... }, user: { ... } }` depending on GoTrue version.
    let session_obj = payload.get("session").and_then(Value::as_object).or_else(|| payload.as_object());
    let Some(obj) = session_obj else {
        return Err(AccountError::InvalidCode("That code is wrong or has expired.".into()));
    };
    let access_token = obj
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AccountError::InvalidCode("That code is wrong or has expired.".into()))?
        .to_owned();
    let refresh_token = obj
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AccountError::InvalidCode("That code is wrong or has expired.".into()))?
        .to_owned();
    let expires_at = obj
        .get("expires_at")
        .and_then(Value::as_u64)
        .or_else(|| obj.get("expires_in").and_then(Value::as_u64).map(|sec| now_epoch_secs().saturating_add(sec)))
        .unwrap_or_else(|| now_epoch_secs().saturating_add(3600));
    let user_val = obj.get("user").or_else(|| payload.get("user"));
    let user = user_val
        .and_then(parse_user)
        .ok_or_else(|| AccountError::InvalidCode("That code is wrong or has expired.".into()))?;
    Ok(AuthSession { access_token, refresh_token, expires_at, user })
}

async fn parse_pg_response(resp: reqwest::Response) -> Result<Value, AccountError> {
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap_or_default();
    if (200..300).contains(&status) {
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        return serde_json::from_str(&text).map_err(|e| AccountError::Unknown(e.to_string()));
    }
    let payload: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Err(map_pg_error(status, &payload))
}

async fn parse_pg_response_typed<T: serde::de::DeserializeOwned + Default>(
    resp: reqwest::Response,
) -> Result<T, AccountError> {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.unwrap_or_default();
    if (200..300).contains(&status) {
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(T::default());
        }
        return serde_json::from_slice(&bytes).map_err(|e| AccountError::Unknown(e.to_string()));
    }
    let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Err(map_pg_error(status, &payload))
}

fn parse_profile(v: &Value) -> Option<Profile> {
    let obj = v.as_object()?;
    let id = obj.get("id")?.as_str()?.to_owned();
    if id.is_empty() {
        return None;
    }
    let name = obj.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
    let avatar = normalize_avatar(obj.get("avatar").and_then(Value::as_str).unwrap_or("")).to_owned();
    let position = obj.get("position").and_then(Value::as_i64).unwrap_or(0) as i32;
    let lock = if obj.contains_key("pin_hash") && obj.contains_key("viewing_limit") {
        let pin_hash = obj.get("pin_hash").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let viewing_limit =
            obj.get("viewing_limit").and_then(Value::as_u64).filter(|&n| (1..=21).contains(&n)).map(|n| n as u8);
        let hide_unrated =
            viewing_limit.is_some() && obj.get("viewing_hide_unrated").and_then(Value::as_bool).unwrap_or(false);
        Some(ProfileLock { pin_hash, viewing_limit, hide_unrated })
    } else {
        None
    };
    Some(Profile { id, name, avatar, position, lock })
}

fn map_auth_error(status: u16, payload: &Value) -> AccountError {
    let code = payload.get("error_code").or_else(|| payload.get("code")).and_then(Value::as_str).unwrap_or("");
    let msg = payload
        .get("msg")
        .or_else(|| payload.get("error_description"))
        .or_else(|| payload.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("Something went wrong.");

    match code {
        "email_exists" => AccountError::EmailTaken("That email address is already used by another account.".into()),
        "email_address_invalid" | "validation_failed" => {
            AccountError::InvalidEmail("Enter a valid email address.".into())
        }
        "otp_expired" | "invalid_credentials" => AccountError::InvalidCode("That code is wrong or has expired.".into()),
        "captcha_failed" => AccountError::CaptchaNeeded("Confirm you're a person to get a code.".into()),
        "over_email_send_rate_limit" | "over_request_rate_limit" => {
            AccountError::RateLimited("Too many attempts. Try again in a few minutes.".into())
        }
        "otp_disabled" | "signup_disabled" => AccountError::Unknown(
            "This server isn't taking sign-ins from this email. Ask whoever runs it to invite you.".into(),
        ),
        _ if status == 401 => AccountError::Unauthorized("Your sign-in expired. Sign in again.".into()),
        _ if status == 429 => AccountError::RateLimited("Too many attempts. Try again in a few minutes.".into()),
        _ => AccountError::Unknown(msg.to_owned()),
    }
}

fn map_tv_error(status: u16, code: Option<&str>) -> AccountError {
    match code {
        Some("invalid_code") => {
            AccountError::InvalidCode("That code is wrong or has expired. Check the code on the TV.".into())
        }
        Some("rate_limited") => AccountError::RateLimited("Too many attempts. Try again in a few minutes.".into()),
        Some("signed_out") => {
            AccountError::Unauthorized("Your sign-in on this device has expired. Sign in again first.".into())
        }
        _ if status == 404 => {
            AccountError::NotSetUp("Signing in with a code isn't set up on this account server yet.".into())
        }
        _ => AccountError::Unknown("Something went wrong. Try again.".into()),
    }
}

fn map_pg_error(status: u16, payload: &Value) -> AccountError {
    let code = payload.get("code").and_then(Value::as_str).unwrap_or("");
    let msg = payload.get("message").and_then(Value::as_str).unwrap_or("Something went wrong.");

    if status == 401 || code == "PGRST301" {
        return AccountError::Unauthorized("Your sign-in expired. Sign in again.".into());
    }
    if code == "P0001" {
        match msg {
            "profile_limit" => return AccountError::ProfileLimit("An account can have up to 5 profiles.".into()),
            "library_limit" => {
                return AccountError::LibraryLimit(
                    "The account's library is full: up to 5,000 titles a profile and 10,000 an account.".into(),
                )
            }
            "progress_limit" => {
                return AccountError::ProgressLimit(
                    "The account's watch history is full: up to 5,000 titles a profile and 10,000 an account.".into(),
                )
            }
            "anime_links_limit" => {
                return AccountError::AnimeLinksLimit(
                    "The account's anime choices are full: up to 5,000 a profile.".into(),
                )
            }
            "playlist_limit" => {
                return AccountError::PlaylistLimit(
                    "A profile can have up to 100 playlists, and keeps up to 1,000 with the ones removed lately."
                        .into(),
                )
            }
            _ => {}
        }
    }
    if code == "23514" && msg.contains("profile_settings") {
        return AccountError::SettingsTooLarge("This profile's settings are too large to sync.".into());
    }
    if matches!(code, "PGRST205" | "42P01" | "PGRST204" | "42703" | "PGRST202" | "42883") {
        return AccountError::NotSetUp(msg.to_owned());
    }
    AccountError::Unknown(msg.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    type Handler = Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync>;

    async fn spawn_mock_server(handler: Handler) -> String {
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
    async fn full_auth_profiles_sync_and_tv_sign_in_roundtrip() {
        let pushed_settings: Arc<Mutex<Option<Value>>> = Arc::new(Mutex::new(None));
        let pushed_settings_ref = pushed_settings.clone();

        let base = spawn_mock_server(Arc::new(move |method, path, body| {
            if method == "POST" && path == "/auth/v1/otp" {
                return (200, "{}".into());
            }
            if method == "POST" && path == "/auth/v1/verify" {
                return (
                    200,
                    json!({
                        "access_token": "ACCESS_TOKEN",
                        "refresh_token": "REFRESH_TOKEN",
                        "expires_in": 3600,
                        "user": { "id": "user-1", "email": "viewer@example.com" }
                    })
                    .to_string(),
                );
            }
            if method == "GET" && path.starts_with("/rest/v1/profiles") {
                if path.contains("pin_hash") {
                    // Simulate older server missing lock columns → verify automatic fallback!
                    return (400, json!({ "code": "PGRST204", "message": "column pin_hash missing" }).to_string());
                }
                return (
                    200,
                    json!([
                        { "id": "prof-1", "name": "Main", "avatar": "cat", "position": 0 }
                    ])
                    .to_string(),
                );
            }
            if method == "POST" && path.starts_with("/rest/v1/rpc/polar_every_episode") {
                return (404, json!({ "code": "PGRST202", "message": "missing" }).to_string());
            }
            if method == "POST" && path.starts_with("/rest/v1/library") {
                return (201, String::new());
            }
            if method == "POST" && path.starts_with("/rest/v1/progress") {
                return (201, String::new());
            }
            if method == "GET" && path.starts_with("/rest/v1/library") {
                return (
                    200,
                    json!([{
                        "meta_id": "tt0000105",
                        "kind": 1,
                        "added_at": 1700000000,
                        "updated_at": 1700000000123_u64,
                        "synced_at": "2026-12-01T12:00:00.000Z"
                    }])
                    .to_string(),
                );
            }
            if method == "GET" && path.starts_with("/rest/v1/progress") {
                return (
                    200,
                    json!([{
                        "meta_id": "tt0000105",
                        "kind": 1,
                        "entries": "\\x010d0102d209e41900",
                        "updated_at": 1762000000000_u64,
                        "synced_at": "2026-12-01T12:00:01.000Z"
                    }])
                    .to_string(),
                );
            }
            if method == "GET" && path.starts_with("/rest/v1/anime_links") {
                return (404, json!({ "code": "PGRST205", "message": "table missing" }).to_string());
            }
            if method == "POST" && path.starts_with("/rest/v1/profile_settings") {
                let parsed: Value = serde_json::from_str(body).unwrap();
                *pushed_settings_ref.lock().unwrap() = Some(parsed.clone());
                let at = parsed.get("updated_at").and_then(Value::as_u64).unwrap();
                return (200, json!([{ "updated_at": at }]).to_string());
            }
            if method == "GET" && path.starts_with("/rest/v1/profile_settings") {
                let stored = pushed_settings_ref.lock().unwrap().clone();
                return match stored {
                    Some(s) => (200, json!([s]).to_string()),
                    None => (200, "[]".into()),
                };
            }
            if method == "POST" && path == "/functions/v1/tv-sign-in" {
                let req: Value = serde_json::from_str(body).unwrap();
                return match req.get("action").and_then(Value::as_str) {
                    Some("look") => (200, json!({ "device": "Apple TV" }).to_string()),
                    Some("answer") => (200, json!({ "ok": true }).to_string()),
                    _ => (400, json!({ "error": "invalid_code" }).to_string()),
                };
            }
            (404, json!({ "message": format!("unhandled {method} {path}") }).to_string())
        }))
        .await;

        let cfg = SupabaseConfig::normalized(&base, "PUBLISHABLE_KEY").unwrap();
        let client = SupabaseClient::new(cfg, reqwest::Client::new());

        client.send_otp("viewer@example.com", None).await.unwrap();
        let session = client.verify_otp("viewer@example.com", "123 456").await.unwrap();
        assert_eq!(session.user.email, "viewer@example.com");
        assert_eq!(session.access_token, "ACCESS_TOKEN");

        let profiles = client.list_profiles(&session.access_token).await.unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].avatar, "pip"); // legacy "cat" normalized

        let pulled = client.pull_space(&session.access_token, "prof-1", None).await.unwrap();
        assert_eq!(pulled.library.len(), 1);
        assert_eq!(pulled.library[0].id, "tt0000105");
        assert_eq!(pulled.progress.len(), 1);
        assert_eq!(pulled.progress[0].video_id, "tt0000105:1:2");
        assert_eq!(pulled.progress[0].position, 1234.0);
        assert!(pulled.links.is_none()); // missing table gracefully ignored
        assert_eq!(pulled.cursor.as_deref(), Some("2026-12-01T12:00:01.000Z"));

        let mut doc_map = Map::new();
        doc_map.insert("settings".into(), json!({ "seekStep": 15 }));
        let stored_at = client.put_settings(&session.access_token, "prof-1", &doc_map, 9001).await.unwrap();
        assert_eq!(stored_at, Some(9001));
        let remote = client.get_settings(&session.access_token, "prof-1").await.unwrap().unwrap();
        assert_eq!(remote.updated_at, 9001);
        assert_eq!(remote.data.get("settings"), Some(&json!({ "seekStep": 15 })));

        let device = client.tv_look(&session.access_token, "hjkm-npqr").await.unwrap();
        assert_eq!(device, "Apple TV");
        client.tv_answer(&session.access_token, "hjkm-npqr", true).await.unwrap();
    }

    #[tokio::test]
    async fn update_profile_lock_patches_pin_and_viewing_limit() {
        let seen_body = Arc::new(Mutex::new(None::<Value>));
        let seen_ref = seen_body.clone();
        let base = spawn_mock_server(Arc::new(move |method, path, body| {
            if method == "PATCH" && path.starts_with("/rest/v1/profiles") {
                let parsed: Value = serde_json::from_str(body).unwrap();
                *seen_ref.lock().unwrap() = Some(parsed.clone());
                return (
                    200,
                    json!([{
                        "id": "prof-1",
                        "name": "Kids",
                        "avatar": "pip",
                        "position": 0,
                        "pin_hash": parsed.get("pin_hash").cloned().unwrap_or(Value::Null),
                        "viewing_limit": parsed.get("viewing_limit").cloned().unwrap_or(Value::Null),
                        "viewing_hide_unrated": parsed.get("viewing_hide_unrated").cloned().unwrap_or(Value::Bool(false))
                    }])
                    .to_string(),
                );
            }
            (404, "{}".into())
        }))
        .await;

        let cfg = SupabaseConfig::normalized(&base, "PUBLISHABLE_KEY").unwrap();
        let client = SupabaseClient::new(cfg, reqwest::Client::new());
        let hash = crate::secrets::hash_pin_with_params("1234", 1_000, b"0123456789abcdef").unwrap();

        let updated = client
            .update_profile_lock(
                "TOKEN",
                "prof-1",
                &ProfileLockPatch {
                    pin_hash: Some(Some(hash.clone())),
                    viewing_limit: Some(Some(12)),
                    hide_unrated: Some(true),
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.lock.as_ref().and_then(|l| l.pin_hash.as_deref()), Some(hash.as_str()));
        assert_eq!(updated.lock.as_ref().and_then(|l| l.viewing_limit), Some(12));
        assert_eq!(updated.lock.as_ref().map(|l| l.hide_unrated), Some(true));

        let cleared = client
            .update_profile_lock(
                "TOKEN",
                "prof-1",
                &ProfileLockPatch { pin_hash: Some(None), viewing_limit: Some(None), hide_unrated: Some(true) },
            )
            .await
            .unwrap();
        assert_eq!(cleared.lock.as_ref().and_then(|l| l.pin_hash.as_deref()), None);
        assert_eq!(cleared.lock.as_ref().and_then(|l| l.viewing_limit), None);
        assert_eq!(cleared.lock.as_ref().map(|l| l.hide_unrated), Some(false));
    }
}
