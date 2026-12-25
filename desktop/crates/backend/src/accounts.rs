//! Accounts elsewhere that hear what was watched and what the user thinks of it.
//!
//! Signing in happens in the browser. It comes back to a port of this computer, where somebody waits for it.

use crate::backend::Backend;
use crate::lists::Problem;
use crate::page;
use crate::say;
use crate::words::t;
pub use polar_app::trackers::TrackerDeviceCode as Code;
pub use polar_app::trackers::TrackerService as Service;
use polar_app::trackers::{ScrobbleAction, ScrobblePayload, StoredTrackerLink, TrackerClientIds, TrackerDevicePoll};
use polar_library::keychain::Chunked;
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::io::AsyncReadExt as _;
use tokio::net::{TcpListener, TcpStream};

/// Both services only lead back to an address they were told of before: `http://localhost:47615/mal` and
/// `http://localhost:47615/anilist`.
const PORT: u16 = 47615;
/// How long somebody can take to sign in.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// A sign-in that runs out this soon is renewed.
const SOON: Duration = Duration::from_secs(10 * 60);
const MOST_BYTES: usize = 32 << 10;
/// Something others gave this app. Known when it is built, or for a try when it starts.
pub(crate) fn told(built: Option<&'static str>, name: &str) -> String {
    let tried = if cfg!(debug_assertions) { std::env::var(name).ok() } else { None };
    tried.or(built.map(str::to_owned)).unwrap_or_default()
}

fn ids() -> TrackerClientIds {
    TrackerClientIds {
        anilist: told(option_env!("POLARITY_ANILIST"), "POLARITY_ANILIST"),
        mal: told(option_env!("POLARITY_MAL"), "POLARITY_MAL"),
        trakt: told(option_env!("POLARITY_TRAKT"), "POLARITY_TRAKT"),
        simkl: told(option_env!("POLARITY_SIMKL"), "POLARITY_SIMKL"),
    }
}

/// What `service` calls this app.
pub(crate) fn id_of(service: Service) -> String {
    match service {
        Service::Trakt => told(option_env!("POLARITY_TRAKT"), "POLARITY_TRAKT"),
        Service::Simkl => told(option_env!("POLARITY_SIMKL"), "POLARITY_SIMKL"),
        Service::Anilist => told(option_env!("POLARITY_ANILIST"), "POLARITY_ANILIST"),
        Service::Mal => told(option_env!("POLARITY_MAL"), "POLARITY_MAL"),
    }
}

/// How it stands with one of the services.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub service: Service,
    /// Who is signed in.
    pub user: Option<String>,
    /// The service does not take the sign-in any more.
    pub is_over: bool,
    /// When it was asked last, in milliseconds since 1970. Never before its list was brought here once.
    pub synced: Option<u64>,
}

impl Backend {
    pub(crate) fn know_accounts(&self) {
        self.core.configure_trackers(ids());
    }

    /// The services this app can sign in to.
    pub fn accounts(&self) -> Vec<Account> {
        // The core only knows the longer ones Trakt gave out before.
        let trakt_known = !id_of(Service::Trakt).is_empty();
        let all = self
            .core
            .trackers_status()
            .into_iter()
            .filter(|status| status.configured || (status.service == Service::Trakt && trakt_known));
        let refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        let page = self.book.open_page();
        all.map(|status| Account {
            service: status.service,
            user: status.account_name,
            is_over: status.refused || refused.contains(&status.service),
            synced: page.synced.get(status.service.as_str()).copied(),
        })
        .collect()
    }

    /// Where to sign in, and who did once that is over.
    pub fn sign_in(
        self: &Arc<Self>,
        service: Service,
    ) -> anyhow::Result<(String, impl Future<Output = Result<String, String>> + Send + use<>)> {
        let path = format!("/{}", service.as_str());
        let start = self.core.tracker_start_oauth(service, Some(&format!("http://localhost:{PORT}{path}")))?;
        let (core, refused) = (self.core.clone(), self.refused.clone());
        let work = self.spawn(async move {
            let address = TcpListener::bind(("127.0.0.1", PORT))
                .await
                .map_err(|_| t("Another program is in the way of signing in."))?;
            let answer =
                tokio::time::timeout(PATIENCE, answer(&address, &path)).await.map_err(|_| t("Nobody signed in."))?;
            let answer = answer.ok_or(t("The sign-in was refused."))?;
            let status = core.tracker_finish_oauth(service, &answer).await.map_err(|error| error.to_string())?;
            refused.lock().unwrap_or_else(PoisonError::into_inner).remove(&service);
            Ok::<_, String>(status.account_name.unwrap_or_default())
        });
        // Only one can wait at a time.
        if let Some(before) = self.signing.lock().unwrap_or_else(PoisonError::into_inner).replace(work.abort_handle()) {
            before.abort();
        }
        Ok((
            start.authorize_url,
            async move { work.await.unwrap_or_else(|_| Err(t("Signing in was stopped.").into())) },
        ))
    }

