//! Pure Rust Supabase REST client covering Auth (OTP + magiclink + refresh), Edge Functions
//! (`tv-sign-in`), Profiles CRUD, compact `library`/`progress`/`anime_links`/`playlists` sync,
//! and `profile_settings` LWW storage (`src/lib/account/supabase.ts`, `docs/supabase-storage.md`).

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Duration as ChronoDuration};
use polar_library::{AnimeLink, Changes, Progress, SyncLibraryItem};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::Method;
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
const PREFER_UPSERT_MINIMAL: &str = "resolution=merge-duplicates,return=minimal";
const PREFER_REPRESENTATION: &str = "return=representation";

const ERR_EXPIRED: &str = "Your sign-in expired. Sign in again.";
const ERR_RATE_LIMIT: &str = "Too many attempts. Try again in a few minutes.";
const ERR_GENERIC: &str = "Something went wrong.";
const ERR_NETWORK: &str = "Can't reach the server. Check your connection.";
const ERR_EMPTY_RESPONSE: &str = "Server returned an empty response.";
const ERR_FRIEND_CODE_UNKNOWN: &str = "No one has that friend code. Check it with your friend.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupabaseConfig {
    pub url: String,
    pub publishable_key: String,
}

impl SupabaseConfig {
    pub fn normalized(url: &str, publishable_key: &str) -> Option<Self> {
        let (url, key) = (url.trim().trim_end_matches('/'), publishable_key.trim());
        if url.is_empty() || key.is_empty() {
            return None;
        }
        let parsed = reqwest::Url::parse(url).ok()?;
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return None;
        }
        let host = parsed.host_str()?;
        let valid_scheme = match parsed.scheme() {
            "https" => true,
            "http" => {
                let norm = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
                norm.eq_ignore_ascii_case("localhost")
                    || norm.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
                        std::net::IpAddr::V4(v4) => v4.is_loopback(),
                        std::net::IpAddr::V6(v6) => {
                            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
                        }
                    })
            }
            _ => false,
        };
        valid_scheme.then(|| Self { url: url.to_owned(), publishable_key: key.to_owned() })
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
#[serde(rename_all = "camelCase", default)]
pub struct ProfileLock {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewing_limit: Option<u8>,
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

    fn rest_url(&self, path: &str) -> String {
        format!("{}/rest/v1/{path}", self.config.url)
    }

    fn base_headers(&self, access_token: Option<&str>) -> Result<HeaderMap, AccountError> {
        let mut h = HeaderMap::with_capacity(4);
        let hdr = |val: &str, label: &str| {
            HeaderValue::from_str(val).map_err(|e| AccountError::Unknown(format!("invalid {label}: {e}")))
        };
        let apikey = match &self.apikey_header {
            Some(v) => v.clone(),
            None => hdr(&self.config.publishable_key, "publishable key")?,
        };
        h.insert("apikey", apikey);
        let auth = match access_token {
            Some(tok) => hdr(&format!("Bearer {tok}"), "auth header")?,
            None => match &self.anon_auth_header {
                Some(v) => v.clone(),
                None => hdr(&format!("Bearer {}", self.config.publishable_key), "auth header")?,
            },
        };
        h.insert(AUTHORIZATION, auth);
        h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(h)
    }

