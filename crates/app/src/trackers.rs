//! Watch-history & list trackers (Trakt, Simkl, AniList, MyAnimeList):
//! OAuth flows (Device Code + `ASWebAuthenticationSession` Authorization Code / PKCE / Implicit),
//! Keychain-backed token storage per active space, scrobbling, ratings, and library import.

use std::collections::HashMap;
use std::sync::Mutex;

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
use crate::store::now as now_ms;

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
    links_cache: Mutex<HashMap<(TrackerService, String), Option<StoredTrackerLink>>>,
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
            links_cache: Mutex::new(HashMap::new()),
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

    fn save_link(&self, space: &str, link: &StoredTrackerLink) -> Result<(), AppError> {
        let bytes = serde_json::to_vec(link).map_err(|e| AppError::Storage(e.to_string()))?;
        self.secrets.set(&Self::key(link.service, space), &bytes).map_err(|e| AppError::Storage(e.to_string()))?;
        self.links_cache.locked().insert((link.service, space.to_owned()), Some(link.clone()));
        Ok(())
    }

    fn delete_link(&self, service: TrackerService, space: &str) {
        let _ = self.secrets.delete(&Self::key(service, space));
        self.links_cache.locked().insert((service, space.to_owned()), None);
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
            self.simkl_base,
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
            .request(method, format!("{}{path}", self.trakt_base))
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
                            .post(format!("{}/oauth2/revoke", self.trackers.simkl_base))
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
            expires_at_ms: now.saturating_add(expires_in * 1000),
            interval_ms: interval * 1000,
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
                now.saturating_add(life.clamp(60, 365 * 86_400) * 1000),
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
                    .send_json(service, self.trackers.http.post(&self.trackers.mal_token_url).form(&form))
                    .await?;
                let (token, refresh, life) = parse_token_body(&body, 3600);
                if token.is_empty() {
                    return Err(AppError::Network("MyAnimeList did not return an access token.".into()));
                }
                let (uid, name) = self.fetch_mal_viewer(&token).await?;
                let exp = now.saturating_add(life.max(60) * 1000).min(now.saturating_add(MAL_REFRESH_LIFE_MS));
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
                    self.trackers.http.post(format!("{}/oauth/token", self.trackers.simkl_base)).json(&payload)
                };
                let body = self.trackers.send_json(service, req).await?;
                let (token, refresh, life) = parse_token_body(&body, 7 * 86_400);
                let (uid, name) = self.fetch_device_viewer(service, &cid, &token).await?;
                (uid, name, token, refresh, now.saturating_add(life * 1000), true)
            }
        };
        let name = self.finish_tracker_link(&space, service, uid, name, token, refresh, expires_at_ms)?;
        Ok(TrackerStatus { service, configured, linked: true, account_name: Some(name), refused: false })
    }

    async fn post_trakt_and_simkl(&self, space: &str, path: &str, body: Option<&Value>, check_refused: bool) -> u32 {
        let send_one = |service: TrackerService| async move {
            let body = body?;
            let link = self.trackers.load_link(service, space).filter(|l| !check_refused || !l.refused)?;
            let cid = self.trackers.client_id(service).ok()?;
            let req = if service == TrackerService::Trakt {
                self.trackers.trakt_req(reqwest::Method::POST, path, &cid, Some(&link.access_token))
            } else {
                self.trackers.http.post(self.trackers.simkl_url(path, &cid)).bearer_auth(&link.access_token)
            };
            req.json(body).send().await.is_ok_and(|r| r.status().is_success()).then_some(1u32)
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
        let (ts, anime) = tokio::join!(self.post_trakt_and_simkl(&space, path, shared_body.as_ref(), true), async {
            if pct < 80.0 {
                return 0u32;
            }
            self.update_anime_trackers(
                    &space,
                    &payload.meta_id,
                    true,
                    "mutation($mediaId:Int,$progress:Int,$status:MediaListStatus){SaveMediaListEntry(mediaId:$mediaId,progress:$progress,status:$status){id progress}}",
                    |aid| json!({ "mediaId": aid, "progress": ep_num, "status": "CURRENT" }),
                    vec![("status".into(), "watching".into()), ("num_watched_episodes".into(), ep_num.to_string())],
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
                false,
                "mutation($mediaId:Int,$score:Float){SaveMediaListEntry(mediaId:$mediaId,score:$score){id}}",
                |aid| json!({ "mediaId": aid, "score": score as f64 }),
                vec![("score".into(), score.to_string())],
            )
        );
        ts + anime
    }

    #[allow(clippy::too_many_arguments)]
    async fn update_anime_trackers(
        &self,
        space: &str,
        meta_id: &str,
        check_refused: bool,
        mutation: &str,
        vars: impl FnOnce(u32) -> Value,
        mal_form: Vec<(String, String)>,
    ) -> u32 {
        let active = |svc| self.trackers.load_link(svc, space).filter(|l| !check_refused || !l.refused);
        let ani_link = active(TrackerService::Anilist);
        let mal_link = active(TrackerService::Mal);
        if ani_link.is_none() && mal_link.is_none() {
            return 0;
        }
        let Some((anilist_id, mal_id)) = self.resolve_anime_ids(meta_id).await else {
            return 0;
        };
        let ani_req = async {
            let (Some(aid), Some(link)) = (anilist_id, ani_link) else { return 0u32 };
            let ok = self
                .trackers
                .http
                .post(&self.trackers.anilist_base)
                .bearer_auth(&link.access_token)
                .json(&json!({ "query": mutation, "variables": vars(aid) }))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            u32::from(ok)
        };
        let mal_req = async {
            let (Some(mid), Some(link)) = (mal_id, mal_link) else { return 0u32 };
            let path = format!("anime/{mid}/my_list_status");
            if mal_refusal("PATCH", &path, &[], &mal_form).is_some() {
                return 0u32;
            }
            let ok = self
                .trackers
                .http
                .patch(format!("{}/{path}", self.trackers.mal_api_base))
                .bearer_auth(&link.access_token)
                .form(&mal_form)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            u32::from(ok)
        };
        let (a, m) = tokio::join!(ani_req, mal_req);
        a + m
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
                let (_, rows) = self.trackers.send_raw(req).await?;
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
                let (_, body) = self.trackers.send_raw(req).await?;
                for (field, kind) in [("movies", "movie"), ("shows", "series"), ("anime", "series")] {
                    for row in body.get(field).and_then(Value::as_array).into_iter().flatten() {
                        push_imdb(&mut items, row.get("movie").or_else(|| row.get("show")).unwrap_or(row), kind);
                    }
                }
            }
            TrackerService::Anilist => {
                let uid: u64 = link.account_id.parse().unwrap_or(0);
                let query = "query($userId:Int){MediaListCollection(userId:$userId,type:ANIME){lists{entries{media{id title{english romaji} coverImage{large}}}}}}";
                let req = self
                    .trackers
                    .http
                    .post(&self.trackers.anilist_base)
                    .bearer_auth(&link.access_token)
                    .json(&json!({ "query": query, "variables": { "userId": uid } }));
                let (_, body) = self.trackers.send_raw(req).await?;
                for m in body
                    .pointer("/data/MediaListCollection/lists")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .flat_map(|l| l.get("entries").and_then(Value::as_array).into_iter().flatten())
                    .filter_map(|e| e.get("media"))
                {
                    let Some(aid) = m.get("id").and_then(Value::as_u64) else { continue };
                    let name = m
                        .pointer("/title/english")
                        .or_else(|| m.pointer("/title/romaji"))
                        .and_then(Value::as_str)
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
                    .get(format!("{}/users/@me/animelist", self.trackers.mal_api_base))
                    .bearer_auth(&link.access_token)
                    .query(&query);
                let (_, body) = self.trackers.send_raw(req).await?;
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

    async fn resolve_anime_ids(&self, meta_id: &str) -> Option<(Option<u32>, Option<u32>)> {
        if let Some(v) = meta_id.strip_prefix("anilist:").and_then(|s| s.parse::<u32>().ok()) {
            return Some((Some(v), self.anime_lists.find(&AnimeKey::Anilist(v)).await.and_then(|x| x.mal_id)));
        }
        if let Some(v) = meta_id.strip_prefix("mal:").and_then(|s| s.parse::<u32>().ok()) {
            return Some((self.anime_lists.find(&AnimeKey::Mal(v)).await.and_then(|x| x.anilist_id), Some(v)));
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
            .post(&self.trackers.anilist_base)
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
        let req = self.trackers.http.get(format!("{}/users/@me", self.trackers.mal_api_base)).bearer_auth(token);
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
