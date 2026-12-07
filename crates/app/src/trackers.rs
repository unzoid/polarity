//! Watch-history & list trackers (Trakt, Simkl, AniList, MyAnimeList):
//! OAuth flows (Device Code + `ASWebAuthenticationSession` Authorization Code / PKCE / Implicit),
//! Keychain-backed token storage per active space, scrobbling, ratings, and library import.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use polar_anime::AnimeKey;
use polar_library::keychain::Chunked;
use polar_library::LibraryItem;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::{AppCore, AppError, MAX_SECRET_ENTRY};
use crate::locks::Locked;
use crate::platform::{AppEvent, ArcSecretStore};
use crate::store::now as now_ms;

const TRACKER_KEY_PREFIX: &str = "polar.tracker.";
const MAL_VERIFIER_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
const ANILIST_TOKEN_LIFE_MS: u64 = 365 * 24 * 60 * 60 * 1000;
const MAL_REFRESH_LIFE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
const TOKEN_REFRESH_SKEW_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackerService {
    Trakt,
    Simkl,
    Anilist,
    Mal,
}

impl TrackerService {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrackerService::Trakt => "trakt",
            TrackerService::Simkl => "simkl",
            TrackerService::Anilist => "anilist",
            TrackerService::Mal => "mal",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            TrackerService::Trakt => "Trakt",
            TrackerService::Simkl => "Simkl",
            TrackerService::Anilist => "AniList",
            TrackerService::Mal => "MyAnimeList",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TrackerClientIds {
    pub trakt: String,
    pub simkl: String,
    pub anilist: String,
    pub mal: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredTrackerLink {
    pub service: TrackerService,
    pub account_id: String,
    pub account_name: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_ms: u64,
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerStatus {
    pub service: TrackerService,
    pub configured: bool,
    pub linked: bool,
    pub account_name: Option<String>,
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerDeviceCode {
    pub service: TrackerService,
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub complete_url: Option<String>,
    pub expires_at_ms: u64,
    pub interval_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackerDevicePoll {
    Waiting { slower: bool },
    Allowed { account_name: String },
    Denied,
    Expired,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerOAuthStart {
    pub service: TrackerService,
    pub authorize_url: String,
    pub callback_scheme: String,
    pub state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrobbleAction {
    Start,
    Pause,
    Stop,
}

#[derive(Debug, Clone)]
pub struct ScrobblePayload {
    pub kind: String,
    pub meta_id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// Playback progress percentage in `0.0..=100.0`.
    pub progress_pct: f64,
    pub action: ScrobbleAction,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackerImportSummary {
    pub service: Option<TrackerService>,
    pub imported: u32,
}

#[derive(Debug, Clone)]
struct PendingOAuth {
    verifier: Option<String>,
    state: String,
    redirect_uri: String,
}

type RefreshLockMap = HashMap<(TrackerService, String), Arc<tokio::sync::Mutex<()>>>;

pub struct TrackerManager {
    secrets: Chunked<ArcSecretStore>,
    /// Serializes Keychain mutations and CAS refused/rotation updates.
    /// Lock order: always acquire `store_lock` before `links_cache`.
    store_lock: Mutex<()>,
    links_cache: Mutex<HashMap<(TrackerService, String), Option<StoredTrackerLink>>>,
    /// Per-(service, space) singleflight mutex for OAuth token refresh.
    refresh_locks: Mutex<RefreshLockMap>,
    http: reqwest::Client,
    client_ids: Mutex<TrackerClientIds>,
    pending_oauth: Mutex<HashMap<TrackerService, PendingOAuth>>,
    trakt_base: String,
    simkl_base: String,
    anilist_base: String,
    mal_api_base: String,
    mal_token_url: String,
    #[cfg(test)]
    base_override: Mutex<Option<String>>,
}

impl TrackerManager {
    pub fn new(raw_secrets: ArcSecretStore, http: reqwest::Client) -> Self {
        Self {
            secrets: Chunked::new(raw_secrets, MAX_SECRET_ENTRY),
            store_lock: Mutex::new(()),
            links_cache: Mutex::new(HashMap::new()),
            refresh_locks: Mutex::new(HashMap::new()),
            http,
            client_ids: Mutex::new(TrackerClientIds::default()),
            pending_oauth: Mutex::new(HashMap::new()),
            trakt_base: "https://api.trakt.tv".into(),
            simkl_base: "https://api.simkl.com".into(),
            anilist_base: "https://graphql.anilist.co".into(),
            mal_api_base: "https://api.myanimelist.net/v2".into(),
            mal_token_url: "https://myanimelist.net/v1/oauth2/token".into(),
            #[cfg(test)]
            base_override: Mutex::new(None),
        }
    }

    fn trakt_base(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return b;
        }
        self.trakt_base.clone()
    }

    fn simkl_base(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return b;
        }
        self.simkl_base.clone()
    }

    fn anilist_base(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return format!("{b}/anilist");
        }
        self.anilist_base.clone()
    }

    fn mal_api_base(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return format!("{b}/mal/v2");
        }
        self.mal_api_base.clone()
    }

    fn mal_token_url(&self) -> String {
        #[cfg(test)]
        if let Some(b) = self.base_override.locked().clone() {
            return format!("{b}/mal/oauth2/token");
        }
        self.mal_token_url.clone()
    }

    pub fn configure(&self, ids: TrackerClientIds) {
        *self.client_ids.locked() = ids;
    }

    fn key(service: TrackerService, space: &str) -> String {
        format!("{TRACKER_KEY_PREFIX}{}.{space}", service.as_str())
    }

    fn load_link_unlocked(&self, service: TrackerService, space: &str) -> Option<StoredTrackerLink> {
        let cache_key = (service, space.to_owned());
        if let Some(hit) = self.links_cache.locked().get(&cache_key) {
            return hit.clone();
        }
        let loaded = self
            .secrets
            .get(&Self::key(service, space))
            .ok()
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<StoredTrackerLink>(&bytes).ok());
        self.links_cache.locked().insert(cache_key, loaded.clone());
        loaded
    }

    fn load_link(&self, service: TrackerService, space: &str) -> Option<StoredTrackerLink> {
        let _guard = self.store_lock.locked();
        self.load_link_unlocked(service, space)
    }

    fn save_link_unlocked(&self, space: &str, link: &StoredTrackerLink) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(link).map_err(|e| AppError::Storage(e.to_string()))?;
        self.secrets.set(&Self::key(link.service, space), &bytes).map_err(|e| AppError::Storage(e.to_string()))?;
        self.links_cache.locked().insert((link.service, space.to_owned()), Some(link.clone()));
        Ok(())
    }

    fn save_link(&self, space: &str, link: &StoredTrackerLink) -> Result<(), AppError> {
        let _guard = self.store_lock.locked();
        self.save_link_unlocked(space, link)
    }

    /// Saves `updated` only when the currently stored link still carries `expected_access_token`.
    /// Returns `Ok(Some(link))` with the active link (either `updated` or a concurrently re-linked
    /// token), or `Ok(None)` if the tracker was unlinked while refresh was in flight.
    fn save_refreshed_if_token(
        &self,
        space: &str,
        expected_access_token: &str,
        updated: &StoredTrackerLink,
    ) -> Result<Option<StoredTrackerLink>, AppError> {
        let _guard = self.store_lock.locked();
        let Some(current) = self.load_link_unlocked(updated.service, space) else {
            return Ok(None);
        };
        if current.access_token != expected_access_token {
            return Ok(Some(current));
        }
        self.save_link_unlocked(space, updated)?;
        Ok(Some(updated.clone()))
    }

    /// Compare-and-swap refusal: marks the stored link `refused = true` only if the currently stored
    /// `access_token` still matches `expected_access_token` (so a stale caller can never clobber a
    /// concurrently refreshed or re-linked token).
    fn mark_refused_if_token(&self, service: TrackerService, space: &str, expected_access_token: &str) -> bool {
        let _guard = self.store_lock.locked();
        let Some(mut current) = self.load_link_unlocked(service, space) else {
            return false;
        };
        if current.refused || current.access_token != expected_access_token {
            return false;
        }
        current.refused = true;
        self.save_link_unlocked(space, &current).is_ok()
    }

    fn delete_link(&self, service: TrackerService, space: &str) {
        let _guard = self.store_lock.locked();
        let _ = self.secrets.delete(&Self::key(service, space));
        self.links_cache.locked().insert((service, space.to_owned()), None);
    }

    /// Deletes all 4 tracker links for `space` from Keychain and clears them from `links_cache`.
    pub fn forget_space(&self, space: &str) {
        let _guard = self.store_lock.locked();
        for service in [TrackerService::Trakt, TrackerService::Simkl, TrackerService::Anilist, TrackerService::Mal] {
            let _ = self.secrets.delete(&Self::key(service, space));
            self.links_cache.locked().remove(&(service, space.to_owned()));
        }
        self.refresh_locks.locked().retain(|(_, sp), lock| sp != space || Arc::strong_count(lock) > 1);
    }

    #[cfg(test)]
    pub(crate) fn save_link_for_test(&self, space: &str, link: &StoredTrackerLink) {
        self.save_link(space, link).unwrap();
    }

    #[cfg(test)]
    pub(crate) fn has_link_for_test(&self, service: TrackerService, space: &str) -> bool {
        self.secrets.get(&Self::key(service, space)).ok().flatten().is_some()
            || self.links_cache.locked().get(&(service, space.to_owned())).is_some_and(Option::is_some)
    }

    fn refresh_lock(&self, service: TrackerService, space: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.refresh_locks
            .locked()
            .entry((service, space.to_owned()))
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn raw_client_id(&self, service: TrackerService) -> String {
        let ids = self.client_ids.locked();
        match service {
            TrackerService::Trakt => &ids.trakt,
            TrackerService::Simkl => &ids.simkl,
            TrackerService::Anilist => &ids.anilist,
            TrackerService::Mal => &ids.mal,
        }
        .trim()
        .to_owned()
    }

    fn is_configured(&self, service: TrackerService) -> bool {
        let id = self.raw_client_id(service);
        match service {
            TrackerService::Trakt => is_trakt_client_id(&id),
            TrackerService::Simkl => is_simkl_client_id(&id),
            TrackerService::Anilist => is_anilist_client_id(&id),
            TrackerService::Mal => is_mal_client_id(&id),
        }
    }

    fn client_id(&self, service: TrackerService) -> Result<String, AppError> {
        let val = self.raw_client_id(service);
        (!val.is_empty()).then_some(val).ok_or_else(|| {
            AppError::Invalid(format!("{} sign-in is not configured in this build.", service.display_name()))
        })
    }

    pub fn statuses(&self, space: &str) -> Vec<TrackerStatus> {
        [TrackerService::Trakt, TrackerService::Simkl, TrackerService::Anilist, TrackerService::Mal]
            .into_iter()
            .map(|service| {
                let link = self.load_link(service, space);
                TrackerStatus {
                    service,
                    configured: self.is_configured(service),
                    linked: link.is_some(),
                    account_name: link.as_ref().map(|l| l.account_name.clone()),
                    refused: link.as_ref().is_some_and(|l| l.refused),
                }
            })
            .collect()
    }

    fn simkl_url(&self, path: &str, cid: &str) -> String {
        format!(
            "{}{path}?client_id={}&app-name=polarity&app-version={}",
            self.simkl_base(),
            urlencoding::encode(cid),
            env!("CARGO_PKG_VERSION")
        )
    }

    fn trakt_req(
        &self,
        method: reqwest::Method,
        path: &str,
        cid: &str,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let req = self
            .http
            .request(method, format!("{}{path}", self.trakt_base()))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", cid);
        match token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    async fn send_json(&self, service: TrackerService, req: reqwest::RequestBuilder) -> Result<Value, AppError> {
        let resp = req.send().await.map_err(|e| AppError::Network(e.without_url().to_string()))?;
        if !resp.status().is_success() {
            return Err(AppError::Network(format!("{} answered {}", service.display_name(), resp.status().as_u16())));
        }
        Ok(resp.json().await.unwrap_or(Value::Null))
    }

    async fn send_raw(&self, req: reqwest::RequestBuilder) -> Result<(u16, Value), AppError> {
        let resp = req.send().await.map_err(|e| AppError::Network(e.without_url().to_string()))?;
        Ok((resp.status().as_u16(), resp.json().await.unwrap_or(Value::Null)))
    }
}

fn parse_token_body(body: &Value, default_life: u64) -> (String, Option<String>, u64) {
    let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
    let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
    let life = body.get("expires_in").and_then(Value::as_u64).unwrap_or(default_life);
    (token, refresh, life)
}

fn clamp_token_life_ms(life_secs: u64) -> u64 {
    life_secs.clamp(60, 365 * 86_400).saturating_mul(1000)
}

// --- Client ID & OAuth Validators -------------------------------------------

pub fn is_trakt_client_id(s: &str) -> bool {
    let t = s.trim();
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_simkl_client_id(s: &str) -> bool {
    let t = s.trim();
    (16..=128).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn is_anilist_client_id(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
}

pub fn is_mal_client_id(s: &str) -> bool {
    let t = s.trim();
    (8..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Ported strict MAL API path/query/form validator (`src-tauri/src/mal.rs`).
pub fn mal_refusal(
    method: &str,
    path: &str,
    query: &[(String, String)],
    form: &[(String, String)],
) -> Option<&'static str> {
    const QUERY_KEYS: &[&str] = &["fields", "limit", "offset", "sort", "nsfw", "status"];
    const LIST_FIELDS: &[&str] = &["status", "score", "num_watched_episodes", "is_rewatching", "num_times_rewatched"];
    let anime_tail = |rest: &str| -> Option<String> {
        let rest = rest.strip_prefix("anime/")?;
        let (id, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let ok = !id.is_empty() && id.len() <= 10 && id.bytes().all(|b| b.is_ascii_digit());
        ok.then(|| tail.to_owned())
    };
    let allowed = match method {
        "GET" => path == "users/@me" || path == "users/@me/animelist" || anime_tail(path).as_deref() == Some(""),
        "PATCH" | "DELETE" => anime_tail(path).as_deref() == Some("my_list_status"),
        _ => false,
    };
    if !allowed {
        return Some("not a MyAnimeList list path");
    }
    let fits = |pairs: &[(String, String)], keys: &[&str]| {
        pairs.len() <= 16 && pairs.iter().all(|(k, v)| keys.contains(&k.as_str()) && v.len() <= 4096)
    };
    if !fits(query, QUERY_KEYS) {
        return Some("not a list query");
    }
    if !(form.is_empty() || (method == "PATCH" && fits(form, LIST_FIELDS))) {
        return Some("not a list change");
    }
    None
}

/// Ported strict MAL OAuth token request validator (`src-tauri/src/mal.rs`).
pub fn mal_token_refusal(form: &[(String, String)]) -> Option<&'static str> {
    const TOKEN_FIELDS: &[&str] =
        &["client_id", "grant_type", "code", "code_verifier", "redirect_uri", "refresh_token"];
    let fits = form.len() <= 16 && form.iter().all(|(k, v)| TOKEN_FIELDS.contains(&k.as_str()) && v.len() <= 4096);
    let grant = form.iter().find(|(k, _)| k == "grant_type").map(|(_, v)| v.as_str());
    if !fits || !matches!(grant, Some("authorization_code" | "refresh_token")) {
        return Some("not a MyAnimeList sign-in");
    }
    None
}

/// Parses an AniList implicit-grant callback URL, fragment (`#access_token=...`), or bare JWT.
pub fn read_anilist_sign_in(text: &str, now_ms: u64) -> Option<(String, u64)> {
    let s = text.trim();
    if s.is_empty() || s.len() > 8192 {
        return None;
    }
    let params = s
        .split_once('#')
        .map(|(_, f)| f)
        .or_else(|| s.contains("access_token=").then(|| s.split_once('?').map_or(s, |(_, q)| q)));
    let mut expires_in_ms: Option<u64> = None;
    let token = if let Some(qs) = params {
        let mut found = None;
        for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
            if k == "access_token" {
                found = Some(v.into_owned());
            } else if k == "expires_in" {
                expires_in_ms = v.parse::<u64>().ok().filter(|&n| n > 0).map(|n| n.saturating_mul(1000));
            }
        }
        found?
    } else {
        s.to_owned()
    };
    if token.len() > 4096 || !is_jwt(&token) {
        return None;
    }
    let exp_ms = expires_in_ms
        .map(|d| now_ms.saturating_add(d))
        .or_else(|| jwt_expiry_ms(&token))
        .unwrap_or_else(|| now_ms.saturating_add(ANILIST_TOKEN_LIFE_MS));
    (exp_ms > now_ms).then_some((token, exp_ms))
}

fn is_jwt(token: &str) -> bool {
    let mut parts = token.split('.');
    let (Some(a), Some(b), Some(c), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    [a, b, c].iter().all(|p| p.len() >= 8 && p.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_' || ch == b'-'))
}

fn jwt_expiry_ms(token: &str) -> Option<u64> {
    let payload_b64 = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let exp_secs = v.get("exp")?.as_u64()?;
    Some(exp_secs.saturating_mul(1000))
}

/// Extracts `code` from a callback URL (`...?code=...&state=...`) or bare authorization code.
/// When `expected_state` is non-empty, requires `state` to be present and match `expected_state`.
pub fn read_oauth_code(text: &str, expected_state: &str) -> Option<String> {
    let s = text.trim();
    if s.is_empty() || s.len() > 8192 {
        return None;
    }
    if !s.contains("code=") {
        if !expected_state.is_empty() {
            return None;
        }
        return is_valid_code(s).then(|| s.to_owned());
    }
    let qs = s.split_once('?').map(|(_, q)| q).unwrap_or(s).split('#').next().unwrap_or("");
    let mut code = None;
    let mut state = None;
    for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
        if k == "code" {
            code = Some(v.into_owned());
        } else if k == "state" {
            state = Some(v.into_owned());
        }
    }
    let code = code?;
    if !is_valid_code(&code) {
        return None;
    }
    if !expected_state.is_empty() && state.as_deref() != Some(expected_state) {
        return None;
    }
    Some(code)
}

fn is_valid_code(s: &str) -> bool {
    (8..=4096).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}

fn random_pkce(len: usize) -> String {
    let mut buf = vec![0u8; len];
    let _ = SystemRandom::new().fill(&mut buf);
    buf.into_iter().map(|b| MAL_VERIFIER_CHARS[(b as usize) % MAL_VERIFIER_CHARS.len()] as char).collect()
}

fn imdb_only(id: &str) -> Option<&str> {
    (id.starts_with("tt") && id.len() >= 7 && id[2..].bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

impl AppCore {
    pub fn configure_trackers(&self, ids: TrackerClientIds) {
        self.trackers.configure(ids);
        self.events.emit(AppEvent::TrackersChanged);
    }

    pub fn trackers_status(&self) -> Vec<TrackerStatus> {
        let space = self.account.active_space();
        self.trackers.statuses(&space)
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_tracker_link(
        &self,
        space: &str,
        service: TrackerService,
        account_id: String,
        account_name: String,
        access_token: String,
        refresh_token: Option<String>,
        expires_at_ms: u64,
    ) -> Result<String, AppError> {
        self.trackers.pending_oauth.locked().remove(&service);
        self.trackers.save_link(
            space,
            &StoredTrackerLink {
                service,
                account_id,
                account_name: account_name.clone(),
                access_token,
                refresh_token,
                expires_at_ms,
                refused: false,
            },
        )?;
        self.events.emit(AppEvent::TrackersChanged);
        Ok(account_name)
    }

    fn take_pending_code(
        &self,
        service: TrackerService,
        callback_or_token: &str,
    ) -> Result<(PendingOAuth, String), AppError> {
        let pending = self
            .trackers
            .pending_oauth
            .locked()
            .get(&service)
            .cloned()
            .ok_or_else(|| AppError::Invalid(format!("Start {} sign-in first.", service.display_name())))?;
        let code = read_oauth_code(callback_or_token, &pending.state).ok_or_else(|| {
            AppError::Invalid(format!("Callback URL did not contain a valid {} code.", service.display_name()))
        })?;
        Ok((pending, code))
    }

    pub async fn tracker_unlink(&self, service: TrackerService) -> Result<(), AppError> {
        let space = self.account.active_space();
        if let (Some(link), Ok(cid)) = (self.trackers.load_link(service, &space), self.trackers.client_id(service)) {
            match service {
                TrackerService::Trakt => {
                    let _ = self
                        .trackers
                        .trakt_req(reqwest::Method::POST, "/oauth/revoke", &cid, None)
                        .json(&json!({ "token": link.access_token, "client_id": cid }))
                        .send()
                        .await;
                }
                TrackerService::Simkl => {
                    if let Some(rt) = &link.refresh_token {
                        let _ = self
                            .trackers
                            .http
                            .post(format!("{}/oauth2/revoke", self.trackers.simkl_base()))
                            .form(&[("client_id", cid.as_str()), ("token", rt.as_str())])
                            .send()
                            .await;
                    }
                }
                TrackerService::Anilist | TrackerService::Mal => {}
            }
        }
        self.trackers.delete_link(service, &space);
        self.events.emit(AppEvent::TrackersChanged);
        Ok(())
    }

    /// Starts Device Code OAuth for Trakt or Simkl.
    pub async fn tracker_start_device_sign_in(&self, service: TrackerService) -> Result<TrackerDeviceCode, AppError> {
        let cid = self.trackers.client_id(service)?;
        let now = now_ms();
        let (body, url_key, hosts, default_url, min_interval, default_exp) = match service {
            TrackerService::Trakt => (
                self.trackers
                    .send_json(
                        service,
                        self.trackers
                            .trakt_req(reqwest::Method::POST, "/oauth/device/code", &cid, None)
                            .json(&json!({ "client_id": cid })),
                    )
                    .await?,
                "verification_url",
                ["https://trakt.tv/", "https://www.trakt.tv/"],
                "https://trakt.tv/activate",
                1u64,
                600u64,
            ),
            TrackerService::Simkl => (
                self.trackers
                    .send_json(
                        service,
                        self.trackers
                            .http
                            .post(self.trackers.simkl_url("/oauth2/device", &cid))
                            .form(&[("client_id", cid.as_str()), ("scope", "media:read media:write")]),
                    )
                    .await?,
                "verification_uri",
                ["https://simkl.com/", "https://www.simkl.com/"],
                "https://simkl.com/pin",
                5u64,
                900u64,
            ),
            _ => return Err(AppError::Invalid("This service uses browser OAuth instead of device codes.".into())),
        };
        let device_code = body.get("device_code").and_then(Value::as_str).unwrap_or("").to_owned();
        let user_code = body.get("user_code").and_then(Value::as_str).unwrap_or("").to_owned();
        if device_code.is_empty() || user_code.is_empty() {
            return Err(AppError::Network(format!("{} didn't return a device code.", service.display_name())));
        }
        let valid_url = |k: &str| {
            body.get(k).and_then(Value::as_str).filter(|u| hosts.iter().any(|h| u.starts_with(h))).map(str::to_owned)
        };
        let expires_in = body.get("expires_in").and_then(Value::as_u64).unwrap_or(default_exp).clamp(1, 1800);
        let interval = body.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(min_interval, 30);
        Ok(TrackerDeviceCode {
            service,
            device_code,
            user_code,
            verification_url: valid_url(url_key).unwrap_or_else(|| default_url.to_owned()),
            complete_url: (service == TrackerService::Simkl).then(|| valid_url("verification_uri_complete")).flatten(),
            expires_at_ms: now.saturating_add(expires_in.saturating_mul(1000)),
            interval_ms: interval.saturating_mul(1000),
        })
    }

    /// Polls a Trakt or Simkl device-code flow once; persists the link in Keychain when allowed.
    pub async fn tracker_poll_device_sign_in(
        &self,
        service: TrackerService,
        device_code: &str,
    ) -> Result<TrackerDevicePoll, AppError> {
        let cid = self.trackers.client_id(service)?;
        let now = now_ms();
        let (status, body) = match service {
            TrackerService::Trakt => {
                self.trackers
                    .send_raw(
                        self.trackers
                            .trakt_req(reqwest::Method::POST, "/oauth/device/token", &cid, None)
                            .json(&json!({ "code": device_code, "client_id": cid })),
                    )
                    .await?
            }
            TrackerService::Simkl => {
                self.trackers
                    .send_raw(self.trackers.http.post(self.trackers.simkl_url("/oauth2/token", &cid)).form(&[
                        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                        ("client_id", cid.as_str()),
                        ("device_code", device_code),
                    ]))
                    .await?
            }
            _ => return Err(AppError::Invalid("Not a device-code service.".into())),
        };
        if status == 200 {
            let (token, refresh, life) = parse_token_body(&body, 7 * 86_400);
            if token.is_empty() {
                return Ok(TrackerDevicePoll::Invalid);
            }
            let (account_id, name) = self.fetch_device_viewer(service, &cid, &token).await?;
            let space = self.account.active_space();
            let name = self.finish_tracker_link(
                &space,
                service,
                account_id,
                name,
                token,
                refresh,
                now.saturating_add(clamp_token_life_ms(life)),
            )?;
            return Ok(TrackerDevicePoll::Allowed { account_name: name });
        }
        Ok(match service {
            TrackerService::Trakt => match status {
                400 => TrackerDevicePoll::Waiting { slower: false },
                429 => TrackerDevicePoll::Waiting { slower: true },
                410 => TrackerDevicePoll::Expired,
                418 => TrackerDevicePoll::Denied,
                s if s >= 500 => TrackerDevicePoll::Waiting { slower: false },
                _ => TrackerDevicePoll::Invalid,
            },
            TrackerService::Simkl => match body.get("error").and_then(Value::as_str).unwrap_or("") {
                "authorization_pending" => TrackerDevicePoll::Waiting { slower: false },
                "slow_down" => TrackerDevicePoll::Waiting { slower: true },
                "expired_token" => TrackerDevicePoll::Expired,
                _ if status >= 500 => TrackerDevicePoll::Waiting { slower: false },
                _ => TrackerDevicePoll::Invalid,
            },
            _ => TrackerDevicePoll::Invalid,
        })
    }

    /// Starts browser / `ASWebAuthenticationSession` OAuth for AniList, MyAnimeList (PKCE),
    /// Trakt, or Simkl.
    pub fn tracker_start_oauth(
        &self,
        service: TrackerService,
        redirect_uri: Option<&str>,
    ) -> Result<TrackerOAuthStart, AppError> {
        let cid = self.trackers.client_id(service)?;
        let state = random_pkce(24);
        let default_redirect = format!("polarity://oauth/{}", service.as_str());
        let redirect = redirect_uri.filter(|s| !s.is_empty()).unwrap_or(&default_redirect).to_owned();
        let callback_scheme = redirect.split("://").next().unwrap_or("polarity").to_owned();
        let (ecid, er, es) = (urlencoding::encode(&cid), urlencoding::encode(&redirect), urlencoding::encode(&state));

        let (authorize_url, verifier) = match service {
            TrackerService::Anilist => (
                format!("https://anilist.co/api/v2/oauth/authorize?client_id={ecid}&response_type=token"),
                None,
            ),
            TrackerService::Mal => {
                let verifier = random_pkce(96);
                let url = format!(
                    "https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id={ecid}&code_challenge={}&code_challenge_method=plain&state={es}&redirect_uri={er}",
                    urlencoding::encode(&verifier)
                );
                (url, Some(verifier))
            }
            TrackerService::Trakt => (
                format!("https://trakt.tv/oauth/authorize?response_type=code&client_id={ecid}&redirect_uri={er}&state={es}"),
                None,
            ),
            TrackerService::Simkl => (
                format!("https://simkl.com/oauth/authorize?response_type=code&client_id={ecid}&redirect_uri={er}&state={es}"),
                None,
            ),
        };

        self.trackers
            .pending_oauth
            .locked()
            .insert(service, PendingOAuth { verifier, state: state.clone(), redirect_uri: redirect });
        Ok(TrackerOAuthStart { service, authorize_url, callback_scheme, state })
    }

    /// Completes browser / `ASWebAuthenticationSession` OAuth from the returned callback URL or
    /// pasted token/code, validates it against the service, and persists credentials in Keychain.
    pub async fn tracker_finish_oauth(
        &self,
        service: TrackerService,
        callback_or_token: &str,
    ) -> Result<TrackerStatus, AppError> {
        let now = now_ms();
        let space = self.account.active_space();
        let (uid, name, token, refresh, expires_at_ms, configured) = match service {
            TrackerService::Anilist => {
                let (token, expires_at_ms) = read_anilist_sign_in(callback_or_token, now)
                    .ok_or_else(|| AppError::Invalid("Paste a valid AniList sign-in link or token.".into()))?;
                let (uid, name) = self.fetch_anilist_viewer(&token).await?;
                (uid, name, token, None, expires_at_ms, self.trackers.is_configured(service))
            }
            TrackerService::Mal => {
                let cid = self.trackers.client_id(service)?;
                let (pending, code) = self.take_pending_code(service, callback_or_token)?;
                let form = vec![
                    ("client_id".into(), cid),
                    ("grant_type".into(), "authorization_code".into()),
                    ("code".into(), code),
                    ("code_verifier".into(), pending.verifier.unwrap_or_default()),
                    ("redirect_uri".into(), pending.redirect_uri),
                ];
                if let Some(why) = mal_token_refusal(&form) {
                    return Err(AppError::Invalid(why.into()));
                }
                let body = self
                    .trackers
                    .send_json(service, self.trackers.http.post(self.trackers.mal_token_url()).form(&form))
                    .await?;
                let (token, refresh, life) = parse_token_body(&body, 3600);
                if token.is_empty() {
                    return Err(AppError::Network("MyAnimeList did not return an access token.".into()));
                }
                let (uid, name) = self.fetch_mal_viewer(&token).await?;
                let exp = now.saturating_add(clamp_token_life_ms(life)).min(now.saturating_add(MAL_REFRESH_LIFE_MS));
                (uid, name, token, refresh, exp, true)
            }
            TrackerService::Trakt | TrackerService::Simkl => {
                let cid = self.trackers.client_id(service)?;
                let (pending, code) = self.take_pending_code(service, callback_or_token)?;
                let payload = json!({
                    "code": code,
                    "client_id": cid,
                    "redirect_uri": pending.redirect_uri,
                    "grant_type": "authorization_code"
                });
                let req = if service == TrackerService::Trakt {
                    self.trackers.trakt_req(reqwest::Method::POST, "/oauth/token", &cid, None).json(&payload)
                } else {
                    self.trackers.http.post(format!("{}/oauth/token", self.trackers.simkl_base())).json(&payload)
                };
                let body = self.trackers.send_json(service, req).await?;
                let (token, refresh, life) = parse_token_body(&body, 7 * 86_400);
                let (uid, name) = self.fetch_device_viewer(service, &cid, &token).await?;
                (uid, name, token, refresh, now.saturating_add(clamp_token_life_ms(life)), true)
            }
        };
        let name = self.finish_tracker_link(&space, service, uid, name, token, refresh, expires_at_ms)?;
        Ok(TrackerStatus { service, configured, linked: true, account_name: Some(name), refused: false })
    }

    fn mark_tracker_refused(&self, space: &str, link: &StoredTrackerLink) {
        if self.trackers.mark_refused_if_token(link.service, space, &link.access_token) {
            self.events.emit(AppEvent::TrackersChanged);
        }
    }

    async fn refresh_tracker_link(&self, space: &str, link: &StoredTrackerLink) -> Result<StoredTrackerLink, AppError> {
        let service = link.service;
        // Singleflight per (service, space) so concurrent callers never race single-use refresh tokens.
        let lock = self.trackers.refresh_lock(service, space);
        let _refresh_guard = lock.lock().await;

        // Re-check stored link after acquiring the refresh lock: a preceding caller may already have
        // rotated or unlinked this tracker while we waited.
        let current = self
            .trackers
            .load_link(service, space)
            .ok_or_else(|| AppError::Invalid(format!("{} is not linked.", service.display_name())))?;
        let now = now_ms();
        let still_near_expiry =
            current.expires_at_ms > 0 && now.saturating_add(TOKEN_REFRESH_SKEW_MS) >= current.expires_at_ms;
        if !current.refused && (!still_near_expiry || current.access_token != link.access_token) {
            return Ok(current);
        }
        if current.refused {
            return Err(AppError::Network(format!(
                "{} sign-in expired. Please sign in again.",
                service.display_name()
            )));
        }
        let refresh_token = current.refresh_token.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| {
            if now >= current.expires_at_ms {
                self.mark_tracker_refused(space, &current);
            }
            AppError::Network(format!("{} sign-in expired. Please sign in again.", service.display_name()))
        })?;

        let cid = self.trackers.client_id(service)?;
        let (req, default_life) = match service {
            TrackerService::Trakt => (
                self.trackers.trakt_req(reqwest::Method::POST, "/oauth/token", &cid, None).json(&json!({
                    "refresh_token": refresh_token,
                    "client_id": cid,
                    "grant_type": "refresh_token"
                })),
                7 * 86_400,
            ),
            TrackerService::Simkl => (
                self.trackers.http.post(self.trackers.simkl_url("/oauth2/token", &cid)).form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", cid.as_str()),
                    ("refresh_token", refresh_token),
                ]),
                7 * 86_400,
            ),
            TrackerService::Mal => {
                let form = vec![
                    ("client_id".into(), cid),
                    ("grant_type".into(), "refresh_token".into()),
                    ("refresh_token".into(), refresh_token.to_owned()),
                ];
                if let Some(why) = mal_token_refusal(&form) {
                    return Err(AppError::Invalid(why.into()));
                }
                (self.trackers.http.post(self.trackers.mal_token_url()).form(&form), 3600)
            }
            TrackerService::Anilist => {
                self.mark_tracker_refused(space, &current);
                return Err(AppError::Network("AniList sign-in expired. Please sign in again.".into()));
            }
        };
        let (status, body) = self.trackers.send_raw(req).await?;
        if (200..300).contains(&status) {
            let (token, next_refresh, life) = parse_token_body(&body, default_life);
            if token.is_empty() {
                self.mark_tracker_refused(space, &current);
                return Err(AppError::Network(format!("{} did not return an access token.", service.display_name())));
            }
            let life_ms = clamp_token_life_ms(life);
            let expires_at_ms = if service == TrackerService::Mal {
                now.saturating_add(life_ms).min(now.saturating_add(MAL_REFRESH_LIFE_MS))
            } else {
                now.saturating_add(life_ms)
            };
            let refreshed = StoredTrackerLink {
                access_token: token,
                refresh_token: next_refresh.or_else(|| current.refresh_token.clone()),
                expires_at_ms,
                refused: false,
                ..current.clone()
            };
            let Some(active) = self.trackers.save_refreshed_if_token(space, &current.access_token, &refreshed)? else {
                return Err(AppError::Invalid(format!("{} is not linked.", service.display_name())));
            };
            self.events.emit(AppEvent::TrackersChanged);
            return Ok(active);
        }
        if matches!(status, 400 | 401 | 403) {
            self.mark_tracker_refused(space, &current);
            return Err(AppError::Network(format!(
                "{} sign-in expired. Please sign in again.",
                service.display_name()
            )));
        }
        Err(AppError::Network(format!("{} answered {status}", service.display_name())))
    }

    async fn ensure_fresh_tracker_link(
        &self,
        service: TrackerService,
        space: &str,
        skip_refused: bool,
    ) -> Result<Option<StoredTrackerLink>, AppError> {
        let Some(link) = self.trackers.load_link(service, space) else {
            return Ok(None);
        };
        if skip_refused && link.refused {
            return Ok(None);
        }
        let now = now_ms();
        let near_expiry = link.expires_at_ms > 0 && now.saturating_add(TOKEN_REFRESH_SKEW_MS) >= link.expires_at_ms;
        if !near_expiry {
            return Ok(Some(link));
        }
        let expired = now >= link.expires_at_ms;
        match link.refresh_token.as_deref().filter(|s| !s.is_empty()) {
            Some(_) => match self.refresh_tracker_link(space, &link).await {
                Ok(fresh) => Ok(Some(fresh)),
                Err(_) if !expired && !self.trackers.load_link(service, space).is_some_and(|l| l.refused) => {
                    Ok(Some(link))
                }
                Err(e) => Err(e),
            },
            None if expired => {
                self.mark_tracker_refused(space, &link);
                Err(AppError::Network(format!("{} sign-in expired. Please sign in again.", service.display_name())))
            }
            None => Ok(Some(link)),
        }
    }

    async fn post_trakt_and_simkl(&self, space: &str, path: &str, body: Option<&Value>, check_refused: bool) -> u32 {
        let send_one = |service: TrackerService| async move {
            let body = body?;
            let link = self.ensure_fresh_tracker_link(service, space, check_refused).await.ok()??;
            let cid = self.trackers.client_id(service).ok()?;
            let req = if service == TrackerService::Trakt {
                self.trackers.trakt_req(reqwest::Method::POST, path, &cid, Some(&link.access_token))
            } else {
                self.trackers.http.post(self.trackers.simkl_url(path, &cid)).bearer_auth(&link.access_token)
            };
            let resp = req.json(body).send().await.ok()?;
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.mark_tracker_refused(space, &link);
                return None;
            }
            resp.status().is_success().then_some(1u32)
        };
        let (t, s) = tokio::join!(send_one(TrackerService::Trakt), send_one(TrackerService::Simkl));
        t.unwrap_or(0) + s.unwrap_or(0)
    }

    /// Dispatches a playback scrobble (`start` / `pause` / `stop`) to every linked tracker concurrently.
    pub async fn trackers_scrobble(&self, payload: ScrobblePayload) -> u32 {
        let space = self.account.active_space();
        let pct = payload.progress_pct.clamp(0.0, 100.0);
        let shared_body = build_trakt_simkl_scrobble_body(&payload, pct);
        let path = match payload.action {
            ScrobbleAction::Start => "/scrobble/start",
            ScrobbleAction::Pause => "/scrobble/pause",
            ScrobbleAction::Stop => "/scrobble/stop",
        };
        let ep_num = payload.episode.unwrap_or(1);
        let adjusted_ep = |offset: u32| if ep_num > offset { ep_num - offset } else { ep_num };
        let (ts, anime) = tokio::join!(self.post_trakt_and_simkl(&space, path, shared_body.as_ref(), true), async {
            if pct < 80.0 {
                return 0u32;
            }
            self.update_anime_trackers(
                    &space,
                    &payload.meta_id,
                    payload.season,
                    payload.episode,
                    true,
                    "mutation($mediaId:Int,$progress:Int,$status:MediaListStatus){SaveMediaListEntry(mediaId:$mediaId,progress:$progress,status:$status){id progress}}",
                    |aid, offset| json!({ "mediaId": aid, "progress": adjusted_ep(offset), "status": "CURRENT" }),
                    |offset| vec![("status".into(), "watching".into()), ("num_watched_episodes".into(), adjusted_ep(offset).to_string())],
                )
                .await
        });
        ts + anime
    }

    /// Sends a 1–10 rating for a title to all linked trackers that support it concurrently.
    pub async fn trackers_rate(&self, kind: &str, meta_id: &str, score_10: u8) -> u32 {
        let score = score_10.clamp(1, 10);
        let space = self.account.active_space();
        let imdb_body = imdb_only(meta_id).map(|imdb| {
            let key = if kind == "series" { "shows" } else { "movies" };
            json!({ key: [{ "rating": score, "ids": { "imdb": imdb } }] })
        });
        let (ts, anime) = tokio::join!(
            self.post_trakt_and_simkl(&space, "/sync/ratings", imdb_body.as_ref(), false),
            self.update_anime_trackers(
                &space,
                meta_id,
                None,
                None,
                false,
                "mutation($mediaId:Int,$score:Float){SaveMediaListEntry(mediaId:$mediaId,score:$score){id}}",
                |aid, _| json!({ "mediaId": aid, "score": score as f64 }),
                |_| vec![("score".into(), score.to_string())],
            )
        );
        ts + anime
    }

    #[allow(clippy::too_many_arguments)]
    async fn update_anime_trackers(
        &self,
        space: &str,
        meta_id: &str,
        season: Option<u32>,
        episode: Option<u32>,
        check_refused: bool,
        mutation: &str,
        vars: impl FnOnce(u32, u32) -> Value,
        mal_form: impl FnOnce(u32) -> Vec<(String, String)>,
    ) -> u32 {
        let (ani_res, mal_res) = tokio::join!(
            self.ensure_fresh_tracker_link(TrackerService::Anilist, space, check_refused),
            self.ensure_fresh_tracker_link(TrackerService::Mal, space, check_refused),
        );
        let ani_link = ani_res.ok().flatten();
        let mal_link = mal_res.ok().flatten();
        if ani_link.is_none() && mal_link.is_none() {
            return 0;
        }
        let Some((anilist_id, mal_id, offset)) = self.resolve_anime_ids(meta_id, season, episode).await else {
            return 0;
        };
        let mal_form = mal_form(offset);
        let ani_req = async {
            let (Some(aid), Some(link)) = (anilist_id, ani_link) else { return 0u32 };
            let Ok(resp) = self
                .trackers
                .http
                .post(self.trackers.anilist_base())
                .bearer_auth(&link.access_token)
                .json(&json!({ "query": mutation, "variables": vars(aid, offset) }))
                .send()
                .await
            else {
                return 0u32;
            };
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.mark_tracker_refused(space, &link);
                return 0u32;
            }
            u32::from(resp.status().is_success())
        };
        let mal_req = async {
            let (Some(mid), Some(link)) = (mal_id, mal_link) else { return 0u32 };
            let path = format!("anime/{mid}/my_list_status");
            if mal_refusal("PATCH", &path, &[], &mal_form).is_some() {
                return 0u32;
            }
            let Ok(resp) = self
                .trackers
                .http
                .patch(format!("{}/{path}", self.trackers.mal_api_base()))
                .bearer_auth(&link.access_token)
                .form(&mal_form)
                .send()
                .await
            else {
                return 0u32;
            };
            if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
                self.mark_tracker_refused(space, &link);
                return 0u32;
            }
            u32::from(resp.status().is_success())
        };
        let (a, m) = tokio::join!(ani_req, mal_req);
        a + m
    }

    /// Imports watchlist / library items from a linked tracker into the local library.
    pub async fn tracker_import_library(&self, service: TrackerService) -> Result<TrackerImportSummary, AppError> {
        let space = self.account.active_space();
        let link = self
            .ensure_fresh_tracker_link(service, &space, false)
            .await?
            .ok_or_else(|| AppError::Invalid(format!("{} is not linked.", service.display_name())))?;
        let check_status = |status: u16| -> Result<(), AppError> {
            if status == 401 {
                self.mark_tracker_refused(&space, &link);
                return Err(AppError::Network(format!(
                    "{} sign-in expired. Please sign in again.",
                    service.display_name()
                )));
            }
            if !(200..300).contains(&status) {
                return Err(AppError::Network(format!("{} answered {status}", service.display_name())));
            }
            Ok(())
        };
        let mut items: Vec<LibraryItem> = Vec::new();
        let now = now_ms();
        let push = |items: &mut Vec<LibraryItem>, id: String, ty: &str, name: String, poster: Option<String>| {
            items.push(LibraryItem { id, ty: ty.to_owned(), name, poster, added_at: now, updated_at: now });
        };
        let push_imdb = |items: &mut Vec<LibraryItem>, node: &Value, kind: &str| {
            if let Some(imdb) = node.pointer("/ids/imdb").and_then(Value::as_str) {
                let title = node.get("title").and_then(Value::as_str).unwrap_or(imdb).to_owned();
                push(items, imdb.to_owned(), kind, title, None);
            }
        };

        match service {
            TrackerService::Trakt => {
                let cid = self.trackers.client_id(service)?;
                let req =
                    self.trackers.trakt_req(reqwest::Method::GET, "/sync/watchlist", &cid, Some(&link.access_token));
                let (status, rows) = self.trackers.send_raw(req).await?;
                check_status(status)?;
                for row in rows.as_array().into_iter().flatten() {
                    if let Some((kind, node)) =
                        row.get("movie").map(|m| ("movie", m)).or_else(|| row.get("show").map(|s| ("series", s)))
                    {
                        push_imdb(&mut items, node, kind);
                    }
                }
            }
            TrackerService::Simkl => {
                let cid = self.trackers.client_id(service)?;
                let req = self
                    .trackers
                    .http
                    .get(self.trackers.simkl_url("/sync/all-items", &cid))
                    .bearer_auth(&link.access_token);
                let (status, body) = self.trackers.send_raw(req).await?;
                check_status(status)?;
                for (field, kind) in [("movies", "movie"), ("shows", "series"), ("anime", "series")] {
                    for row in body.get(field).and_then(Value::as_array).into_iter().flatten() {
                        push_imdb(&mut items, row.get("movie").or_else(|| row.get("show")).unwrap_or(row), kind);
                    }
                }
            }
            TrackerService::Anilist => {
                let uid: u64 = link.account_id.parse().unwrap_or(0);
                let query = "query($userId:Int){MediaListCollection(userId:$userId,type:ANIME){lists{entries{media{id title{english romaji native} coverImage{large}}}}}}";
                let req = self
                    .trackers
                    .http
                    .post(self.trackers.anilist_base())
                    .bearer_auth(&link.access_token)
                    .json(&json!({ "query": query, "variables": { "userId": uid } }));
                let (status, body) = self.trackers.send_raw(req).await?;
                check_status(status)?;
                for m in body
                    .pointer("/data/MediaListCollection/lists")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .flat_map(|l| l.get("entries").and_then(Value::as_array).into_iter().flatten())
                    .filter_map(|e| e.get("media"))
                {
                    let Some(aid) = m.get("id").and_then(Value::as_u64) else { continue };
                    let pick_title =
                        |ptr: &str| m.pointer(ptr).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                    let name = pick_title("/title/english")
                        .or_else(|| pick_title("/title/romaji"))
                        .or_else(|| pick_title("/title/native"))
                        .unwrap_or("Anime")
                        .to_owned();
                    push(
                        &mut items,
                        format!("anilist:{aid}"),
                        "series",
                        name,
                        m.pointer("/coverImage/large").and_then(Value::as_str).map(str::to_owned),
                    );
                }
            }
            TrackerService::Mal => {
                let query = vec![("limit".into(), "100".into()), ("fields".into(), "list_status".into())];
                if let Some(why) = mal_refusal("GET", "users/@me/animelist", &query, &[]) {
                    return Err(AppError::Invalid(why.into()));
                }
                let req = self
                    .trackers
                    .http
                    .get(format!("{}/users/@me/animelist", self.trackers.mal_api_base()))
                    .bearer_auth(&link.access_token)
                    .query(&query);
                let (status, body) = self.trackers.send_raw(req).await?;
                check_status(status)?;
                for node in
                    body.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r.get("node"))
                {
                    let Some(mid) = node.get("id").and_then(Value::as_u64) else { continue };
                    let name = node.get("title").and_then(Value::as_str).unwrap_or("Anime").to_owned();
                    push(
                        &mut items,
                        format!("mal:{mid}"),
                        "series",
                        name,
                        node.pointer("/main_picture/large").and_then(Value::as_str).map(str::to_owned),
                    );
                }
            }
        }

        let mut imported = 0u32;
        if !items.is_empty() {
            let ts = crate::store::now();
            self.persist_now(|data| {
                let space = data.space_mut();
                for item in items {
                    if !space.library.contains_key(&item.id) && space.library_toggle(item, ts) {
                        imported += 1;
                    }
                }
            })?;
            if imported > 0 {
                self.events.emit(AppEvent::LibraryChanged);
            }
        }
        Ok(TrackerImportSummary { service: Some(service), imported })
    }

    async fn resolve_anime_ids(
        &self,
        meta_id: &str,
        season: Option<u32>,
        episode: Option<u32>,
    ) -> Option<(Option<u32>, Option<u32>, u32)> {
        if let Some(v) = meta_id.strip_prefix("anilist:").and_then(|s| s.parse::<u32>().ok()) {
            return Some((Some(v), self.anime_lists.find(&AnimeKey::Anilist(v)).await.and_then(|x| x.mal_id), 0));
        }
        if let Some(v) = meta_id.strip_prefix("mal:").and_then(|s| s.parse::<u32>().ok()) {
            return Some((self.anime_lists.find(&AnimeKey::Mal(v)).await.and_then(|x| x.anilist_id), Some(v), 0));
        }
        if let Some(v) = meta_id.strip_prefix("kitsu:").and_then(|s| s.parse::<u32>().ok()) {
            let m = self.anime_lists.find(&AnimeKey::Kitsu(v)).await?;
            return Some((m.anilist_id, m.mal_id, 0));
        }
        if meta_id.starts_with("tt") {
            if let (Some(s), Some(ep)) = (season, episode) {
                let mapped = self.anime_lists.find_for_episode(meta_id, s, ep).await?;
                let offset = crate::anime::mapping_episode_offset(&mapped, s);
                return Some((mapped.anilist_id, mapped.mal_id, offset));
            }
            let list = self.anime_lists.find_all_for_imdb(meta_id).await;
            let first = list.first()?;
            return Some((first.anilist_id, first.mal_id, 0));
        }
        None
    }

    async fn fetch_device_viewer(
        &self,
        service: TrackerService,
        cid: &str,
        token: &str,
    ) -> Result<(String, String), AppError> {
        let req = match service {
            TrackerService::Trakt => self.trackers.trakt_req(reqwest::Method::GET, "/users/settings", cid, Some(token)),
            TrackerService::Simkl => {
                self.trackers.http.get(self.trackers.simkl_url("/users/settings", cid)).bearer_auth(token)
            }
            _ => unreachable!(),
        };
        let (_, body) = self.trackers.send_raw(req).await?;
        fn str_at<'a>(v: &'a Value, p: &str) -> Option<&'a str> {
            v.pointer(p).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
        }
        if service == TrackerService::Trakt {
            let user = body.get("user").unwrap_or(&Value::Null);
            let slug = str_at(user, "/ids/slug")
                .or_else(|| str_at(user, "/username"))
                .ok_or_else(|| AppError::Network("Trakt didn't say who signed in.".into()))?
                .to_owned();
            let name = str_at(user, "/name").or_else(|| str_at(user, "/username")).unwrap_or(&slug).to_owned();
            Ok((slug, name))
        } else {
            let account = body
                .pointer("/account/id")
                .and_then(Value::as_u64)
                .ok_or_else(|| AppError::Network("Simkl didn't say who signed in.".into()))?;
            let name = str_at(&body, "/user/name").map(str::to_owned).unwrap_or_else(|| format!("Simkl {account}"));
            Ok((account.to_string(), name))
        }
    }

    async fn fetch_anilist_viewer(&self, token: &str) -> Result<(String, String), AppError> {
        let req = self
            .trackers
            .http
            .post(self.trackers.anilist_base())
            .bearer_auth(token)
            .json(&json!({ "query": "{ Viewer { id name } }" }));
        let (_, body) = self.trackers.send_raw(req).await?;
        let id = body
            .pointer("/data/Viewer/id")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::Network("AniList refused the sign-in token.".into()))?;
        let name = body.pointer("/data/Viewer/name").and_then(Value::as_str).unwrap_or("AniList User").to_owned();
        Ok((id.to_string(), name))
    }