    async fn send_http<T: Serialize + ?Sized>(
        &self,
        method: Method,
        url: &str,
        headers: HeaderMap,
        body: Option<&T>,
    ) -> Result<reqwest::Response, AccountError> {
        let mut req = self.http.request(method, url).headers(headers);
        if let Some(b) = body {
            req = req.json(b);
        }
        req.send().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))
    }

    async fn send_json(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Result<(u16, Value), AccountError> {
        let url = format!("{}{path}", self.config.url);
        let resp = self.send_http(method, &url, self.base_headers(token)?, body).await?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))?;
        if is_ok(status) {
            if bytes.iter().all(u8::is_ascii_whitespace) {
                return if status == 204 {
                    Ok((status, Value::Null))
                } else {
                    Err(AccountError::Unknown(ERR_EMPTY_RESPONSE.into()))
                };
            }
            let payload = serde_json::from_slice(&bytes).map_err(|e| AccountError::Unknown(e.to_string()))?;
            return Ok((status, payload));
        }
        let payload = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Ok((status, payload))
    }

    // --- Auth (/auth/v1) -----------------------------------------------------

    /// Sends a 6-digit sign-in / sign-up code to `email` via Supabase Auth OTP.
    pub async fn send_otp(&self, email: &str, captcha_token: Option<&str>) -> Result<(), AccountError> {
        let mut body = json!({ "email": email.trim(), "create_user": true });
        if let Some(tok) = captcha_token.filter(|s| !s.is_empty()) {
            body["gotrue_meta_security"] = json!({ "captcha_token": tok });
        }
        let (status, payload) = self.send_json(Method::POST, "/auth/v1/otp", None, Some(&body)).await?;
        if is_ok(status) {
            Ok(())
        } else {
            Err(map_auth_error(status, &payload))
        }
    }

    /// Verifies a 6-digit email OTP code and returns the authenticated [`AuthSession`].
    pub async fn verify_otp(&self, email: &str, code: &str) -> Result<AuthSession, AccountError> {
        let clean: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        self.auth_session("/auth/v1/verify", &json!({ "email": email.trim(), "token": clean, "type": "email" })).await
    }

    /// Completes a TV / device-code sign-in using the one-time magic-link `token_hash`.
    pub async fn verify_magiclink(&self, token_hash: &str) -> Result<AuthSession, AccountError> {
        self.auth_session("/auth/v1/verify", &json!({ "token_hash": token_hash, "type": "magiclink" })).await
    }

    /// Exchanges a refresh token for a fresh [`AuthSession`].
    pub async fn refresh_session(&self, refresh_token: &str) -> Result<AuthSession, AccountError> {
        self.auth_session("/auth/v1/token?grant_type=refresh_token", &json!({ "refresh_token": refresh_token })).await
    }

    async fn auth_session(&self, path: &str, body: &Value) -> Result<AuthSession, AccountError> {
        let (status, payload) = self.send_json(Method::POST, path, None, Some(body)).await?;
        parse_session(status, &payload)
    }

    /// Fetches the latest user record from the server.
    pub async fn get_user(&self, access_token: &str) -> Result<AccountUser, AccountError> {
        let (status, payload) = self.send_json(Method::GET, "/auth/v1/user", Some(access_token), None).await?;
        if is_ok(status) {
            parse_user(&payload).ok_or_else(|| AccountError::Unauthorized(ERR_EXPIRED.into()))
        } else {
            Err(map_auth_error(status, &payload))
        }
    }

    /// Signs out this device's session locally on Supabase Auth (`scope=local`).
    pub async fn sign_out(&self, access_token: &str) -> Result<(), AccountError> {
        let (status, payload) =
            self.send_json(Method::POST, "/auth/v1/logout?scope=local", Some(access_token), None).await?;
        if is_ok(status) || status == 401 {
            Ok(())
        } else {
            Err(map_auth_error(status, &payload))
        }
    }

    // --- TV / Device Sign-In Edge Function (/functions/v1/tv-sign-in) --------

    async fn tv_function(&self, access_token: Option<&str>, body: Value) -> Result<Map<String, Value>, AccountError> {
        let (status, payload) =
            self.send_json(Method::POST, "/functions/v1/tv-sign-in", access_token, Some(&body)).await?;
        if is_ok(status) {
            Ok(payload.as_object().cloned().unwrap_or_default())
        } else {
            Err(map_tv_error(status, payload.get("error").and_then(Value::as_str)))
        }
    }

    pub async fn tv_start(&self, device_label: &str) -> Result<TvSignInRequest, AccountError> {
        let r = self.tv_function(None, json!({ "action": "start", "device": device_label })).await?;
        match (non_empty_str(&r, "code"), non_empty_str(&r, "poll"), r.get("expiresIn").and_then(Value::as_u64)) {
            (Some(code), Some(poll), Some(secs)) => Ok(TvSignInRequest {
                code: code.to_owned(),
                poll: poll.to_owned(),
                expires_at_ms: now_epoch_ms().saturating_add(secs.saturating_mul(1000)),
            }),
            _ => Err(AccountError::Unknown("The server's answer didn't make sense.".into())),
        }
    }

    pub async fn tv_claim(&self, poll: &str) -> Result<TvClaim, AccountError> {
        let r = self.tv_function(None, json!({ "action": "claim", "poll": poll })).await?;
        Ok(match r.get("state").and_then(Value::as_str).unwrap_or("expired") {
            "approved" => non_empty_str(&r, "tokenHash")
                .map_or(TvClaim::Expired, |h| TvClaim::Approved { token_hash: h.to_owned() }),
            "pending" => TvClaim::Pending,
            "denied" => TvClaim::Denied,
            _ => TvClaim::Expired,
        })
    }

    pub async fn tv_look(&self, access_token: &str, code: &str) -> Result<String, AccountError> {
        let r =
            self.tv_function(Some(access_token), json!({ "action": "look", "code": normalize_tv_code(code) })).await?;
        Ok(non_empty_str(&r, "device").unwrap_or("a device").to_owned())
    }

    pub async fn tv_answer(&self, access_token: &str, code: &str, approve: bool) -> Result<(), AccountError> {
        self.tv_function(
            Some(access_token),
            json!({ "action": "answer", "code": normalize_tv_code(code), "approve": approve }),
        )
        .await?;
        Ok(())
    }

    // --- Profiles (/rest/v1/profiles) ----------------------------------------

    async fn pg_profiles(
        &self,
        method: Method,
        access_token: &str,
        query_extra: &str,
        body: Option<&Value>,
        prefer: &str,
    ) -> Result<Value, AccountError> {
        for cols in [PROFILE_LOCK_COLUMNS, PROFILE_COLUMNS] {
            let url = self.rest_url(&format!("profiles?select={}{query_extra}", urlencoding::encode(cols)));
            match self.pg_request(method.clone(), access_token, &url, body, prefer).await {
                Err(AccountError::NotSetUp(_)) if cols == PROFILE_LOCK_COLUMNS => continue,
                res => return res,
            }
        }
        unreachable!()
    }

    pub async fn list_profiles(&self, access_token: &str) -> Result<Vec<Profile>, AccountError> {
        let rows = self.pg_profiles(Method::GET, access_token, "&order=position.asc,created_at.asc", None, "").await?;
        Ok(rows.as_array().map(|arr| arr.iter().filter_map(parse_profile).collect()).unwrap_or_default())
    }

    pub async fn create_profile(
        &self,
        access_token: &str,
        name: &str,
        avatar: &str,
        position: i32,
    ) -> Result<Profile, AccountError> {
        let body = json!({ "name": name.trim(), "avatar": normalize_avatar(avatar), "position": position });
        let res = self.pg_profiles(Method::POST, access_token, "", Some(&body), PREFER_REPRESENTATION).await?;
        first_profile(&res, "Server did not return the created profile.")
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
        let extra = format!("&id=eq.{}", urlencoding::encode(profile_id));
        let res = self
            .pg_profiles(Method::PATCH, access_token, &extra, Some(&Value::Object(patch)), PREFER_REPRESENTATION)
            .await?;
        first_profile(&res, "Profile not found.")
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
        if let Some(pin) = &patch.pin_hash {
            body.insert(
                "pin_hash".into(),
                pin.as_deref().filter(|s| !s.is_empty()).map_or(Value::Null, |h| Value::String(h.into())),
            );
        }
        let mut cleared_limit = false;
        if let Some(limit) = patch.viewing_limit {
            match limit {
                Some(age) if (1..=21).contains(&age) => {
                    body.insert("viewing_limit".into(), Value::Number(age.into()));
                }
                Some(_) => return Err(AccountError::Unknown("Viewing limit must be between 1 and 21.".into())),
                None => {
                    body.insert("viewing_limit".into(), Value::Null);
                    cleared_limit = true;
                }
            }
        }
        if patch.hide_unrated.is_some() || cleared_limit {
            body.insert(
                "viewing_hide_unrated".into(),
                Value::Bool(!cleared_limit && patch.hide_unrated.unwrap_or(false)),
            );
        }
        let url = self.rest_url(&format!(
            "profiles?id=eq.{}&select={}",
            urlencoding::encode(profile_id),
            urlencoding::encode(PROFILE_LOCK_COLUMNS)
        ));
        let res = self
            .pg_request(Method::PATCH, access_token, &url, Some(&Value::Object(body)), PREFER_REPRESENTATION)
            .await?;
        first_profile(&res, "Profile not found.")
    }

    pub async fn delete_profile(&self, access_token: &str, profile_id: &str) -> Result<(), AccountError> {
        let url = self.rest_url(&format!("profiles?id=eq.{}", urlencoding::encode(profile_id)));
        self.pg_request(Method::DELETE, access_token, &url, None, "").await?;
        Ok(())
    }

    // --- Space Sync (library, progress, anime_links) -------------------------

    pub async fn server_keeps_every_episode(&self, access_token: &str) -> bool {
        if let Some((cached, at)) = self.every_episode_cache.lock().ok().and_then(|g| *g) {
            if at.elapsed() < EVERY_EPISODE_TTL {
                return cached;
            }
        }
        let next = match self.rpc(access_token, "polar_every_episode", &json!({})).await {
            Ok(Value::Bool(b)) => Some(b),
            Ok(_) | Err(AccountError::NotSetUp(_)) => Some(false),
            Err(_) => None,
        };
        if let Some(v) = next {
            if let Ok(mut guard) = self.every_episode_cache.lock() {
                *guard = Some((v, Instant::now()));
            }
            return v;
        }
        self.every_episode_cache.lock().ok().and_then(|g| g.map(|(v, _)| v)).unwrap_or(false)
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
        let (lib_rows, prog_rows) = (lib_res?, prog_res?);
        let link_rows = match links_res {
            Ok(rows) => Some(rows),
            Err(AccountError::NotSetUp(_)) => None,
            Err(e) => return Err(e),
        };
        let cursor = max_synced_at(
            cursor,
            lib_rows
                .iter()
                .filter_map(|r| r.synced_at.as_deref())
                .chain(prog_rows.iter().filter_map(|r| r.synced_at.as_deref()))
                .chain(link_rows.iter().flatten().filter_map(|r| r.synced_at.as_deref())),
        );
        let library = lib_rows.into_iter().filter_map(convert_library_pull_row).collect();
        let progress = prog_rows.into_iter().filter_map(convert_progress_pull_row).flatten().collect();
        let links = link_rows.map(|rows| rows.into_iter().filter_map(convert_link_pull_row).collect());
        Ok(PulledSpace { library, progress, links, cursor })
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
        let mut record_limit = |kind: &'static str, err: Option<String>| {
            if let Some(err) = err {
                out.limit_kinds.push(kind);
                out.limit_error.get_or_insert(err);
            }
        };
        record_limit("library", lib_res?);
        let (prog_limit, unsent) = prog_res?;
        out.unsent_progress_metas = unsent;
        record_limit("progress", prog_limit);
        let (links_supported, links_limit) = links_res?;
        out.links_supported = links_supported;
        record_limit("links", links_limit);
        Ok(out)
    }

    async fn pg_upsert_minimal<T: Serialize>(
        &self,
        token: &str,
        table: &str,
        on_conflict: &str,
        rows: &[T],
    ) -> Result<(), AccountError> {
        let url = self.rest_url(&format!("{table}?on_conflict={}", urlencoding::encode(on_conflict)));
        let mut headers = self.base_headers(Some(token))?;
        headers.insert("Prefer", HeaderValue::from_static(PREFER_UPSERT_MINIMAL));
        let resp = self.send_http(Method::POST, &url, headers, Some(rows)).await?;
        parse_pg_minimal_response(resp).await
    }

    async fn upsert_chunked<T: Serialize>(
        &self,
        token: &str,
        table: &str,
        on_conflict: &str,
        rows: &[T],
    ) -> Result<Option<String>, AccountError> {
        if rows.is_empty() {
            return Ok(None);
        }
        for chunk in rows.chunks(500) {
            match self.pg_upsert_minimal(token, table, on_conflict, chunk).await {
                Ok(()) => {}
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
        let url = self.rest_url(&format!(
            "profile_settings?profile_id=eq.{}&select=data,updated_at&limit=1",
            urlencoding::encode(profile_id)
        ));
        let value = self.pg_request(Method::GET, access_token, &url, None, "").await?;
        let Some(row) = value.as_array().and_then(|arr| arr.first()) else { return Ok(None) };
        let Some(data) = row.get("data").and_then(Value::as_object).cloned() else { return Ok(None) };
        Ok(Some(RemoteSettings { data, updated_at: row.get("updated_at").and_then(Value::as_u64).unwrap_or(0) }))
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
        let url = self.rest_url("profile_settings?on_conflict=profile_id&select=updated_at");
        let body = json!({ "profile_id": profile_id, "data": data, "updated_at": updated_at });
        let mut headers = self.base_headers(Some(access_token))?;
        headers.insert("Prefer", HeaderValue::from_static("resolution=merge-duplicates,return=representation"));
        let resp = self.send_http(Method::POST, &url, headers, Some(&body)).await?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))?;
        if is_ok(status) {
            if bytes.iter().all(u8::is_ascii_whitespace) {
                // PostgREST can answer 200/201/204 with an empty body when an LWW BEFORE UPDATE
                // trigger returns NULL or when minimal representation is applied; treat as no-row
                // so the caller's LWW merge loop pulls the authoritative remote row cleanly.
                return Ok(None);
            }
            let value: Value = serde_json::from_slice(&bytes).map_err(|e| AccountError::Unknown(e.to_string()))?;
            return Ok(value
                .as_array()
                .and_then(|arr| arr.first())
                .map(|row| row.get("updated_at").and_then(Value::as_u64).unwrap_or(updated_at)));
        }
        let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Err(map_pg_error(status, &payload))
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
        let cursor = max_synced_at(cursor, rows.iter().filter_map(|r| r.synced_at.as_deref()));
        let playlists = rows.into_iter().filter_map(convert_playlist_pull_row).collect();
        Ok(PulledPlaylists { playlists, cursor })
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
        for chunk in rows.chunks(200) {
            self.pg_upsert_minimal(access_token, "playlists", "profile_id,id", chunk).await?;
        }
        Ok(())
    }

    // --- Friends (/rest/v1/rpc/friend_*) -------------------------------------

    pub async fn rpc(&self, access_token: &str, name: &str, args: &Value) -> Result<Value, AccountError> {
        let url = self.rest_url(&format!("rpc/{}", urlencoding::encode(name)));
        self.pg_request(Method::POST, access_token, &url, Some(args), "").await
    }

    async fn rpc_unit(&self, token: &str, name: &str, args: Value) -> Result<(), AccountError> {
        let url = self.rest_url(&format!("rpc/{}", urlencoding::encode(name)));
        let headers = self.base_headers(Some(token))?;
        let resp = self.send_http(Method::POST, &url, headers, Some(&args)).await?;
        parse_pg_minimal_response(resp).await
    }

    async fn rpc_peer(&self, token: &str, name: &str, profile_id: &str, other_id: &str) -> Result<(), AccountError> {
        self.rpc_unit(token, name, json!({ "p": profile_id, "other": other_id })).await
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
        self.rpc_unit(access_token, "friend_on", json!({ "p": profile_id })).await?;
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
            Ok(_) | Err(AccountError::NotSetUp(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn friend_off(&self, access_token: &str, profile_id: &str) -> Result<(), AccountError> {
        self.rpc_unit(access_token, "friend_off", json!({ "p": profile_id })).await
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
        let args = json!({ "p": profile_id, "show_online": online, "show_watching": watching, "joinable": joinable });
        self.rpc_unit(access_token, "friend_privacy", args).await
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
            "unknown" => Err(AccountError::Unknown(ERR_FRIEND_CODE_UNKNOWN.into())),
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
        self.rpc_unit(access_token, "friend_respond", json!({ "p": profile_id, "other": other_id, "accept": accept }))
            .await
    }

    pub async fn friend_remove(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
    ) -> Result<(), AccountError> {
        self.rpc_peer(access_token, "friend_remove", profile_id, other_id).await
    }

    pub async fn friend_block(&self, access_token: &str, profile_id: &str, other_id: &str) -> Result<(), AccountError> {
        self.rpc_peer(access_token, "friend_block", profile_id, other_id).await
    }

    pub async fn friend_unblock(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
    ) -> Result<(), AccountError> {
        self.rpc_peer(access_token, "friend_unblock", profile_id, other_id).await
    }

    pub async fn friend_invite(
        &self,
        access_token: &str,
        profile_id: &str,
        other_id: &str,
        party_code: &str,
    ) -> Result<(), AccountError> {
        self.rpc_unit(access_token, "friend_invite", json!({ "p": profile_id, "other": other_id, "party": party_code }))
            .await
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
        let mut url = self.rest_url(&format!(
            "{table}?select={}&profile_id=eq.{}&order=synced_at.asc,{}.asc",
            urlencoding::encode(columns),
            urlencoding::encode(profile_id),
            urlencoding::encode(key),
        ));
        if let Some(s) = since {
            url.push_str("&synced_at=gt.");
            url.push_str(&urlencoding::encode(s));
        }
        let (mut out, mut from) = (Vec::new(), 0usize);
        loop {
            let page_url = format!("{url}&offset={from}&limit={PAGE_SIZE}");
            let page: Vec<T> = self.pg_get_typed(access_token, &page_url, from > 0).await?;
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
        allow_range_eof: bool,
    ) -> Result<T, AccountError> {
        let headers = self.base_headers(Some(access_token))?;
        let resp = self.send_http(Method::GET, url, headers, None::<&Value>).await?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))?;
        if is_ok(status) {
            return parse_pg_ok_bytes(status, &bytes);
        }
        let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if allow_range_eof && (status == 416 || payload.get("code").and_then(Value::as_str) == Some("PGRST103")) {
            return Ok(T::default());
        }
        Err(map_pg_error(status, &payload))
    }

    async fn pg_request(
        &self,
        method: Method,
        access_token: &str,
        url: &str,
        body: Option<&Value>,
        prefer: &str,
    ) -> Result<Value, AccountError> {
        let mut headers = self.base_headers(Some(access_token))?;
        if !prefer.is_empty() {
            headers.insert("Prefer", HeaderValue::from_str(prefer).map_err(|e| AccountError::Unknown(e.to_string()))?);
        }
        let resp = self.send_http(method, url, headers, body).await?;
        parse_pg_response_typed(resp).await
    }
}

// --- Parsing & Error Mapping -------------------------------------------------

fn is_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

fn first_profile(res: &Value, missing: &str) -> Result<Profile, AccountError> {
    res.as_array()
        .and_then(|arr| arr.first())
        .and_then(parse_profile)
        .ok_or_else(|| AccountError::Unknown(missing.into()))
}

fn max_synced_at<'a>(cursor: Option<&str>, times: impl Iterator<Item = &'a str>) -> Option<String> {
    times.fold(cursor.map(str::to_owned), |best, at| {
        if best.as_deref().is_none_or(|cur| at > cur) {
            Some(at.to_owned())
        } else {
            best
        }
    })
}