    /// The words to type at Trakt or Simkl, and where. These two ask for them instead of coming back here.
    pub async fn ask_for_code(self: Arc<Self>, service: Service) -> Result<Code, String> {
        self.core.tracker_start_device_sign_in(service).await.map_err(|error| {
            tracing::warn!("nobody can sign in: {error}");
            say!("{} did not answer.", service.display_name())
        })
    }

    /// Waits until somebody typed the code.
    pub async fn wait_for_code(self: Arc<Self>, code: Code) -> Result<(), String> {
        let mut pace = Duration::from_millis(code.interval_ms);
        while crate::sync::now() < code.expires_at_ms {
            tokio::time::sleep(pace).await;
            match self.core.tracker_poll_device_sign_in(code.service, &code.device_code).await {
                Ok(TrackerDevicePoll::Allowed { .. }) => {
                    self.refused.lock().unwrap_or_else(PoisonError::into_inner).remove(&code.service);
                    return Ok(());
                }
                Ok(TrackerDevicePoll::Waiting { slower }) => pace += Duration::from_secs(if slower { 5 } else { 0 }),
                Ok(TrackerDevicePoll::Denied) => return Err(t("The sign-in was refused.").into()),
                Ok(TrackerDevicePoll::Expired) => break,
                Ok(TrackerDevicePoll::Invalid) => return Err(t("The sign-in did not work. Try again.").into()),
                // The connection can be away for a moment.
                Err(error) => tracing::info!("no answer about a sign-in: {error}"),
            }
        }
        Err(t("The code ran out. Try again.").into())
    }

    /// The sign-in at Trakt or Simkl, renewed if it runs out soon.
    pub(crate) async fn fresh_link(&self, service: Service) -> Result<StoredTrackerLink, Problem> {
        let _one = self.renewing.lock().await;
        let link = self.link(service).ok_or(Problem::Over)?;
        if link.expires_at_ms > crate::sync::now() + SOON.as_millis() as u64 {
            return Ok(link);
        }
        let (id, renew) = (id_of(service), link.refresh_token.as_deref().ok_or(Problem::Over)?);
        let request = match service {
            Service::Simkl => {
                let address = format!(
                    "{}/oauth2/token?client_id={id}&app-name=polarity&app-version={}",
                    self.services.simkl,
                    crate::channel::VERSION
                );
                self.http.post(address).form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", &id),
                    ("refresh_token", renew),
                ])
            }
            _ => {
                let request = self.http.post(format!("{}/oauth/token", self.services.trakt));
                let body =
                    serde_json::json!({ "refresh_token": renew, "client_id": id, "grant_type": "refresh_token" });
                request.header("trakt-api-version", "2").header("trakt-api-key", &id).json(&body)
            }
        };
        let answer = request.send().await.map_err(|_| Problem::Silent)?;
        let status = answer.status().as_u16();
        let body: serde_json::Value = answer.json().await.unwrap_or_default();
        let token = match (status, body["access_token"].as_str()) {
            (200..=299, Some(token)) => token.to_owned(),
            (400 | 401 | 403, _) => return Err(Problem::Over),
            _ => return Err(Problem::Silent),
        };
        let life = body["expires_in"].as_u64().unwrap_or(24 * 3600).clamp(60, 365 * 24 * 3600);
        let renewed = StoredTrackerLink {
            access_token: token,
            refresh_token: body["refresh_token"].as_str().map(str::to_owned).or_else(|| link.refresh_token.clone()),
            expires_at_ms: crate::sync::now() + life * 1000,
            ..link.clone()
        };
        // Somebody can have signed out meanwhile.
        if self.link(service).is_some_and(|now| now.access_token == link.access_token) {
            let bytes = serde_json::to_vec(&renewed).map_err(|_| Problem::Silent)?;
            if let Err(error) = Chunked::new(self.secrets.clone(), 2048).set(&self.place(service), &bytes) {
                tracing::error!("a sign-in was not saved: {error:?}");
            }
        }
        Ok(renewed)
    }

    pub async fn sign_out(self: Arc<Self>, service: Service) {
        // The core knows the token it was given first, and that may be another one by now.
        if let Some(link) = self.link(service).filter(|_| service == Service::Trakt) {
            let id = id_of(service);
            let body = serde_json::json!({ "token": link.access_token, "client_id": id });
            let request = self.http.post(format!("{}/oauth/revoke", self.services.trakt));
            request.header("trakt-api-version", "2").header("trakt-api-key", id).json(&body).send().await.ok();
        }
        if let Err(error) = self.core.tracker_unlink(service).await {
            tracing::error!("still signed in: {error}");
            return;
        }
        self.refused.lock().unwrap_or_else(PoisonError::into_inner).remove(&service);
        let mut book = self.book.open_page();
        // The next one to sign in may be somebody else.
        book.waiting.retain(|waiting| waiting.service != service);
        book.heard.remove(service.as_str());
        book.there.remove(service.as_str());
        book.synced.remove(service.as_str());
        book.diary.retain(|entry| entry.service != service);
        book.last.remove(service.as_str());
        drop(book);
        let book = self.book.clone();
        self.runtime.spawn_blocking(move || book.write());
    }

    /// Has the core renew every sign-in that runs out. No title has an empty name, so nobody hears of one.
    pub(crate) async fn renew_sign_ins(&self) {
        let nothing = ScrobblePayload {
            kind: "series".into(),
            meta_id: String::new(),
            title: String::new(),
            season: None,
            episode: None,
            progress_pct: 100.0,
            action: ScrobbleAction::Stop,
        };
        self.core.trackers_scrobble(nothing).await;
    }

    /// The sign-in as the core keeps it.
    pub(crate) fn link(&self, service: Service) -> Option<StoredTrackerLink> {
        let kept = Chunked::new(self.secrets.clone(), 2048).get(&self.place(service)).ok()??;
        serde_json::from_slice::<StoredTrackerLink>(&kept).ok().filter(|link| !link.refused)
    }

    /// Where the core keeps the sign-in of whoever watches.
    fn place(&self, service: Service) -> String {
        format!("polar.tracker.{}.{}", service.as_str(), self.book.space())
    }
}

