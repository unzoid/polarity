//! Watch-history & list trackers (Trakt, Simkl, AniList, MyAnimeList):
//! OAuth flows (Device Code + `ASWebAuthenticationSession` Authorization Code / PKCE / Implicit),
//! Keychain-backed token storage per active space, scrobbling, ratings, and library import.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use polar_anime::AnimeKey;
use polar_library::keychain::Chunked;
use polar_library::LibraryItem;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::core::{AppCore, AppError};
use crate::locks::Locked;
use crate::platform::{AppEvent, ArcSecretStore};

const MAX_KEYCHAIN_CHUNK: usize = 3500;
const TRACKER_KEY_PREFIX: &str = "polar.tracker.";
const MAL_VERIFIER_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
const ANILIST_TOKEN_LIFE_MS: u64 = 365 * 24 * 60 * 60 * 1000;
const MAL_REFRESH_LIFE_MS: u64 = 30 * 24 * 60 * 60 * 1000;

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

pub struct TrackerManager {
    secrets: Chunked<ArcSecretStore>,
    http: reqwest::Client,
    client_ids: Mutex<TrackerClientIds>,
    pending_oauth: Mutex<HashMap<TrackerService, PendingOAuth>>,
    trakt_base: String,
    simkl_base: String,
    anilist_base: String,
    mal_api_base: String,
    mal_token_url: String,
}

impl TrackerManager {
    pub fn new(raw_secrets: ArcSecretStore, http: reqwest::Client) -> Self {
        Self {
            secrets: Chunked::new(raw_secrets, MAX_KEYCHAIN_CHUNK),
            http,
            client_ids: Mutex::new(TrackerClientIds::default()),
            pending_oauth: Mutex::new(HashMap::new()),
            trakt_base: "https://api.trakt.tv".into(),
            simkl_base: "https://api.simkl.com".into(),
            anilist_base: "https://graphql.anilist.co".into(),
            mal_api_base: "https://api.myanimelist.net/v2".into(),
            mal_token_url: "https://myanimelist.net/v1/oauth2/token".into(),
        }
    }

    pub fn configure(&self, ids: TrackerClientIds) {
        *self.client_ids.locked() = ids;
    }

    fn key(service: TrackerService, space: &str) -> String {
        format!("{TRACKER_KEY_PREFIX}{}.{space}", service.as_str())
    }

    fn load_link(&self, service: TrackerService, space: &str) -> Option<StoredTrackerLink> {
        let bytes = self.secrets.get(&Self::key(service, space)).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    fn save_link(&self, space: &str, link: &StoredTrackerLink) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(link).map_err(|e| AppError::Storage(e.to_string()))?;
        self.secrets.set(&Self::key(link.service, space), &bytes).map_err(|e| AppError::Storage(e.to_string()))
    }

    fn delete_link(&self, service: TrackerService, space: &str) {
        let _ = self.secrets.delete(&Self::key(service, space));
    }

    fn is_configured(&self, service: TrackerService) -> bool {
        let ids = self.client_ids.locked();
        match service {
            TrackerService::Trakt => is_trakt_client_id(&ids.trakt),
            TrackerService::Simkl => is_simkl_client_id(&ids.simkl),
            TrackerService::Anilist => is_anilist_client_id(&ids.anilist),
            TrackerService::Mal => is_mal_client_id(&ids.mal),
        }
    }