fn cursor_with_overlap(cursor: &str) -> Option<String> {
    let dt = DateTime::parse_from_rfc3339(cursor).ok()? - ChronoDuration::milliseconds(PULL_OVERLAP_MS);
    Some(dt.to_utc().to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn now_epoch_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn now_epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn non_empty_str<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn str_or_empty(obj: &Map<String, Value>, key: &str) -> String {
    obj.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn bool_or(obj: &Map<String, Value>, key: &str, default: bool) -> bool {
    obj.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn parse_friend_settings(v: &Value) -> Option<FriendSettings> {
    let obj = v.as_object()?;
    let code = obj.get("code")?.as_str()?.trim();
    (!code.is_empty()).then(|| FriendSettings {
        code: code.to_owned(),
        online: bool_or(obj, "show_online", true),
        watching: bool_or(obj, "show_watching", true),
        join: bool_or(obj, "joinable", true),
    })
}

fn parse_friend_entry(v: &Value) -> Option<FriendEntry> {
    let obj = v.as_object()?;
    let id = obj.get("id")?.as_str()?.trim();
    let state = match obj.get("state")?.as_str()? {
        "pending" => FriendRelationState::Pending,
        "accepted" => FriendRelationState::Accepted,
        "blocked" => FriendRelationState::Blocked,
        _ => return None,
    };
    (!id.is_empty()).then(|| FriendEntry {
        id: id.to_owned(),
        name: str_or_empty(obj, "name"),
        avatar: normalize_avatar(&str_or_empty(obj, "avatar")).to_owned(),
        state,
        incoming: bool_or(obj, "incoming", false),
    })
}

fn parse_user(v: &Value) -> Option<AccountUser> {
    let obj = v.as_object()?;
    Some(AccountUser {
        id: non_empty_str(obj, "id")?.to_owned(),
        email: str_or_empty(obj, "email"),
        new_email: non_empty_str(obj, "new_email").map(str::to_owned),
    })
}

fn parse_session(status: u16, payload: &Value) -> Result<AuthSession, AccountError> {
    if !is_ok(status) {
        return Err(map_auth_error(status, payload));
    }
    let bad = || AccountError::InvalidCode("That code is wrong or has expired.".into());
    let obj = payload.get("session").and_then(Value::as_object).or_else(|| payload.as_object()).ok_or_else(bad)?;
    let expires_at = obj
        .get("expires_at")
        .and_then(Value::as_u64)
        .or_else(|| obj.get("expires_in").and_then(Value::as_u64).map(|s| now_epoch_secs().saturating_add(s)))
        .unwrap_or_else(|| now_epoch_secs().saturating_add(3600));
    Ok(AuthSession {
        access_token: non_empty_str(obj, "access_token").ok_or_else(bad)?.to_owned(),
        refresh_token: non_empty_str(obj, "refresh_token").ok_or_else(bad)?.to_owned(),
        expires_at,
        user: obj.get("user").or_else(|| payload.get("user")).and_then(parse_user).ok_or_else(bad)?,
    })
}

fn parse_pg_ok_bytes<T: serde::de::DeserializeOwned + Default>(status: u16, bytes: &[u8]) -> Result<T, AccountError> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return if matches!(status, 201 | 204) {
            Ok(T::default())
        } else {
            Err(AccountError::Unknown(ERR_EMPTY_RESPONSE.into()))
        };
    }
    serde_json::from_slice(bytes).map_err(|e| AccountError::Unknown(e.to_string()))
}

async fn parse_pg_minimal_response(resp: reqwest::Response) -> Result<(), AccountError> {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))?;
    if is_ok(status) {
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(());
        }
        let _: Value = serde_json::from_slice(&bytes).map_err(|e| AccountError::Unknown(e.to_string()))?;
        return Ok(());
    }
    let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Err(map_pg_error(status, &payload))
}