    async fn fetch_mal_viewer(&self, token: &str) -> Result<(String, String), AppError> {
        let req = self.trackers.http.get(format!("{}/users/@me", self.trackers.mal_api_base())).bearer_auth(token);
        let (_, body) = self.trackers.send_raw(req).await?;
        let id = body
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::Network("MyAnimeList refused the sign-in token.".into()))?;
        let name = body.get("name").and_then(Value::as_str).unwrap_or("MAL User").to_owned();
        Ok((id.to_string(), name))
    }
}

fn build_trakt_simkl_scrobble_body(payload: &ScrobblePayload, pct: f64) -> Option<Value> {
    let imdb = imdb_only(&payload.meta_id)?;
    if payload.kind == "series" {
        let season = payload.season?;
        let episode = payload.episode?;
        Some(json!({
            "show": { "title": payload.title, "ids": { "imdb": imdb } },
            "episode": { "season": season, "number": episode },
            "progress": pct
        }))
    } else {
        Some(json!({
            "movie": { "title": payload.title, "ids": { "imdb": imdb } },
            "progress": pct
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anilist_jwt_and_mal_validators() {
        let payload = URL_SAFE_NO_PAD.encode(r#"{"exp":2500000000}"#);
        let jwt = format!("eyJhbGciOiJIUzI1NiJ9.{payload}.signaturepart123");
        let url = format!("polarity://oauth/anilist#access_token={jwt}&expires_in=3600");
        let parsed = read_anilist_sign_in(&url, 1_700_000_000_000).unwrap();
        assert_eq!(parsed.0, jwt);
        assert_eq!(parsed.1, 1_700_003_600_000);

        assert_eq!(
            read_oauth_code("polarity://oauth/mal?code=ABCDEFGH1234&state=xyz", "xyz"),
            Some("ABCDEFGH1234".into())
        );
        assert_eq!(read_oauth_code("polarity://oauth/mal?code=ABCDEFGH1234&state=wrong", "xyz"), None);
        // CORE-18: missing `state` parameter or bare code MUST be rejected when `expected_state` is non-empty.
        assert_eq!(read_oauth_code("polarity://oauth/trakt?code=ABCDEFGH1234", "xyz"), None);
        assert_eq!(read_oauth_code("ABCDEFGH1234", "xyz"), None);
        assert_eq!(read_oauth_code("ABCDEFGH1234", ""), Some("ABCDEFGH1234".into()));
        // CORE-22: huge `expires_in` clamps cleanly without u64 multiplication overflow.
        assert_eq!(clamp_token_life_ms(u64::MAX), 365 * 86_400 * 1000);
        assert_eq!(clamp_token_life_ms(0), 60 * 1000);

        assert_eq!(mal_refusal("GET", "users/@me", &[], &[]), None);
        assert!(mal_refusal("GET", "forum/topics", &[], &[]).is_some());
        assert_eq!(
            mal_token_refusal(&[
                ("grant_type".into(), "authorization_code".into()),
                ("code".into(), "xxx".into()),
                ("code_verifier".into(), "yyy".into()),
            ]),
            None
        );
        assert!(mal_token_refusal(&[("grant_type".into(), "password".into())]).is_some());
    }

    #[tokio::test]
    async fn refreshes_expired_tokens_marks_refused_on_401_checks_import_status_and_scrobbles_split_cour() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        use crate::core::tests::MemSecrets;
        use crate::platform::{EventSink, PlatformPaths};

        struct CountTrackerEvents(AtomicUsize);
        impl EventSink for CountTrackerEvents {
            fn emit(&self, event: AppEvent) {
                if matches!(event, AppEvent::TrackersChanged) {
                    self.0.fetch_add(1, Ordering::SeqCst);
                }
            }
        }

        type CapturedReq = (String, String, String, String);
        let captured: Arc<Mutex<Vec<CapturedReq>>> = Arc::new(Mutex::new(Vec::new()));
        let captured_srv = captured.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let captured_srv = captured_srv.clone();
                tokio::spawn(async move {
                    let (mut buf, mut tmp, mut end, mut clen) = (Vec::new(), [0u8; 4096], None, 0usize);
                    while let Ok(n) = stream.read(&mut tmp).await {
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                end = Some(pos + 4);
                                clen = String::from_utf8_lossy(&buf[..pos])
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .map(|v| v.trim().to_owned())
                                    })
                                    .and_then(|v| v.parse().ok())
                                    .unwrap_or(0);
                            }
                        }
                        if end.is_some_and(|e| buf.len() >= e + clen) {
                            break;
                        }
                    }
                    let Some(end) = end else { return };
                    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                    let auth = head
                        .lines()
                        .find_map(|l| {
                            let lower = l.to_ascii_lowercase();
                            lower.starts_with("authorization:").then(|| l[14..].trim().to_owned())
                        })
                        .unwrap_or_default();
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let (method, path) =
                        (parts.next().unwrap_or("GET").to_owned(), parts.next().unwrap_or("/").to_owned());
                    let body = String::from_utf8_lossy(&buf[end..]).into_owned();
                    captured_srv.lock().unwrap().push((method.clone(), path.clone(), auth.clone(), body.clone()));

                    let (status, resp_body) = match (method.as_str(), path.as_str()) {
                        ("POST", "/oauth/token") => (
                            200,
                            json!({ "access_token": "NEW_TRAKT_TOK", "refresh_token": "NEW_TRAKT_RT", "expires_in": 3600 })
                                .to_string(),
                        ),
                        ("POST", "/scrobble/stop") if auth == "Bearer NEW_TRAKT_TOK" => (201, "{}".into()),
                        ("GET", "/sync/watchlist") => (500, "{}".into()),
                        ("POST", "/anilist") => (200, json!({ "data": { "SaveMediaListEntry": { "id": 1 } } }).to_string()),
                        ("PATCH", p) if p.starts_with("/mal/v2/anime/") && auth == "Bearer MAL_OK" => (200, "{}".into()),
                        ("PATCH", p) if p.starts_with("/mal/v2/anime/") => (401, "{}".into()),
                        ("POST", "/mal/oauth2/token") => (400, json!({ "error": "invalid_grant" }).to_string()),
                        _ => (404, "{}".into()),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join("anime-list-mini.json"),
            r#"[
                {"type":"TV","anilist_id":2001,"mal_id":201,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":0}},
                {"type":"TV","anilist_id":2002,"mal_id":202,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":12}}
            ]"#,
        )
        .unwrap();

        let sink = Arc::new(CountTrackerEvents(AtomicUsize::new(0)));
        let secrets = Arc::new(MemSecrets::default());
        let core =
            AppCore::open(PlatformPaths::under(dir.path().to_path_buf()), ArcSecretStore::new(secrets), sink.clone())
                .unwrap();
        *core.trackers.base_override.locked() = Some(base);
        core.configure_trackers(TrackerClientIds {
            trakt: "a".repeat(64),
            simkl: "simkl_client_id_123456".into(),
            anilist: "12345".into(),
            mal: "malclient123456".into(),
        });

        // 1. Seed expired Trakt link + valid AniList & MAL links.
        let now = now_ms();
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Trakt,
                    account_id: "u1".into(),
                    account_name: "Ash".into(),
                    access_token: "OLD_TRAKT_TOK".into(),
                    refresh_token: Some("OLD_TRAKT_RT".into()),
                    expires_at_ms: now.saturating_sub(10_000),
                    refused: false,
                },
            )
            .unwrap();
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Anilist,
                    account_id: "42".into(),
                    account_name: "AshAL".into(),
                    access_token: "AL_OK".into(),
                    refresh_token: None,
                    expires_at_ms: now + 3_600_000,
                    refused: false,
                },
            )
            .unwrap();
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Mal,
                    account_id: "99".into(),
                    account_name: "AshMAL".into(),
                    access_token: "MAL_OK".into(),
                    refresh_token: Some("MAL_RT".into()),
                    expires_at_ms: now + 3_600_000,
                    refused: false,
                },
            )
            .unwrap();

        // Scrobble split-cour S03E17 -> Trakt refreshes & succeeds; AniList targets 2002 ep 5; MAL targets 202 ep 5.
        let count = core
            .trackers_scrobble(ScrobblePayload {
                kind: "series".into(),
                meta_id: "tt0000901".into(),
                title: "Split Cour Show".into(),
                season: Some(3),
                episode: Some(17),
                progress_pct: 90.0,
                action: ScrobbleAction::Stop,
            })
            .await;
        assert_eq!(count, 3);
        assert_eq!(core.trackers.load_link(TrackerService::Trakt, "local").unwrap().access_token, "NEW_TRAKT_TOK");
        {
            let reqs = captured.lock().unwrap();
            let al = reqs.iter().find(|(_, p, _, _)| p == "/anilist").expect("AniList request");
            let al_json: Value = serde_json::from_str(&al.3).unwrap();
            assert_eq!(al_json["variables"]["mediaId"], 2002);
            assert_eq!(al_json["variables"]["progress"], 5);
            let mal = reqs.iter().find(|(_, p, _, _)| p == "/mal/v2/anime/202/my_list_status").expect("MAL request");
            assert!(mal.3.contains("num_watched_episodes=5"), "mal body: {}", mal.3);
        }

        // 2. tracker_import_library must return Err on HTTP 500 instead of silently reporting 0 imported.
        assert!(core.tracker_import_library(TrackerService::Trakt).await.is_err());

        // 3. HTTP 401 on MAL scrobble marks refused = true and emits TrackersChanged.
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Mal,
                    account_id: "99".into(),
                    account_name: "AshMAL".into(),
                    access_token: "MAL_REVOKED".into(),
                    refresh_token: Some("MAL_RT".into()),
                    expires_at_ms: now + 3_600_000,
                    refused: false,
                },
            )
            .unwrap();
        let events_before = sink.0.load(Ordering::SeqCst);
        let _ = core
            .trackers_scrobble(ScrobblePayload {
                kind: "series".into(),
                meta_id: "tt0000901".into(),
                title: "Split Cour Show".into(),
                season: Some(3),
                episode: Some(17),
                progress_pct: 90.0,
                action: ScrobbleAction::Stop,
            })
            .await;
        assert!(core.trackers.load_link(TrackerService::Mal, "local").unwrap().refused);
        assert!(sink.0.load(Ordering::SeqCst) > events_before);

        // 4. Unrecoverable 400 refresh failure marks refused = true and returns Err.
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Mal,
                    account_id: "99".into(),
                    account_name: "AshMAL".into(),
                    access_token: "MAL_OLD".into(),
                    refresh_token: Some("MAL_BAD_RT".into()),
                    expires_at_ms: now.saturating_sub(1000),
                    refused: false,
                },
            )
            .unwrap();
        let events_before_refresh = sink.0.load(Ordering::SeqCst);
        assert!(core.tracker_import_library(TrackerService::Mal).await.is_err());
        assert!(core.trackers.load_link(TrackerService::Mal, "local").unwrap().refused);
        assert!(sink.0.load(Ordering::SeqCst) > events_before_refresh);
    }

    #[tokio::test]
    async fn singleflights_concurrent_refresh_cas_refused_and_falls_back_null_anilist_titles() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        use crate::core::tests::MemSecrets;
        use crate::platform::{NoopEventSink, PlatformPaths};

        let refresh_hits = Arc::new(AtomicUsize::new(0));
        let refresh_hits_srv = refresh_hits.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let rh = refresh_hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                    let (method, path) = (parts.next().unwrap_or("GET"), parts.next().unwrap_or("/"));
                    let (status, body) = match (method, path) {
                        ("POST", "/oauth/token") => {
                            let call = rh.fetch_add(1, Ordering::SeqCst);
                            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                            if call == 0 {
                                // Single-use refresh token succeeds once, and sends huge expires_in (CORE-22).
                                (
                                    200,
                                    json!({
                                        "access_token": "ROTATED_TRAKT_TOK",
                                        "refresh_token": "ROTATED_TRAKT_RT",
                                        "expires_in": u64::MAX
                                    })
                                    .to_string(),
                                )
                            } else {
                                (400, json!({ "error": "invalid_grant" }).to_string())
                            }
                        }
                        ("POST", "/anilist") => (
                            200,
                            json!({
                                "data": {
                                    "MediaListCollection": {
                                        "lists": [{
                                            "entries": [
                                                { "media": { "id": 1001, "title": { "english": null, "romaji": "Sousou no Frieren", "native": "葬送のフリーレン" } } },
                                                { "media": { "id": 1002, "title": { "english": "   ", "romaji": null, "native": "進撃の巨人" } } }
                                            ]
                                        }]
                                    }
                                }
                            })
                            .to_string(),
                        ),
                        _ => (404, "{}".into()),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                });
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let secrets = Arc::new(MemSecrets::default());
        let core = AppCore::open(
            PlatformPaths::under(dir.path().to_path_buf()),
            ArcSecretStore::new(secrets),
            Arc::new(NoopEventSink),
        )
        .unwrap();
        *core.trackers.base_override.locked() = Some(base);
        core.configure_trackers(TrackerClientIds {
            trakt: "a".repeat(64),
            simkl: "simkl_client_id_123456".into(),
            anilist: "12345".into(),
            mal: "malclient123456".into(),
        });

        // 1. CORE-12: Two concurrent refreshes on an expired single-use refresh token MUST execute
        //    only 1 HTTP refresh call and both receive the rotated token without marking refused.
        let stale_link = StoredTrackerLink {
            service: TrackerService::Trakt,
            account_id: "u1".into(),
            account_name: "Ash".into(),
            access_token: "EXPIRED_TOK".into(),
            refresh_token: Some("SINGLE_USE_RT".into()),
            expires_at_ms: now_ms().saturating_sub(5000),
            refused: false,
        };
        core.trackers.save_link("local", &stale_link).unwrap();

        let (r1, r2) = tokio::join!(
            core.ensure_fresh_tracker_link(TrackerService::Trakt, "local", true),
            core.ensure_fresh_tracker_link(TrackerService::Trakt, "local", true),
        );
        let l1 = r1.unwrap().unwrap();
        let l2 = r2.unwrap().unwrap();
        assert_eq!(l1.access_token, "ROTATED_TRAKT_TOK");
        assert_eq!(l2.access_token, "ROTATED_TRAKT_TOK");
        assert_eq!(refresh_hits.load(Ordering::SeqCst), 1, "concurrent refresh must singleflight");

        // 2. CORE-12 CAS: stale caller calling mark_tracker_refused with EXPIRED_TOK MUST NOT
        //    mark the newly rotated ROTATED_TRAKT_TOK refused!
        core.mark_tracker_refused("local", &stale_link);
        let after = core.trackers.load_link(TrackerService::Trakt, "local").unwrap();
        assert_eq!(after.access_token, "ROTATED_TRAKT_TOK");
        assert!(!after.refused, "stale token refusal must not clobber rotated token");

        // 3. CORE-20: AniList import with `"english": null` falls back to `romaji`, and whitespace
        //    english + null romaji falls back to `native`.
        core.trackers
            .save_link(
                "local",
                &StoredTrackerLink {
                    service: TrackerService::Anilist,
                    account_id: "42".into(),
                    account_name: "AshAL".into(),
                    access_token: "AL_TOK".into(),
                    refresh_token: None,
                    expires_at_ms: now_ms() + 3_600_000,
                    refused: false,
                },
            )
            .unwrap();
        let imported = core.tracker_import_library(TrackerService::Anilist).await.unwrap();
        assert_eq!(imported.imported, 2);
        let lib = core.library();
        assert_eq!(lib.iter().find(|i| i.id == "anilist:1001").unwrap().name, "Sousou no Frieren");
        assert_eq!(lib.iter().find(|i| i.id == "anilist:1002").unwrap().name, "進撃の巨人");
    }
}