    fn client_id(&self, service: TrackerService) -> Result<String, AppError> {
        let ids = self.client_ids.locked();
        let val = match service {
            TrackerService::Trakt => ids.trakt.trim().to_owned(),
            TrackerService::Simkl => ids.simkl.trim().to_owned(),
            TrackerService::Anilist => ids.anilist.trim().to_owned(),
            TrackerService::Mal => ids.mal.trim().to_owned(),
        };
        if val.is_empty() {
            return Err(AppError::Invalid(format!(
                "{} sign-in is not configured in this build.",
                service.display_name()
            )));
        }
        Ok(val)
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
    let mut token = s.to_owned();
    let mut expires_in_ms: Option<u64> = None;
    if let Some(idx) = s.find('#') {
        let frag = &s[idx + 1..];
        let mut found = None;
        for (k, v) in url::form_urlencoded::parse(frag.as_bytes()) {
            if k == "access_token" {
                found = Some(v.into_owned());
            } else if k == "expires_in" {
                if let Ok(secs) = v.parse::<u64>() {
                    if secs > 0 {
                        expires_in_ms = Some(secs.saturating_mul(1000));
                    }
                }
            }
        }
        token = found?;
    } else if s.contains("access_token=") {
        let qs = s.split_once('?').map(|(_, q)| q).unwrap_or(s);
        let mut found = None;
        for (k, v) in url::form_urlencoded::parse(qs.as_bytes()) {
            if k == "access_token" {
                found = Some(v.into_owned());
            } else if k == "expires_in" {
                if let Ok(secs) = v.parse::<u64>() {
                    if secs > 0 {
                        expires_in_ms = Some(secs.saturating_mul(1000));
                    }
                }
            }
        }
        token = found?;
    }
    if token.len() > 4096 || !is_jwt(&token) {
        return None;
    }
    let exp_ms = expires_in_ms
        .map(|d| now_ms.saturating_add(d))
        .or_else(|| jwt_expiry_ms(&token))
        .unwrap_or_else(|| now_ms.saturating_add(ANILIST_TOKEN_LIFE_MS));
    if exp_ms <= now_ms {
        return None;
    }
    Some((token, exp_ms))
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

/// Extracts `code` from a callback URL (`...?code=...&state=...`) or bare authorization code,
/// checking `state` when present.
pub fn read_oauth_code(text: &str, expected_state: &str) -> Option<String> {
    let s = text.trim();
    if s.is_empty() || s.len() > 8192 {
        return None;
    }
    if !s.contains("code=") {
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
    if let Some(said) = state {
        if !expected_state.is_empty() && said != expected_state {
            return None;
        }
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

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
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

    pub async fn tracker_unlink(&self, service: TrackerService) -> Result<(), AppError> {
        let space = self.account.active_space();
        if let Some(link) = self.trackers.load_link(service, &space) {
            if let Ok(cid) = self.trackers.client_id(service) {
                match service {
                    TrackerService::Trakt => {
                        let _ = self
                            .trackers
                            .http
                            .post(format!("{}/oauth/revoke", self.trackers.trakt_base))
                            .header("trakt-api-version", "2")
                            .header("trakt-api-key", &cid)
                            .json(&json!({ "token": link.access_token, "client_id": cid }))
                            .send()
                            .await;
                    }
                    TrackerService::Simkl => {
                        if let Some(rt) = &link.refresh_token {
                            let _ = self
                                .trackers
                                .http
                                .post(format!("{}/oauth2/revoke", self.trackers.simkl_base))
                                .form(&[("client_id", cid.as_str()), ("token", rt.as_str())])
                                .send()
                                .await;
                        }
                    }
                    TrackerService::Anilist | TrackerService::Mal => {}
                }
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
        match service {
            TrackerService::Trakt => {
                let resp = self
                    .trackers
                    .http
                    .post(format!("{}/oauth/device/code", self.trackers.trakt_base))
                    .header("trakt-api-version", "2")
                    .header("trakt-api-key", &cid)
                    .json(&json!({ "client_id": cid }))
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                if !resp.status().is_success() {
                    return Err(AppError::Network(format!("Trakt answered {}", resp.status().as_u16())));
                }
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let device_code = body.get("device_code").and_then(Value::as_str).unwrap_or("").to_owned();
                let user_code = body.get("user_code").and_then(Value::as_str).unwrap_or("").to_owned();
                if device_code.is_empty() || user_code.is_empty() {
                    return Err(AppError::Network("Trakt didn't return a device code.".into()));
                }
                let verification_url = body
                    .get("verification_url")
                    .and_then(Value::as_str)
                    .filter(|u| u.starts_with("https://trakt.tv/") || u.starts_with("https://www.trakt.tv/"))
                    .unwrap_or("https://trakt.tv/activate")
                    .to_owned();
                let expires_in = body.get("expires_in").and_then(Value::as_u64).unwrap_or(600).clamp(1, 1800);
                let interval = body.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(1, 30);
                Ok(TrackerDeviceCode {
                    service,
                    device_code,
                    user_code,
                    verification_url,
                    complete_url: None,
                    expires_at_ms: now.saturating_add(expires_in * 1000),
                    interval_ms: interval * 1000,
                })
            }
            TrackerService::Simkl => {
                let url = format!(
                    "{}/oauth2/device?client_id={}&app-name=polarity&app-version={}",
                    self.trackers.simkl_base,
                    urlencoding::encode(&cid),
                    env!("CARGO_PKG_VERSION")
                );
                let resp = self
                    .trackers
                    .http
                    .post(url)
                    .form(&[("client_id", cid.as_str()), ("scope", "media:read media:write")])
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                if !resp.status().is_success() {
                    return Err(AppError::Network(format!("Simkl answered {}", resp.status().as_u16())));
                }
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let device_code = body.get("device_code").and_then(Value::as_str).unwrap_or("").to_owned();
                let user_code = body.get("user_code").and_then(Value::as_str).unwrap_or("").to_owned();
                if device_code.is_empty() || user_code.is_empty() {
                    return Err(AppError::Network("Simkl didn't return a device code.".into()));
                }
                let verification_url = body
                    .get("verification_uri")
                    .and_then(Value::as_str)
                    .filter(|u| u.starts_with("https://simkl.com/") || u.starts_with("https://www.simkl.com/"))
                    .unwrap_or("https://simkl.com/pin")
                    .to_owned();
                let complete_url = body
                    .get("verification_uri_complete")
                    .and_then(Value::as_str)
                    .filter(|u| u.starts_with("https://simkl.com/") || u.starts_with("https://www.simkl.com/"))
                    .map(str::to_owned);
                let expires_in = body.get("expires_in").and_then(Value::as_u64).unwrap_or(900).clamp(1, 1800);
                let interval = body.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(5, 30);
                Ok(TrackerDeviceCode {
                    service,
                    device_code,
                    user_code,
                    verification_url,
                    complete_url,
                    expires_at_ms: now.saturating_add(expires_in * 1000),
                    interval_ms: interval * 1000,
                })
            }
            _ => Err(AppError::Invalid("This service uses browser OAuth instead of device codes.".into())),
        }
    }

    /// Polls a Trakt or Simkl device-code flow once; persists the link in Keychain when allowed.
    pub async fn tracker_poll_device_sign_in(
        &self,
        service: TrackerService,
        device_code: &str,
    ) -> Result<TrackerDevicePoll, AppError> {
        let cid = self.trackers.client_id(service)?;
        let now = now_ms();
        match service {
            TrackerService::Trakt => {
                let resp = self
                    .trackers
                    .http
                    .post(format!("{}/oauth/device/token", self.trackers.trakt_base))
                    .header("trakt-api-version", "2")
                    .header("trakt-api-key", &cid)
                    .json(&json!({ "code": device_code, "client_id": cid }))
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let status = resp.status().as_u16();
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                match status {
                    200 => {
                        let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
                        let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
                        let life = body
                            .get("expires_in")
                            .and_then(Value::as_u64)
                            .unwrap_or(7 * 86_400)
                            .clamp(60, 365 * 86_400);
                        if token.is_empty() {
                            return Ok(TrackerDevicePoll::Invalid);
                        }
                        let (slug, name) = self.fetch_trakt_viewer(&cid, &token).await?;
                        let space = self.account.active_space();
                        self.trackers.save_link(
                            &space,
                            &StoredTrackerLink {
                                service: TrackerService::Trakt,
                                account_id: slug,
                                account_name: name.clone(),
                                access_token: token,
                                refresh_token: refresh,
                                expires_at_ms: now.saturating_add(life * 1000),
                                refused: false,
                            },
                        )?;
                        self.events.emit(AppEvent::TrackersChanged);
                        Ok(TrackerDevicePoll::Allowed { account_name: name })
                    }
                    400 => Ok(TrackerDevicePoll::Waiting { slower: false }),
                    429 => Ok(TrackerDevicePoll::Waiting { slower: true }),
                    410 => Ok(TrackerDevicePoll::Expired),
                    418 => Ok(TrackerDevicePoll::Denied),
                    s if s >= 500 => Ok(TrackerDevicePoll::Waiting { slower: false }),
                    _ => Ok(TrackerDevicePoll::Invalid),
                }
            }
            TrackerService::Simkl => {
                let url = format!(
                    "{}/oauth2/token?client_id={}&app-name=polarity&app-version={}",
                    self.trackers.simkl_base,
                    urlencoding::encode(&cid),
                    env!("CARGO_PKG_VERSION")
                );
                let resp = self
                    .trackers
                    .http
                    .post(url)
                    .form(&[
                        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                        ("client_id", cid.as_str()),
                        ("device_code", device_code),
                    ])
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let status = resp.status().as_u16();
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                if status == 200 {
                    let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
                    let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
                    let life =
                        body.get("expires_in").and_then(Value::as_u64).unwrap_or(7 * 86_400).clamp(60, 365 * 86_400);
                    if token.is_empty() {
                        return Ok(TrackerDevicePoll::Invalid);
                    }
                    let (account_id, name) = self.fetch_simkl_viewer(&cid, &token).await?;
                    let space = self.account.active_space();
                    self.trackers.save_link(
                        &space,
                        &StoredTrackerLink {
                            service: TrackerService::Simkl,
                            account_id,
                            account_name: name.clone(),
                            access_token: token,
                            refresh_token: refresh,
                            expires_at_ms: now.saturating_add(life * 1000),
                            refused: false,
                        },
                    )?;
                    self.events.emit(AppEvent::TrackersChanged);
                    return Ok(TrackerDevicePoll::Allowed { account_name: name });
                }
                match body.get("error").and_then(Value::as_str).unwrap_or("") {
                    "authorization_pending" => Ok(TrackerDevicePoll::Waiting { slower: false }),
                    "slow_down" => Ok(TrackerDevicePoll::Waiting { slower: true }),
                    "expired_token" => Ok(TrackerDevicePoll::Expired),
                    _ if status >= 500 => Ok(TrackerDevicePoll::Waiting { slower: false }),
                    _ => Ok(TrackerDevicePoll::Invalid),
                }
            }
            _ => Err(AppError::Invalid("Not a device-code service.".into())),
        }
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

        let (authorize_url, verifier) = match service {
            TrackerService::Anilist => (
                format!(
                    "https://anilist.co/api/v2/oauth/authorize?client_id={}&response_type=token",
                    urlencoding::encode(&cid)
                ),
                None,
            ),
            TrackerService::Mal => {
                let verifier = random_pkce(96);
                let url = format!(
                    "https://myanimelist.net/v1/oauth2/authorize?response_type=code&client_id={}&code_challenge={}&code_challenge_method=plain&state={}&redirect_uri={}",
                    urlencoding::encode(&cid),
                    urlencoding::encode(&verifier),
                    urlencoding::encode(&state),
                    urlencoding::encode(&redirect),
                );
                (url, Some(verifier))
            }
            TrackerService::Trakt => {
                let url = format!(
                    "https://trakt.tv/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&state={}",
                    urlencoding::encode(&cid),
                    urlencoding::encode(&redirect),
                    urlencoding::encode(&state),
                );
                (url, None)
            }
            TrackerService::Simkl => {
                let url = format!(
                    "https://simkl.com/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&state={}",
                    urlencoding::encode(&cid),
                    urlencoding::encode(&redirect),
                    urlencoding::encode(&state),
                );
                (url, None)
            }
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
        match service {
            TrackerService::Anilist => {
                let (token, expires_at_ms) = read_anilist_sign_in(callback_or_token, now)
                    .ok_or_else(|| AppError::Invalid("Paste a valid AniList sign-in link or token.".into()))?;
                let (uid, name) = self.fetch_anilist_viewer(&token).await?;
                self.trackers.save_link(
                    &space,
                    &StoredTrackerLink {
                        service,
                        account_id: uid,
                        account_name: name.clone(),
                        access_token: token,
                        refresh_token: None,
                        expires_at_ms,
                        refused: false,
                    },
                )?;
                self.events.emit(AppEvent::TrackersChanged);
                Ok(TrackerStatus {
                    service,
                    configured: self.trackers.is_configured(service),
                    linked: true,
                    account_name: Some(name),
                    refused: false,
                })
            }
            TrackerService::Mal => {
                let cid = self.trackers.client_id(service)?;
                let pending = self
                    .trackers
                    .pending_oauth
                    .locked()
                    .get(&service)
                    .cloned()
                    .ok_or_else(|| AppError::Invalid("Start MyAnimeList sign-in first.".into()))?;
                let code = read_oauth_code(callback_or_token, &pending.state).ok_or_else(|| {
                    AppError::Invalid("Callback URL did not contain a valid MyAnimeList code.".into())
                })?;
                let verifier = pending.verifier.unwrap_or_default();
                let form = vec![
                    ("client_id".into(), cid),
                    ("grant_type".into(), "authorization_code".into()),
                    ("code".into(), code),
                    ("code_verifier".into(), verifier),
                    ("redirect_uri".into(), pending.redirect_uri),
                ];
                if let Some(why) = mal_token_refusal(&form) {
                    return Err(AppError::Invalid(why.into()));
                }
                let resp = self
                    .trackers
                    .http
                    .post(&self.trackers.mal_token_url)
                    .form(&form)
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                if !resp.status().is_success() {
                    return Err(AppError::Network(format!("MyAnimeList answered {}", resp.status().as_u16())));
                }
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
                let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
                let life = body.get("expires_in").and_then(Value::as_u64).unwrap_or(3600).max(60);
                if token.is_empty() {
                    return Err(AppError::Network("MyAnimeList did not return an access token.".into()));
                }
                let (uid, name) = self.fetch_mal_viewer(&token).await?;
                self.trackers.pending_oauth.locked().remove(&service);
                self.trackers.save_link(
                    &space,
                    &StoredTrackerLink {
                        service,
                        account_id: uid,
                        account_name: name.clone(),
                        access_token: token,
                        refresh_token: refresh,
                        expires_at_ms: now.saturating_add(life * 1000).min(now.saturating_add(MAL_REFRESH_LIFE_MS)),
                        refused: false,
                    },
                )?;
                self.events.emit(AppEvent::TrackersChanged);
                Ok(TrackerStatus { service, configured: true, linked: true, account_name: Some(name), refused: false })
            }
            TrackerService::Trakt => {
                let cid = self.trackers.client_id(service)?;
                let pending = self
                    .trackers
                    .pending_oauth
                    .locked()
                    .get(&service)
                    .cloned()
                    .ok_or_else(|| AppError::Invalid("Start Trakt sign-in first.".into()))?;
                let code = read_oauth_code(callback_or_token, &pending.state)
                    .ok_or_else(|| AppError::Invalid("Callback URL did not contain a valid Trakt code.".into()))?;
                let resp = self
                    .trackers
                    .http
                    .post(format!("{}/oauth/token", self.trackers.trakt_base))
                    .header("trakt-api-version", "2")
                    .header("trakt-api-key", &cid)
                    .json(&json!({
                        "code": code,
                        "client_id": cid,
                        "redirect_uri": pending.redirect_uri,
                        "grant_type": "authorization_code"
                    }))
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                if !resp.status().is_success() {
                    return Err(AppError::Network(format!("Trakt answered {}", resp.status().as_u16())));
                }
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
                let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
                let life = body.get("expires_in").and_then(Value::as_u64).unwrap_or(7 * 86_400);
                let (slug, name) = self.fetch_trakt_viewer(&cid, &token).await?;
                self.trackers.pending_oauth.locked().remove(&service);
                self.trackers.save_link(
                    &space,
                    &StoredTrackerLink {
                        service,
                        account_id: slug,
                        account_name: name.clone(),
                        access_token: token,
                        refresh_token: refresh,
                        expires_at_ms: now.saturating_add(life * 1000),
                        refused: false,
                    },
                )?;
                self.events.emit(AppEvent::TrackersChanged);
                Ok(TrackerStatus { service, configured: true, linked: true, account_name: Some(name), refused: false })
            }
            TrackerService::Simkl => {
                let cid = self.trackers.client_id(service)?;
                let pending = self
                    .trackers
                    .pending_oauth
                    .locked()
                    .get(&service)
                    .cloned()
                    .ok_or_else(|| AppError::Invalid("Start Simkl sign-in first.".into()))?;
                let code = read_oauth_code(callback_or_token, &pending.state)
                    .ok_or_else(|| AppError::Invalid("Callback URL did not contain a valid Simkl code.".into()))?;
                let resp = self
                    .trackers
                    .http
                    .post(format!("{}/oauth/token", self.trackers.simkl_base))
                    .json(&json!({
                        "code": code,
                        "client_id": cid,
                        "redirect_uri": pending.redirect_uri,
                        "grant_type": "authorization_code"
                    }))
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                if !resp.status().is_success() {
                    return Err(AppError::Network(format!("Simkl answered {}", resp.status().as_u16())));
                }
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                let token = body.get("access_token").and_then(Value::as_str).unwrap_or("").to_owned();
                let refresh = body.get("refresh_token").and_then(Value::as_str).map(str::to_owned);
                let life = body.get("expires_in").and_then(Value::as_u64).unwrap_or(7 * 86_400);
                let (uid, name) = self.fetch_simkl_viewer(&cid, &token).await?;
                self.trackers.pending_oauth.locked().remove(&service);
                self.trackers.save_link(
                    &space,
                    &StoredTrackerLink {
                        service,
                        account_id: uid,
                        account_name: name.clone(),
                        access_token: token,
                        refresh_token: refresh,
                        expires_at_ms: now.saturating_add(life * 1000),
                        refused: false,
                    },
                )?;
                self.events.emit(AppEvent::TrackersChanged);
                Ok(TrackerStatus { service, configured: true, linked: true, account_name: Some(name), refused: false })
            }
        }
    }

    /// Dispatches a playback scrobble (`start` / `pause` / `stop`) to every linked tracker.
    pub async fn trackers_scrobble(&self, payload: ScrobblePayload) -> u32 {
        let space = self.account.active_space();
        let pct = payload.progress_pct.clamp(0.0, 100.0);
        let mut sent = 0u32;

        // 1. Trakt scrobble
        if let Some(link) = self.trackers.load_link(TrackerService::Trakt, &space) {
            if !link.refused {
                if let Ok(cid) = self.trackers.client_id(TrackerService::Trakt) {
                    if let Some(body) = build_trakt_simkl_scrobble_body(&payload, pct) {
                        let path = match payload.action {
                            ScrobbleAction::Start => "/scrobble/start",
                            ScrobbleAction::Pause => "/scrobble/pause",
                            ScrobbleAction::Stop => "/scrobble/stop",
                        };
                        let ok = self
                            .trackers
                            .http
                            .post(format!("{}{path}", self.trackers.trakt_base))
                            .header("trakt-api-version", "2")
                            .header("trakt-api-key", &cid)
                            .bearer_auth(&link.access_token)
                            .json(&body)
                            .send()
                            .await
                            .is_ok_and(|r| r.status().is_success());
                        if ok {
                            sent += 1;
                        }
                    }
                }
            }
        }

        // 2. Simkl scrobble
        if let Some(link) = self.trackers.load_link(TrackerService::Simkl, &space) {
            if !link.refused {
                if let Ok(cid) = self.trackers.client_id(TrackerService::Simkl) {
                    if let Some(body) = build_trakt_simkl_scrobble_body(&payload, pct) {
                        let path = match payload.action {
                            ScrobbleAction::Start => "/scrobble/start",
                            ScrobbleAction::Pause => "/scrobble/pause",
                            ScrobbleAction::Stop => "/scrobble/stop",
                        };
                        let url = format!(
                            "{}{path}?client_id={}&app-name=polarity&app-version={}",
                            self.trackers.simkl_base,
                            urlencoding::encode(&cid),
                            env!("CARGO_PKG_VERSION")
                        );
                        let ok = self
                            .trackers
                            .http
                            .post(url)
                            .bearer_auth(&link.access_token)
                            .json(&body)
                            .send()
                            .await
                            .is_ok_and(|r| r.status().is_success());
                        if ok {
                            sent += 1;
                        }
                    }
                }
            }
        }

        // 3. AniList & MyAnimeList episode progress (on >= 80% completion)
        if pct >= 80.0 {
            if let Some((anilist_id, mal_id)) = self.resolve_anime_ids(&payload.meta_id).await {
                let ep_num = payload.episode.unwrap_or(1);
                if let Some(aid) = anilist_id {
                    if let Some(link) = self.trackers.load_link(TrackerService::Anilist, &space) {
                        if !link.refused {
                            let mutation = "mutation($mediaId:Int,$progress:Int,$status:MediaListStatus){SaveMediaListEntry(mediaId:$mediaId,progress:$progress,status:$status){id progress}}";
                            let ok = self
                                .trackers
                                .http
                                .post(&self.trackers.anilist_base)
                                .bearer_auth(&link.access_token)
                                .json(&json!({
                                    "query": mutation,
                                    "variables": { "mediaId": aid, "progress": ep_num, "status": "CURRENT" }
                                }))
                                .send()
                                .await
                                .is_ok_and(|r| r.status().is_success());
                            if ok {
                                sent += 1;
                            }
                        }
                    }
                }
                if let Some(mid) = mal_id {
                    if let Some(link) = self.trackers.load_link(TrackerService::Mal, &space) {
                        if !link.refused {
                            let path = format!("anime/{mid}/my_list_status");
                            let form = vec![
                                ("status".into(), "watching".into()),
                                ("num_watched_episodes".into(), ep_num.to_string()),
                            ];
                            if mal_refusal("PATCH", &path, &[], &form).is_none() {
                                let ok = self
                                    .trackers
                                    .http
                                    .patch(format!("{}/{path}", self.trackers.mal_api_base))
                                    .bearer_auth(&link.access_token)
                                    .form(&form)
                                    .send()
                                    .await
                                    .is_ok_and(|r| r.status().is_success());
                                if ok {
                                    sent += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        sent
    }

    /// Sends a 1–10 rating for a title to all linked trackers that support it.
    pub async fn trackers_rate(&self, kind: &str, meta_id: &str, score_10: u8) -> u32 {
        let score = score_10.clamp(1, 10);
        let space = self.account.active_space();
        let mut sent = 0u32;

        if let Some(imdb) = imdb_only(meta_id) {
            let body = if kind == "series" {
                json!({ "shows": [{ "rating": score, "ids": { "imdb": imdb } }] })
            } else {
                json!({ "movies": [{ "rating": score, "ids": { "imdb": imdb } }] })
            };
            if let Some(link) = self.trackers.load_link(TrackerService::Trakt, &space) {
                if let Ok(cid) = self.trackers.client_id(TrackerService::Trakt) {
                    if self
                        .trackers
                        .http
                        .post(format!("{}/sync/ratings", self.trackers.trakt_base))
                        .header("trakt-api-version", "2")
                        .header("trakt-api-key", &cid)
                        .bearer_auth(&link.access_token)
                        .json(&body)
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success())
                    {
                        sent += 1;
                    }
                }
            }
            if let Some(link) = self.trackers.load_link(TrackerService::Simkl, &space) {
                if let Ok(cid) = self.trackers.client_id(TrackerService::Simkl) {
                    let url = format!(
                        "{}/sync/ratings?client_id={}&app-name=polarity&app-version={}",
                        self.trackers.simkl_base,
                        urlencoding::encode(&cid),
                        env!("CARGO_PKG_VERSION")
                    );
                    if self
                        .trackers
                        .http
                        .post(url)
                        .bearer_auth(&link.access_token)
                        .json(&body)
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success())
                    {
                        sent += 1;
                    }
                }
            }
        }

        if let Some((anilist_id, mal_id)) = self.resolve_anime_ids(meta_id).await {
            if let Some(aid) = anilist_id {
                if let Some(link) = self.trackers.load_link(TrackerService::Anilist, &space) {
                    let mutation =
                        "mutation($mediaId:Int,$score:Float){SaveMediaListEntry(mediaId:$mediaId,score:$score){id}}";
                    if self
                        .trackers
                        .http
                        .post(&self.trackers.anilist_base)
                        .bearer_auth(&link.access_token)
                        .json(&json!({ "query": mutation, "variables": { "mediaId": aid, "score": score as f64 } }))
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success())
                    {
                        sent += 1;
                    }
                }
            }
            if let Some(mid) = mal_id {
                if let Some(link) = self.trackers.load_link(TrackerService::Mal, &space) {
                    let path = format!("anime/{mid}/my_list_status");
                    let form = vec![("score".into(), score.to_string())];
                    if mal_refusal("PATCH", &path, &[], &form).is_none()
                        && self
                            .trackers
                            .http
                            .patch(format!("{}/{path}", self.trackers.mal_api_base))
                            .bearer_auth(&link.access_token)
                            .form(&form)
                            .send()
                            .await
                            .is_ok_and(|r| r.status().is_success())
                    {
                        sent += 1;
                    }
                }
            }
        }
        sent
    }

    /// Imports watchlist / library items from a linked tracker into the local library.
    pub async fn tracker_import_library(&self, service: TrackerService) -> Result<TrackerImportSummary, AppError> {
        let space = self.account.active_space();
        let link = self
            .trackers
            .load_link(service, &space)
            .ok_or_else(|| AppError::Invalid(format!("{} is not linked.", service.display_name())))?;
        let mut items: Vec<LibraryItem> = Vec::new();
        let now = now_ms();

        match service {
            TrackerService::Trakt => {
                let cid = self.trackers.client_id(service)?;
                let resp = self
                    .trackers
                    .http
                    .get(format!("{}/sync/watchlist", self.trackers.trakt_base))
                    .header("trakt-api-version", "2")
                    .header("trakt-api-key", &cid)
                    .bearer_auth(&link.access_token)
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let rows: Value = resp.json().await.unwrap_or(Value::Null);
                if let Some(arr) = rows.as_array() {
                    for row in arr {
                        let (kind, node) = if let Some(m) = row.get("movie") {
                            ("movie", m)
                        } else if let Some(s) = row.get("show") {
                            ("series", s)
                        } else {
                            continue;
                        };
                        if let Some(imdb) = node.get("ids").and_then(|i| i.get("imdb")).and_then(Value::as_str) {
                            let name = node.get("title").and_then(Value::as_str).unwrap_or(imdb).to_owned();
                            items.push(LibraryItem {
                                id: imdb.to_owned(),
                                ty: kind.to_owned(),
                                name,
                                poster: None,
                                added_at: now,
                                updated_at: now,
                            });
                        }
                    }
                }
            }
            TrackerService::Simkl => {
                let cid = self.trackers.client_id(service)?;
                let url = format!(
                    "{}/sync/all-items?client_id={}&app-name=polarity&app-version={}",
                    self.trackers.simkl_base,
                    urlencoding::encode(&cid),
                    env!("CARGO_PKG_VERSION")
                );
                let resp = self
                    .trackers
                    .http
                    .get(url)
                    .bearer_auth(&link.access_token)
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                for (field, kind) in [("movies", "movie"), ("shows", "series"), ("anime", "series")] {
                    if let Some(arr) = body.get(field).and_then(Value::as_array) {
                        for row in arr {
                            let node = row.get("movie").or_else(|| row.get("show")).unwrap_or(row);
                            if let Some(imdb) = node.get("ids").and_then(|i| i.get("imdb")).and_then(Value::as_str) {
                                let name = node.get("title").and_then(Value::as_str).unwrap_or(imdb).to_owned();
                                items.push(LibraryItem {
                                    id: imdb.to_owned(),
                                    ty: kind.to_owned(),
                                    name,
                                    poster: None,
                                    added_at: now,
                                    updated_at: now,
                                });
                            }
                        }
                    }
                }
            }
            TrackerService::Anilist => {
                let uid: u64 = link.account_id.parse().unwrap_or(0);
                let query = "query($userId:Int){MediaListCollection(userId:$userId,type:ANIME){lists{entries{media{id title{english romaji} coverImage{large}}}}}}";
                let resp = self
                    .trackers
                    .http
                    .post(&self.trackers.anilist_base)
                    .bearer_auth(&link.access_token)
                    .json(&json!({ "query": query, "variables": { "userId": uid } }))
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                if let Some(lists) = body.pointer("/data/MediaListCollection/lists").and_then(Value::as_array) {
                    for list in lists {
                        if let Some(entries) = list.get("entries").and_then(Value::as_array) {
                            for e in entries {
                                if let Some(m) = e.get("media") {
                                    let Some(aid) = m.get("id").and_then(Value::as_u64) else { continue };
                                    let name = m
                                        .pointer("/title/english")
                                        .and_then(Value::as_str)
                                        .or_else(|| m.pointer("/title/romaji").and_then(Value::as_str))
                                        .unwrap_or("Anime")
                                        .to_owned();
                                    let poster =
                                        m.pointer("/coverImage/large").and_then(Value::as_str).map(str::to_owned);
                                    items.push(LibraryItem {
                                        id: format!("anilist:{aid}"),
                                        ty: "series".into(),
                                        name,
                                        poster,
                                        added_at: now,
                                        updated_at: now,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            TrackerService::Mal => {
                let query = vec![("limit".into(), "100".into()), ("fields".into(), "list_status".into())];
                if let Some(why) = mal_refusal("GET", "users/@me/animelist", &query, &[]) {
                    return Err(AppError::Invalid(why.into()));
                }
                let resp = self
                    .trackers
                    .http
                    .get(format!("{}/users/@me/animelist", self.trackers.mal_api_base))
                    .bearer_auth(&link.access_token)
                    .query(&query)
                    .send()
                    .await
                    .map_err(|e| AppError::Network(e.without_url().to_string()))?;
                let body: Value = resp.json().await.unwrap_or(Value::Null);
                if let Some(arr) = body.get("data").and_then(Value::as_array) {
                    for row in arr {
                        if let Some(node) = row.get("node") {
                            let Some(mid) = node.get("id").and_then(Value::as_u64) else { continue };
                            let name = node.get("title").and_then(Value::as_str).unwrap_or("Anime").to_owned();
                            let poster = node.pointer("/main_picture/large").and_then(Value::as_str).map(str::to_owned);
                            items.push(LibraryItem {
                                id: format!("mal:{mid}"),
                                ty: "series".into(),
                                name,
                                poster,
                                added_at: now,
                                updated_at: now,
                            });
                        }
                    }
                }
            }
        }

        let mut imported = 0u32;
        for item in items {
            if !self.in_library(&item.id) && self.toggle_library(item).is_ok_and(|added| added) {
                imported += 1;
            }
        }
        Ok(TrackerImportSummary { service: Some(service), imported })
    }

    async fn resolve_anime_ids(&self, meta_id: &str) -> Option<(Option<u32>, Option<u32>)> {
        if let Some(v) = meta_id.strip_prefix("anilist:").and_then(|s| s.parse::<u32>().ok()) {
            let m = self.anime_lists.find(&AnimeKey::Anilist(v)).await;
            return Some((Some(v), m.and_then(|x| x.mal_id)));
        }
        if let Some(v) = meta_id.strip_prefix("mal:").and_then(|s| s.parse::<u32>().ok()) {
            let m = self.anime_lists.find(&AnimeKey::Mal(v)).await;
            return Some((m.and_then(|x| x.anilist_id), Some(v)));
        }
        if let Some(v) = meta_id.strip_prefix("kitsu:").and_then(|s| s.parse::<u32>().ok()) {
            let m = self.anime_lists.find(&AnimeKey::Kitsu(v)).await?;
            return Some((m.anilist_id, m.mal_id));
        }
        if meta_id.starts_with("tt") {
            let list = self.anime_lists.find_all_for_imdb(meta_id).await;
            let first = list.first()?;
            return Some((first.anilist_id, first.mal_id));
        }
        None
    }

    async fn fetch_trakt_viewer(&self, cid: &str, token: &str) -> Result<(String, String), AppError> {
        let resp = self
            .trackers
            .http
            .get(format!("{}/users/settings", self.trackers.trakt_base))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", cid)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| AppError::Network(e.without_url().to_string()))?;
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let user = body.get("user").unwrap_or(&Value::Null);
        let slug = user
            .pointer("/ids/slug")
            .and_then(Value::as_str)
            .or_else(|| user.get("username").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Network("Trakt didn't say who signed in.".into()))?
            .to_owned();
        let name = user
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| user.get("username").and_then(Value::as_str))
            .unwrap_or(&slug)
            .to_owned();
        Ok((slug, name))
    }

    async fn fetch_simkl_viewer(&self, cid: &str, token: &str) -> Result<(String, String), AppError> {
        let url = format!(
            "{}/users/settings?client_id={}&app-name=polarity&app-version={}",
            self.trackers.simkl_base,
            urlencoding::encode(cid),
            env!("CARGO_PKG_VERSION")
        );
        let resp = self
            .trackers
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| AppError::Network(e.without_url().to_string()))?;
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let account = body
            .pointer("/account/id")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::Network("Simkl didn't say who signed in.".into()))?;
        let name = body
            .pointer("/user/name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Simkl {account}"));
        Ok((account.to_string(), name))
    }

    async fn fetch_anilist_viewer(&self, token: &str) -> Result<(String, String), AppError> {
        let resp = self
            .trackers
            .http
            .post(&self.trackers.anilist_base)
            .bearer_auth(token)
            .json(&json!({ "query": "{ Viewer { id name } }" }))
            .send()
            .await
            .map_err(|e| AppError::Network(e.without_url().to_string()))?;
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let id = body
            .pointer("/data/Viewer/id")
            .and_then(Value::as_u64)
            .ok_or_else(|| AppError::Network("AniList refused the sign-in token.".into()))?;
        let name = body.pointer("/data/Viewer/name").and_then(Value::as_str).unwrap_or("AniList User").to_owned();
        Ok((id.to_string(), name))
    }

    async fn fetch_mal_viewer(&self, token: &str) -> Result<(String, String), AppError> {
        let resp = self
            .trackers
            .http
            .get(format!("{}/users/@me", self.trackers.mal_api_base))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| AppError::Network(e.without_url().to_string()))?;
        let body: Value = resp.json().await.unwrap_or(Value::Null);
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
}