async fn parse_pg_response_typed<T: serde::de::DeserializeOwned + Default>(
    resp: reqwest::Response,
) -> Result<T, AccountError> {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(|_| AccountError::Network(ERR_NETWORK.into()))?;
    if is_ok(status) {
        return parse_pg_ok_bytes(status, &bytes);
    }
    let payload: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Err(map_pg_error(status, &payload))
}

fn parse_profile(v: &Value) -> Option<Profile> {
    let obj = v.as_object()?;
    let id = non_empty_str(obj, "id")?.to_owned();
    let lock = (obj.contains_key("pin_hash") && obj.contains_key("viewing_limit")).then(|| {
        let viewing_limit =
            obj.get("viewing_limit").and_then(Value::as_u64).filter(|&n| (1..=21).contains(&n)).map(|n| n as u8);
        ProfileLock {
            pin_hash: non_empty_str(obj, "pin_hash").map(str::to_owned),
            viewing_limit,
            hide_unrated: viewing_limit.is_some() && bool_or(obj, "viewing_hide_unrated", false),
        }
    });
    Some(Profile {
        id,
        name: str_or_empty(obj, "name"),
        avatar: normalize_avatar(&str_or_empty(obj, "avatar")).to_owned(),
        position: obj.get("position").and_then(Value::as_i64).unwrap_or(0) as i32,
        lock,
    })
}