/// Waits for the browser to come back to `path`. `None` if it says that nobody may sign in.
async fn answer(address: &TcpListener, path: &str) -> Option<String> {
    loop {
        let Ok((mut stream, _)) = address.accept().await else { continue };
        // Browsers open connections they never use.
        let asked = tokio::time::timeout(Duration::from_secs(5), read(&mut stream)).await.ok().flatten();
        let Some((method, target, body)) = asked else { continue };
        let (own, query) = target.split_once('?').unwrap_or((&target, ""));
        let has = |text: &str, name: &str| text.split('&').any(|pair| pair.starts_with(name));
        let answer = if own != path {
            None
        } else if method == "POST" {
            has(&body, "access_token=").then(|| format!("{path}#{body}"))
        } else {
            has(query, "code=").then(|| target.clone())
        };
        let is_refused = own == path && [query, &body].into_iter().any(|text| has(text, "error="));
        let page = match (&answer, is_refused) {
            (Some(_), _) => page::done(),
            (_, true) => page::failed(t("You are not signed in.")),
            // AniList writes its answer where only the page itself can read it.
            _ => page::waiting(),
        };
        let status = if own == path { "200 OK" } else { "404 Not Found" };
        crate::security::hand(&mut stream, status, &page).await;
        if answer.is_some() || is_refused {
            return answer;
        }
    }
}

/// What was asked for, how, and with what.
pub(crate) async fn read(stream: &mut TcpStream) -> Option<(String, String, String)> {
    let mut bytes = Vec::new();
    loop {
        let mut part = [0; 4096];
        let count = stream.read(&mut part).await.ok().filter(|count| *count > 0)?;
        bytes.extend_from_slice(&part[..count]);
        if bytes.len() > MOST_BYTES {
            return None;
        }
        let text = String::from_utf8_lossy(&bytes);
        let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
        let long = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| value.trim().parse::<usize>().ok())?
        });
        if body.len() >= long.unwrap_or(0) {
            let mut first = head.lines().next()?.split(' ');
            return Some((first.next()?.to_owned(), first.next()?.to_owned(), body.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt as _;

    /// Asks a port as a browser does, and waits for all of the answer.
    async fn ask(port: u16, text: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    async fn waiting(path: &'static str) -> (u16, tokio::task::JoinHandle<Option<String>>) {
        let address = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = address.local_addr().unwrap().port();
        (port, tokio::spawn(async move { answer(&address, path).await }))
    }

    #[tokio::test]
    async fn a_code_comes_with_the_address() {
        let (port, waits) = waiting("/mal").await;
        assert!(ask(port, "GET /favicon.ico HTTP/1.1\r\n\r\n").await.starts_with("HTTP/1.1 404"));
        assert!(
            ask(port, "GET /mal?code=abc123456&state=x HTTP/1.1\r\n\r\n").await.contains("You can close this page")
        );
        assert_eq!(waits.await.unwrap().as_deref(), Some("/mal?code=abc123456&state=x"));
    }

    #[tokio::test]
    async fn a_token_comes_from_the_page_itself() {
        let (port, waits) = waiting("/anilist").await;
        assert!(ask(port, "GET /anilist HTTP/1.1\r\n\r\n").await.contains("location.hash"));
        ask(port, "POST /anilist HTTP/1.1\r\ncontent-length: 25\r\n\r\naccess_token=a.b.c&x=12345").await;
        assert_eq!(waits.await.unwrap().as_deref(), Some("/anilist#access_token=a.b.c&x=12345"));
    }

    #[tokio::test]
    async fn no_is_an_answer() {
        let (port, waits) = waiting("/mal").await;
        ask(port, "GET /mal?error=access_denied HTTP/1.1\r\n\r\n").await;
        assert_eq!(waits.await.unwrap(), None);
    }
}