fn map_auth_error(status: u16, payload: &Value) -> AccountError {
    let code = payload.get("error_code").or_else(|| payload.get("code")).and_then(Value::as_str).unwrap_or("");
    let error = payload.get("error").and_then(Value::as_str).unwrap_or("");
    let msg = payload
        .get("msg")
        .or_else(|| payload.get("error_description"))
        .or_else(|| payload.get("message"))
        .and_then(Value::as_str)
        .unwrap_or(ERR_GENERIC);
    match code {
        "email_exists" => AccountError::EmailTaken("That email address is already used by another account.".into()),
        "email_address_invalid" | "validation_failed" => {
            AccountError::InvalidEmail("Enter a valid email address.".into())
        }
        "otp_expired" | "invalid_credentials" => AccountError::InvalidCode("That code is wrong or has expired.".into()),
        "captcha_failed" => AccountError::CaptchaNeeded("Confirm you're a person to get a code.".into()),
        "over_email_send_rate_limit" | "over_request_rate_limit" => AccountError::RateLimited(ERR_RATE_LIMIT.into()),
        "otp_disabled" | "signup_disabled" => AccountError::Unknown(
            "This server isn't taking sign-ins from this email. Ask whoever runs it to invite you.".into(),
        ),
        "refresh_token_not_found"
        | "refresh_token_already_used"
        | "session_not_found"
        | "session_expired"
        | "bad_jwt" => AccountError::Unauthorized(ERR_EXPIRED.into()),
        _ if error == "invalid_grant" || status == 401 => AccountError::Unauthorized(ERR_EXPIRED.into()),
        _ if status == 429 => AccountError::RateLimited(ERR_RATE_LIMIT.into()),
        _ => AccountError::Unknown(msg.to_owned()),
    }
}

fn map_tv_error(status: u16, code: Option<&str>) -> AccountError {
    match code {
        Some("invalid_code") => {
            AccountError::InvalidCode("That code is wrong or has expired. Check the code on the TV.".into())
        }
        Some("rate_limited") => AccountError::RateLimited(ERR_RATE_LIMIT.into()),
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
    let msg = payload.get("message").and_then(Value::as_str).unwrap_or(ERR_GENERIC);
    if status == 401 || code == "PGRST301" {
        return AccountError::Unauthorized(ERR_EXPIRED.into());
    }
    if code == "P0001" {
        return match msg {
            "profile_limit" => AccountError::ProfileLimit("An account can have up to 5 profiles.".into()),
            "library_limit" => AccountError::LibraryLimit(
                "The account's library is full: up to 5,000 titles a profile and 10,000 an account.".into(),
            ),
            "progress_limit" => AccountError::ProgressLimit(
                "The account's watch history is full: up to 5,000 titles a profile and 10,000 an account.".into(),
            ),
            "anime_links_limit" => {
                AccountError::AnimeLinksLimit("The account's anime choices are full: up to 5,000 a profile.".into())
            }
            "playlist_limit" => AccountError::PlaylistLimit(
                "A profile can have up to 100 playlists, and keeps up to 1,000 with the ones removed lately.".into(),
            ),
            "friend_self" => AccountError::Unknown("That's your own friend code.".into()),
            "friend_limit" => AccountError::Unknown(
                "Friend lists are full at 50 friends (100 with requests and blocks), yours or theirs.".into(),
            ),
            "friend_requests_limit" => AccountError::Unknown(
                "You have 20 requests waiting for an answer. Withdraw one to send another.".into(),
            ),
            "friend_tries_limit" => {
                AccountError::RateLimited("Too many friend codes nobody has were tried. Try again in an hour.".into())
            }
            "friend_invite_limit" => {
                AccountError::RateLimited("That's a lot of invites at once. Try again in a few minutes.".into())
            }
            "friends_off" => AccountError::Unknown("Friends is off for this profile.".into()),
            "friend_code_unknown" => AccountError::Unknown(ERR_FRIEND_CODE_UNKNOWN.into()),
            "not_friends" => AccountError::Unknown("You aren't friends with that profile.".into()),
            "bad_party_code" => AccountError::Unknown("That watch party code isn't valid.".into()),
            _ => AccountError::Unknown(msg.to_owned()),
        };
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
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = handler.clone();
                tokio::spawn(async move {
                    let (mut buf, mut tmp, mut header_end, mut content_len) = (Vec::new(), [0u8; 4096], None, 0usize);
                    while let Ok(n) = stream.read(&mut tmp).await {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                content_len = String::from_utf8_lossy(&buf[..pos])
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                        }
                        if header_end.is_some_and(|end| buf.len() >= end + content_len) {
                            break;
                        }
                    }
                    let Some(end) = header_end else { return };
                    let head = String::from_utf8_lossy(&buf[..end]);
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let (status, resp_body) = handler(
                        parts.next().unwrap_or("GET"),
                        parts.next().unwrap_or("/"),
                        &String::from_utf8_lossy(&buf[end..]),
                    );
                    let resp = format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}", resp_body.len());
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn test_client(base: &str) -> SupabaseClient {
        SupabaseClient::new(SupabaseConfig::normalized(base, "PUBLISHABLE_KEY").unwrap(), reqwest::Client::new())
    }

    #[tokio::test]
    async fn full_auth_profiles_sync_and_tv_sign_in_roundtrip() {
        let pushed_ref: Arc<Mutex<Option<Value>>> = Arc::new(Mutex::new(None));
        let store = pushed_ref.clone();
        let base = spawn_mock_server(Arc::new(move |method, path, body| match (method, path) {
            ("POST", "/auth/v1/otp") => (200, "{}".into()),
            ("POST", "/auth/v1/verify") => (200, json!({ "access_token": "ACCESS_TOKEN", "refresh_token": "REFRESH_TOKEN", "expires_in": 3600, "user": { "id": "user-1", "email": "viewer@example.com" } }).to_string()),
            ("GET", p) if p.starts_with("/rest/v1/profiles") && p.contains("pin_hash") => (400, json!({ "code": "PGRST204", "message": "column pin_hash missing" }).to_string()),
            ("GET", p) if p.starts_with("/rest/v1/profiles") => (200, json!([{ "id": "prof-1", "name": "Main", "avatar": "cat", "position": 0 }]).to_string()),
            ("POST", p) if p.starts_with("/rest/v1/rpc/polar_every_episode") => (404, json!({ "code": "PGRST202", "message": "missing" }).to_string()),
            ("POST", p) if p.starts_with("/rest/v1/library") || p.starts_with("/rest/v1/progress") => (201, String::new()),
            ("GET", p) if p.starts_with("/rest/v1/library") => (200, json!([{ "meta_id": "tt0000105", "kind": 1, "added_at": 1700000000, "updated_at": 1700000000123_u64, "synced_at": "2026-12-01T12:00:00.000Z" }]).to_string()),
            ("GET", p) if p.starts_with("/rest/v1/progress") => (200, json!([{ "meta_id": "tt0000105", "kind": 1, "entries": "\\x010d0102d209e41900", "updated_at": 1762000000000_u64, "synced_at": "2026-12-01T12:00:01.000Z" }]).to_string()),
            ("GET", p) if p.starts_with("/rest/v1/anime_links") => (404, json!({ "code": "PGRST205", "message": "table missing" }).to_string()),
            ("POST", p) if p.starts_with("/rest/v1/profile_settings") => {
                let parsed: Value = serde_json::from_str(body).unwrap();
                *store.lock().unwrap() = Some(parsed.clone());
                (200, json!([{ "updated_at": parsed["updated_at"] }]).to_string())
            }
            ("GET", p) if p.starts_with("/rest/v1/profile_settings") => {
                (200, store.lock().unwrap().clone().map_or_else(|| "[]".into(), |s| json!([s]).to_string()))
            }
            ("POST", "/functions/v1/tv-sign-in") => match serde_json::from_str::<Value>(body).unwrap()["action"].as_str() {
                Some("look") => (200, json!({ "device": "Apple TV" }).to_string()),
                Some("answer") => (200, json!({ "ok": true }).to_string()),
                _ => (400, json!({ "error": "invalid_code" }).to_string()),
            },
            _ => (404, json!({ "message": format!("unhandled {method} {path}") }).to_string()),
        }))
        .await;

        let client = test_client(&base);
        client.send_otp("viewer@example.com", None).await.unwrap();
        let session = client.verify_otp("viewer@example.com", "123 456").await.unwrap();
        assert_eq!(
            (session.user.email.as_str(), session.access_token.as_str()),
            ("viewer@example.com", "ACCESS_TOKEN")
        );

        let profiles = client.list_profiles(&session.access_token).await.unwrap();
        assert_eq!((profiles.len(), profiles[0].avatar.as_str()), (1, "pip"));

        let pulled = client.pull_space(&session.access_token, "prof-1", None).await.unwrap();
        assert_eq!((pulled.library.len(), pulled.library[0].id.as_str()), (1, "tt0000105"));
        assert_eq!(
            (pulled.progress.len(), pulled.progress[0].video_id.as_str(), pulled.progress[0].position),
            (1, "tt0000105:1:2", 1234.0)
        );
        assert_eq!((pulled.links, pulled.cursor.as_deref()), (None, Some("2026-12-01T12:00:01.000Z")));

        let doc_map = Map::from_iter([("settings".into(), json!({ "seekStep": 15 }))]);
        assert_eq!(client.put_settings(&session.access_token, "prof-1", &doc_map, 9001).await.unwrap(), Some(9001));
        let remote = client.get_settings(&session.access_token, "prof-1").await.unwrap().unwrap();
        assert_eq!((remote.updated_at, remote.data.get("settings")), (9001, Some(&json!({ "seekStep": 15 }))));

        assert_eq!(client.tv_look(&session.access_token, "hjkm-npqr").await.unwrap(), "Apple TV");
        client.tv_answer(&session.access_token, "hjkm-npqr", true).await.unwrap();
    }

    #[tokio::test]
    async fn update_profile_lock_patches_pin_and_viewing_limit() {
        let base = spawn_mock_server(Arc::new(|method, path, body| {
            if method == "PATCH" && path.starts_with("/rest/v1/profiles") {
                let p: Value = serde_json::from_str(body).unwrap();
                return (200, json!([{ "id": "prof-1", "name": "Kids", "avatar": "pip", "position": 0, "pin_hash": p.get("pin_hash").cloned().unwrap_or(Value::Null), "viewing_limit": p.get("viewing_limit").cloned().unwrap_or(Value::Null), "viewing_hide_unrated": p.get("viewing_hide_unrated").cloned().unwrap_or(Value::Bool(false)) }]).to_string());
            }
            (404, "{}".into())
        }))
        .await;

        let client = test_client(&base);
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
        assert_eq!(
            updated.lock,
            Some(ProfileLock { pin_hash: Some(hash), viewing_limit: Some(12), hide_unrated: true })
        );

        let cleared = client
            .update_profile_lock(
                "TOKEN",
                "prof-1",
                &ProfileLockPatch { pin_hash: Some(None), viewing_limit: Some(None), hide_unrated: Some(true) },
            )
            .await
            .unwrap();
        assert_eq!(cleared.lock, Some(ProfileLock { pin_hash: None, viewing_limit: None, hide_unrated: false }));
    }

    type RawHandler = Arc<dyn Fn(&str, &str, &str) -> Vec<u8> + Send + Sync>;

    async fn spawn_raw_server(handler: RawHandler) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = handler.clone();
                tokio::spawn(async move {
                    let (mut buf, mut tmp, mut header_end, mut content_len) = (Vec::new(), [0u8; 4096], None, 0usize);
                    while let Ok(n) = stream.read(&mut tmp).await {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                content_len = String::from_utf8_lossy(&buf[..pos])
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
                                    })
                                    .unwrap_or(0);
                            }
                        }
                        if header_end.is_some_and(|end| buf.len() >= end + content_len) {
                            break;
                        }
                    }
                    let Some(end) = header_end else { return };
                    let head = String::from_utf8_lossy(&buf[..end]);
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let raw = handler(parts.next().unwrap_or("GET"), parts.next().unwrap_or("/"), &head);
                    let _ = stream.write_all(&raw).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn mid_stream_body_read_errors_and_empty_200_are_not_swallowed() {
        let truncated_base = spawn_raw_server(Arc::new(|_, _, _| {
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 500\r\nConnection: close\r\n\r\n[{\"meta_id\":"
                .to_vec()
        }))
        .await;
        let truncated_client = test_client(&truncated_base);
        assert!(matches!(truncated_client.list_profiles("TOKEN").await, Err(AccountError::Network(_))));
        assert!(matches!(
            truncated_client.pull_playlists("TOKEN", "prof-1", None).await,
            Err(AccountError::Network(_))
        ));
        assert!(matches!(truncated_client.send_otp("viewer@example.com", None).await, Err(AccountError::Network(_))));

        let base = spawn_mock_server(Arc::new(|method, path, _| match (method, path) {
            ("GET", p) if p.starts_with("/rest/v1/profiles") => (200, String::new()),
            ("POST", "/auth/v1/otp") => (200, String::new()),
            ("GET", "/auth/v1/user") => (200, "{truncated".into()),
            ("POST", p) if p.starts_with("/auth/v1/logout") => (204, String::new()),
            ("POST", p) if p.starts_with("/rest/v1/playlists") => (201, String::new()),
            ("POST", p) if p.starts_with("/rest/v1/library") => (200, String::new()),
            ("POST", p) if p.starts_with("/rest/v1/profile_settings") => (200, String::new()),
            ("POST", "/auth/v1/verify") => (502, "<html>Bad Gateway</html>".into()),
            _ => (404, "{}".into()),
        }))
        .await;
        let client = test_client(&base);
        assert!(matches!(client.list_profiles("TOKEN").await, Err(AccountError::Unknown(_))));
        assert!(matches!(client.send_otp("viewer@example.com", None).await, Err(AccountError::Unknown(_))));
        assert!(matches!(client.get_user("TOKEN").await, Err(AccountError::Unknown(_))));
        client.sign_out("TOKEN").await.unwrap();
        let playlist = RemotePlaylist {
            id: "pl-1".into(),
            name: "Favorites".into(),
            items: vec![1, 0],
            updated_at: 1000,
            deleted: false,
        };
        client.push_playlists("TOKEN", "prof-1", &[playlist]).await.unwrap();
        // PostgREST returns 200 OK with empty body for return=minimal upserts that update existing
        // rows and for LWW-skipped profile_settings writes; neither should fail with empty response.
        client
            .push_space(
                "TOKEN",
                "prof-1",
                &Changes {
                    library: vec![SyncLibraryItem {
                        id: "tt0133093".into(),
                        ty: "movie".into(),
                        name: "The Matrix".into(),
                        poster: None,
                        added_at: 1000,
                        deleted: false,
                        updated_at: 1000,
                    }],
                    ..Changes::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(client.put_settings("TOKEN", "prof-1", &Map::new(), 1000).await.unwrap(), None);
        assert_eq!(
            client.verify_otp("viewer@example.com", "123456").await,
            Err(AccountError::Unknown(ERR_GENERIC.into()))
        );
    }

    #[tokio::test]
    async fn pull_all_typed_uses_offset_limit_query_params_and_handles_exact_page_multiples() {
        let make_page = |count: usize| -> String {
            let rows: Vec<Value> = (0..count)
                .map(|i| {
                    json!({
                        "id": format!("pl-{i}"),
                        "name": "P",
                        "items": "\\x0100",
                        "deleted": false,
                        "updated_at": 1000_u64,
                        "synced_at": "2026-12-01T12:00:00.000Z"
                    })
                })
                .collect();
            Value::Array(rows).to_string()
        };

        let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_ref = seen.clone();
        let first_page_body = Arc::new(make_page(PAGE_SIZE));
        let first_page_ref = first_page_body.clone();
        let base = spawn_raw_server(Arc::new(move |_, path, head| {
            let lower = head.to_ascii_lowercase();
            let has_range = lower.contains("\nrange:") || lower.contains("\nrange-unit:");
            seen_ref.lock().unwrap().push((path.to_owned(), has_range));
            let (status, body) = if path.contains("offset=0&limit=1000") {
                (200, first_page_ref.as_str())
            } else {
                (200, "[]")
            };
            format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .into_bytes()
        }))
        .await;

        let pulled = test_client(&base).pull_playlists("TOKEN", "prof-1", None).await.unwrap();
        assert_eq!(pulled.playlists.len(), PAGE_SIZE);
        {
            let reqs = seen.lock().unwrap();
            assert_eq!(reqs.len(), 2);
            assert!(reqs[0].0.contains("offset=0&limit=1000") && !reqs[0].1);
            assert!(reqs[1].0.contains("offset=1000&limit=1000") && !reqs[1].1);
        }

        // Defensively treat HTTP 416 / PGRST103 on continuation pages (from > 0) as empty terminal page.
        let first_page_ref = first_page_body.clone();
        let base_416 = spawn_mock_server(Arc::new(move |_, path, _| {
            if path.contains("offset=0&limit=1000") {
                (200, (*first_page_ref).clone())
            } else {
                (416, json!({ "code": "PGRST103", "message": "Requested range not satisfiable" }).to_string())
            }
        }))
        .await;
        let pulled_416 = test_client(&base_416).pull_playlists("TOKEN", "prof-1", None).await.unwrap();
        assert_eq!(pulled_416.playlists.len(), PAGE_SIZE);

        // HTTP 416 on the first page (from == 0) is still returned as an error.
        let base_first_416 = spawn_mock_server(Arc::new(|_, _, _| {
            (416, json!({ "code": "PGRST103", "message": "Requested range not satisfiable" }).to_string())
        }))
        .await;
        assert!(matches!(
            test_client(&base_first_416).pull_playlists("TOKEN", "prof-1", None).await,
            Err(AccountError::Unknown(_))
        ));
    }

    #[test]
    fn map_auth_error_classifies_refresh_and_session_expiry_as_unauthorized() {
        for code in
            ["refresh_token_not_found", "refresh_token_already_used", "session_not_found", "session_expired", "bad_jwt"]
        {
            assert_eq!(
                map_auth_error(400, &json!({ "code": 400, "error_code": code, "msg": "expired" })),
                AccountError::Unauthorized(ERR_EXPIRED.into()),
                "expected Unauthorized for {code}"
            );
        }
        assert_eq!(
            map_auth_error(400, &json!({ "error": "invalid_grant", "error_description": "Invalid Refresh Token" })),
            AccountError::Unauthorized(ERR_EXPIRED.into())
        );
        assert!(matches!(
            map_auth_error(400, &json!({ "error": "invalid_grant", "error_code": "invalid_credentials" })),
            AccountError::InvalidCode(_)
        ));
    }

    #[test]
    fn map_pg_error_maps_all_friends_p0001_codes() {
        let cases = [
            ("friend_self", AccountError::Unknown("That's your own friend code.".into())),
            (
                "friend_limit",
                AccountError::Unknown(
                    "Friend lists are full at 50 friends (100 with requests and blocks), yours or theirs.".into(),
                ),
            ),
            (
                "friend_requests_limit",
                AccountError::Unknown(
                    "You have 20 requests waiting for an answer. Withdraw one to send another.".into(),
                ),
            ),
            (
                "friend_tries_limit",
                AccountError::RateLimited("Too many friend codes nobody has were tried. Try again in an hour.".into()),
            ),
            (
                "friend_invite_limit",
                AccountError::RateLimited("That's a lot of invites at once. Try again in a few minutes.".into()),
            ),
            ("friends_off", AccountError::Unknown("Friends is off for this profile.".into())),
            (
                "friend_code_unknown",
                AccountError::Unknown("No one has that friend code. Check it with your friend.".into()),
            ),
            ("not_friends", AccountError::Unknown("You aren't friends with that profile.".into())),
            ("bad_party_code", AccountError::Unknown("That watch party code isn't valid.".into())),
        ];
        for (code, expected) in cases {
            assert_eq!(map_pg_error(400, &json!({ "code": "P0001", "message": code })), expected);
        }
    }

    #[test]
    fn supabase_config_validates_url_forbids_userinfo_and_restricts_http_to_exact_loopback() {
        for ok in [
            "https://project.supabase.co",
            "https://project.supabase.co/",
            "http://127.0.0.1:54321",
            "http://localhost:54321",
            "http://[::1]:54321",
        ] {
            assert!(SupabaseConfig::normalized(ok, "pk_test").is_some(), "expected ok for {ok}");
        }
        for bad in [
            "",
            "http://localhost.attacker.example",
            "http://127.0.0.1.nip.io",
            "http://localhost@attacker.example",
            "https://user:pass@project.supabase.co",
            "http://project.supabase.co",
            "http://192.168.1.10:54321",
            "https://project.supabase.co?foo=bar",
            "https://project.supabase.co#frag",
            "ftp://project.supabase.co",
        ] {
            assert!(SupabaseConfig::normalized(bad, "pk_test").is_none(), "expected None for {bad}");
        }
    }
}
