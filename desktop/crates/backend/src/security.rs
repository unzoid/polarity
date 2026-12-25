//! What keeps others out of the account: a second step at the sign-in, and passkeys.
//!
//! The core does not know either of them. It only takes the session that comes out of them.

use crate::accounts::{read, told};
use crate::backend::Backend;
use crate::household::{Refused, WRONG_CODE, refused};
use crate::library::day_of;
use crate::page;
use crate::words::t;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use polar_account::{AccountUser, AuthSession};
use polar_app::AppError;
use reqwest::{Method, Url};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, PoisonError};
use std::time::Duration;
use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpListener, TcpStream};

/// How long somebody can take in the browser.
const PATIENCE: Duration = Duration::from_secs(3 * 60);

/// Where a passkey is asked for that belongs to this computer, as a server for tests has them. Such a server
/// takes them from this door alone.
const OWN_DOOR: u16 = 1420;

/// An app that makes codes for the second step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factor {
    pub id: String,
    pub name: String,
}

/// One that has to show a first code before it counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFactor {
    pub id: String,
    /// What a phone reads.
    pub link: String,
    /// The same to type.
    pub secret: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passkey {
    pub id: String,
    pub name: String,
    /// The day it was made.
    pub made: Option<String>,
}

/// A page where the browser asks for a passkey, which then leads back here.
pub struct Ceremony {
    pub page: String,
    door: TcpListener,
    /// Where the page itself is, if it is ours.
    own: Option<TcpListener>,
    is_new: bool,
    state: String,
    challenge: String,
}

fn said(words: &str) -> Refused {
    Refused::Said(words.into())
}

fn invalid(refused: Refused) -> AppError {
    AppError::Invalid(match refused {
        Refused::Code => WRONG_CODE.into(),
        Refused::Said(words) => words,
    })
}

/// How sure the server is of who has this token, as in `aal2` after a second step.
pub(crate) fn level(token: &str) -> Option<String> {
    let claims = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    serde_json::from_slice::<Value>(&claims).ok()?["aal"].as_str().map(str::to_owned)
}

pub(crate) fn session_of(answer: &Value) -> Option<AuthSession> {
    let own = answer.get("session").filter(|session| session.is_object()).unwrap_or(answer);
    let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let user = own.get("user").or(answer.get("user"))?;
    let life = own["expires_in"].as_u64().unwrap_or(3600);
    Some(AuthSession {
        access_token: text(&own["access_token"])?,
        refresh_token: text(&own["refresh_token"])?,
        expires_at: own["expires_at"].as_u64().unwrap_or(crate::sync::now() / 1000 + life),
        user: AccountUser {
            id: text(&user["id"])?,
            email: text(&user["email"]).unwrap_or_default(),
            new_email: text(&user["new_email"]),
        },
    })
}

fn why(status: u16, answer: &Value) -> Refused {
    let code = answer["error_code"].as_str().or(answer["code"].as_str()).unwrap_or_default();
    match code {
        "mfa_verification_failed" | "mfa_verification_rejected" | "mfa_challenge_expired" => Refused::Code,
        "mfa_totp_enroll_not_enabled" | "mfa_totp_verify_not_enabled" => {
            said(t("Two-step sign-in is not turned on at the account server."))
        }
        "too_many_enrolled_mfa_factors" => said(t("There are too many authenticators already.")),
        "insufficient_aal" => said(t("Type a code of an authenticator first.")),
        "webauthn_disabled" | "passkey_disabled" | "feature_disabled" => {
            said(t("Passkeys are not turned on at the account server."))
        }
        "webauthn_credential_not_found" => said(t("No account has this passkey.")),
        "webauthn_challenge_expired" => said(t("That took too long. Try again.")),
        _ if status == 429 => said(t("Too many tries. Wait a minute.")),
        _ if status == 401 => said(t("Sign in again.")),
        _ => {
            tracing::warn!("the account server refused with {status} {code}");
            said(t("The account server did not take that. Try again."))
        }
    }
}

fn factors_of(user: &Value) -> impl Iterator<Item = (&Value, bool)> {
    let all = user["factors"].as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().filter(|factor| factor["factor_type"] == "totp").map(|factor| (factor, factor["status"] == "verified"))
}

pub(crate) fn verified(user: &Value) -> Vec<Factor> {
    let own = factors_of(user).filter(|(_, is_verified)| *is_verified).enumerate();
    let factor = |(index, (factor, _)): (usize, (&Value, bool))| {
        let name = factor["friendly_name"].as_str().map(str::trim).filter(|name| !name.is_empty());
        Some(Factor {
            id: factor["id"].as_str()?.to_owned(),
            name: name.map_or_else(|| format!("Authenticator {}", index + 1), str::to_owned),
        })
    };
    own.filter_map(factor).collect()
}

/// Where the page for passkeys is, if this copy of the app knows one.
fn passkey_page() -> Option<Url> {
    let url = Url::parse(&told(option_env!("POLARITY_PASSKEYS"), "POLARITY_PASSKEYS")).ok()?;
    let is_here = cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("localhost");
    (url.scheme() == "https" || is_here).then_some(url)
}

/// Whether a passkey for `owner` can be asked for by a page at `host`.
fn is_owner(owner: &str, host: &str) -> bool {
    host == owner || host.strip_suffix(owner).is_some_and(|rest| rest.ends_with('.'))
}

pub fn has_passkeys() -> bool {
    passkey_page().is_some()
}

impl Backend {
    async fn ask_auth(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Result<Value, Refused> {
        let config = self.auth_config().ok_or(said(t("This copy of Polarity knows no accounts.")))?;
        let request = self
            .http
            .request(method, format!("{}/auth/v1/{path}", config.url))
            .header("apikey", &config.publishable_key);
        let request = request.bearer_auth(token.unwrap_or(&config.publishable_key));
        let request = if let Some(body) = body { request.json(&body) } else { request };
        let silent = |_| said(t("The account server did not answer."));
        let answer = request.send().await.map_err(silent)?;
        let status = answer.status();
        let bytes = answer.bytes().await.map_err(silent)?;
        let answer = serde_json::from_slice(&bytes).unwrap_or_default();
        if status.is_success() { Ok(answer) } else { Err(why(status.as_u16(), &answer)) }
    }

    /// The same as whoever is signed in.
    async fn ask_own(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value, Refused> {
        let (_, token) = self.signed_in().await.map_err(|error| said(t(&error.to_string())))?;
        self.ask_auth(method, path, Some(&token), body).await
    }

    /// What is still asked of somebody who just signed in.
    pub(crate) async fn owed_steps(&self) -> Result<Vec<Factor>, Refused> {
        let (_, token) = self.signed_in().await.map_err(|error| said(t(&error.to_string())))?;
        if level(&token).as_deref() == Some("aal2") {
            return Ok(Vec::new());
        }
        Ok(verified(&self.ask_auth(Method::GET, "user", Some(&token), None).await?))
    }

    /// Shows the server a code of `factor`. The session after that is another one.
    pub(crate) async fn step_up(&self, factor: &str, code: &str) -> Result<(), Refused> {
        let ask = |token: Option<String>| async move {
            let path = format!("factors/{factor}");
            let challenge = self
                .ask_auth(Method::POST, &format!("{path}/challenge"), token.as_deref(), Some(json!({})))
                .await
                .map_err(invalid)?;
            let body = json!({ "challenge_id": challenge["id"], "code": code });
            let answer = self
                .ask_auth(Method::POST, &format!("{path}/verify"), token.as_deref(), Some(body))
                .await
                .map_err(invalid)?;
            session_of(&answer).ok_or_else(|| invalid(said(t("The account server did not take that. Try again."))))
        };
        self.core.account_take_session(ask).await.map(|_| ()).map_err(refused)
    }

    pub async fn factors(self: Arc<Self>) -> Result<Vec<Factor>, Refused> {
        Ok(verified(&self.ask_own(Method::GET, "user", None).await?))
    }

    /// Begins with another authenticator. Whoever has one already shows a code of it, as `(id, code)`.
    pub async fn add_factor(self: Arc<Self>, proof: Option<(String, String)>) -> Result<NewFactor, Refused> {
        if let Some((id, code)) = proof {
            self.step_up(&id, &code).await?;
        }
        let user = self.ask_own(Method::GET, "user", None).await?;
        // One that somebody gave up is in the way.
        for id in
            factors_of(&user).filter(|(_, is_verified)| !is_verified).filter_map(|(factor, _)| factor["id"].as_str())
        {
            self.ask_own(Method::DELETE, &format!("factors/{id}"), None).await?;
        }
        let taken: HashSet<_> = factors_of(&user).filter_map(|(factor, _)| factor["friendly_name"].as_str()).collect();
        let name = (1..).map(|number| format!("Authenticator {number}")).find(|name| !taken.contains(&**name));
        let new = self
            .ask_own(Method::POST, "factors", Some(json!({ "factor_type": "totp", "friendly_name": name })))
            .await?;
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let new = text(&new["id"]).zip(text(&new["totp"]["uri"])).zip(text(&new["totp"]["secret"]));
        let ((id, link), secret) = new.ok_or(said(t("The account server did not take that. Try again.")))?;
        Ok(NewFactor { id, link, secret })
    }

    /// Has the new authenticator count from now on.
    pub async fn confirm_factor(self: Arc<Self>, id: String, code: String) -> Result<(), Refused> {
        self.step_up(&id, &code).await
    }

    pub async fn give_up_factor(self: Arc<Self>, id: String) -> Result<(), Refused> {
        self.ask_own(Method::DELETE, &format!("factors/{id}"), None).await.map(|_| ())
    }

    /// Takes authenticators away, once somebody showed a code of one.
    pub async fn drop_factors(self: Arc<Self>, ids: Vec<String>, proof: (String, String)) -> Result<(), Refused> {
        self.step_up(&proof.0, &proof.1).await?;
        // The one that was shown goes last. The others can't go without it.
        let (last, first): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| *id == proof.0);
        for id in first.into_iter().chain(last) {
            self.ask_own(Method::DELETE, &format!("factors/{id}"), None).await?;
        }
        Ok(())
    }

    async fn begin_ceremony(&self, mode: &str, start: &Value) -> Result<Ceremony, Refused> {
        let mut page = passkey_page().ok_or(said(t("This copy of Polarity knows no passkeys.")))?;
        let options = &start["options"];
        let key = options.get("publicKey").unwrap_or(options);
        let owner = key["rpId"].as_str().or(key["rp"]["id"].as_str());
        let mut own = None;
        if let Some(owner) = owner.filter(|owner| !is_owner(owner, page.host_str().unwrap_or_default())) {
            if owner != "localhost" {
                tracing::warn!(
                    "the passkeys of the account server belong to {owner}, and the page is at {:?}",
                    page.host_str()
                );
                return Err(said(t("The account server is not set up for passkeys of this app yet.")));
            }
            // If the door is taken, whoever develops the page has it open there.
            own = TcpListener::bind(("127.0.0.1", OWN_DOOR)).await.ok();
            page = Url::parse(&format!("http://localhost:{OWN_DOOR}/passkey.html"))
                .map_err(|_| said(t("The browser can't lead back here.")))?;
        }
        let challenge = start["challenge_id"].as_str().filter(|_| options.is_object());
        let challenge = challenge.ok_or(said(t("The account server did not take that. Try again.")))?.to_owned();
        let busy = |_| said(t("The browser can't lead back here."));
        let door = TcpListener::bind(("127.0.0.1", 0)).await.map_err(busy)?;
        let port = door.local_addr().map_err(busy)?.port();
        let mut secret = [0; 24];
        getrandom::fill(&mut secret).map_err(|_| said(t("The browser can't lead back here.")))?;
        let state = URL_SAFE_NO_PAD.encode(secret);
        let words = json!({ "mode": mode, "options": options, "callback": format!("http://127.0.0.1:{port}/callback"), "state": state });
        page.set_fragment(Some(&URL_SAFE_NO_PAD.encode(words.to_string())));
        Ok(Ceremony { page: page.into(), door, own, is_new: mode == "register", state, challenge })
    }

    /// A page to sign in at with a passkey.
    pub async fn ask_passkey(self: Arc<Self>) -> Result<Ceremony, Refused> {
        let start = self.ask_auth(Method::POST, "passkeys/authentication/options", None, Some(json!({}))).await?;
        self.begin_ceremony("authenticate", &start).await
    }

    /// Signs in once the browser is back from there. Tells what else is asked, as [`Self::enter_code`] does.
    pub async fn enter_passkey(self: Arc<Self>, ceremony: Ceremony) -> Result<Vec<Factor>, Refused> {
        let credential = ceremony.answer().await?;
        let body = json!({ "challenge_id": ceremony.challenge, "credential": credential });
        let answer = self.ask_auth(Method::POST, "passkeys/authentication/verify", None, Some(body)).await?;
        let session = session_of(&answer).ok_or(said(t("No account has this passkey.")))?;
        self.come_in(self.core.account_take_session(|_| async { Ok(session) })).await
    }

    pub async fn passkeys(self: Arc<Self>) -> Result<Vec<Passkey>, Refused> {
        let all = self.ask_own(Method::GET, "passkeys", None).await?;
        let all = all.as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate();
        let passkey = |(index, key): (usize, &Value)| {
            let name = key["friendly_name"].as_str().map(str::trim).filter(|name| !name.is_empty());
            let made = key["created_at"].as_str().and_then(|made| chrono::DateTime::parse_from_rfc3339(made).ok());
            Some(Passkey {
                id: key["id"].as_str()?.to_owned(),
                name: name.map_or_else(|| format!("Passkey {}", index + 1), str::to_owned),
                made: made.and_then(|made| day_of(made.timestamp_millis().max(0) as u64)),
            })
        };
        Ok(all.filter_map(passkey).collect())
    }

    /// A page to make a passkey at.
    pub async fn new_passkey(self: Arc<Self>) -> Result<Ceremony, Refused> {
        let start = self.ask_own(Method::POST, "passkeys/registration/options", Some(json!({}))).await?;
        self.begin_ceremony("register", &start).await
    }

    pub async fn keep_passkey(self: Arc<Self>, ceremony: Ceremony) -> Result<(), Refused> {
        let credential = ceremony.answer().await?;
        let body = json!({ "challenge_id": ceremony.challenge, "credential": credential });
        self.ask_own(Method::POST, "passkeys/registration/verify", Some(body)).await.map(|_| ())
    }

    pub async fn drop_passkey(self: Arc<Self>, id: String) -> Result<(), Refused> {
        self.ask_own(Method::DELETE, &format!("passkeys/{id}"), None).await.map(|_| ())
    }

    fn auth_config(&self) -> Option<polar_account::SupabaseConfig> {
        self.desk.server.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|server| server.config().clone())
    }
}

/// Gives a browser a page.
pub(crate) async fn hand(stream: &mut TcpStream, status: &str, page: &str) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        page.len()
    );
    stream.write_all((head + page).as_bytes()).await.ok();
    stream.shutdown().await.ok();
}

impl Ceremony {
    async fn answer(&self) -> Result<Value, Refused> {
        tokio::time::timeout(PATIENCE, self.wait())
            .await
            .unwrap_or_else(|_| Err(said(t("That took too long. Try again."))))
    }

    async fn wait(&self) -> Result<Value, Refused> {
        loop {
            let own =
                async { if let Some(own) = &self.own { own.accept().await } else { std::future::pending().await } };
            let (came, is_own) =
                tokio::select! { came = self.door.accept() => (came, false), came = own => (came, true) };
            let Ok((mut stream, _)) = came else { continue };
            // Browsers open connections they never use.
            let asked = tokio::time::timeout(Duration::from_secs(5), read(&mut stream)).await.ok().flatten();
            let Some((method, target, _)) = asked else { continue };
            if is_own {
                let is_page = method == "GET" && target == "/passkey.html";
                hand(
                    &mut stream,
                    if is_page { "200 OK" } else { "404 Not Found" },
                    &if is_page { page::passkey(self.is_new) } else { String::new() },
                )
                .await;
                continue;
            }
            let answer = self.heard(&method, &target);
            let (status, page) = match &answer {
                None => ("404 Not Found", String::new()),
                Some(Ok(_)) => ("200 OK", page::done()),
                Some(Err(_)) => ("200 OK", page::failed(t("That did not work. Go back to Polarity."))),
            };
            hand(&mut stream, status, &page).await;
            if let Some(answer) = answer {
                return answer;
            }
        }
    }

    /// What the page says, or `None` if that was not the page.
    fn heard(&self, method: &str, target: &str) -> Option<Result<Value, Refused>> {
        let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
        let given =
            |name: &str| url.query_pairs().find(|(known, _)| known == name).map(|(_, value)| value.into_owned());
        if method != "GET" || url.path() != "/callback" || given("state")? != self.state {
            return None;
        }
        if let Some(error) = given("error") {
            tracing::info!(
                "no passkey: {}",
                error.chars().filter(|letter| letter.is_ascii_graphic() || *letter == ' ').take(80).collect::<String>()
            );
            return Some(Err(if error.trim() == "cancelled" {
                said(t("The browser was told to stop."))
            } else {
                said(t("The browser could not use a passkey."))
            }));
        }
        let bytes = URL_SAFE_NO_PAD.decode(given("payload")?.trim_end_matches('=')).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok().filter(Value::is_object).map(Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_says_how_sure_the_server_is() {
        let token = |claims: &str| format!("a.{}.c", URL_SAFE_NO_PAD.encode(claims));
        assert_eq!(level(&token(r#"{"aal":"aal2"}"#)).as_deref(), Some("aal2"));
        assert_eq!([level(&token("{}")), level("in"), level("a.b.c")], [None, None, None]);
    }

    #[test]
    fn passkeys_belong_to_one_place() {
        assert!(is_owner("example.com", "example.com") && is_owner("example.com", "sign.example.com"));
        assert!(
            !is_owner("example.com", "badexample.com")
                && !is_owner("sign.example.com", "example.com")
                && !is_owner("localhost", "example.com")
        );
    }

    #[tokio::test]
    async fn only_the_page_that_was_opened_is_heard() {
        let door = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = door.local_addr().unwrap().port();
        let own = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let own_port = own.local_addr().unwrap().port();
        let ceremony = Ceremony {
            page: String::new(),
            door,
            own: Some(own),
            is_new: true,
            state: "secret".into(),
            challenge: "one".into(),
        };
        let answer = tokio::spawn(async move { ceremony.answer().await });
        let see = async |path: &str| {
            let address = format!("http://127.0.0.1:{own_port}{path}");
            let answer = reqwest::Client::builder().no_proxy().build().unwrap().get(address).send().await.unwrap();
            (answer.status().as_u16(), answer.text().await.unwrap().contains(t("Add a passkey")))
        };
        assert_eq!([see("/passkey.html").await, see("/callback").await], [(200, true), (404, false)]);
        let payload = URL_SAFE_NO_PAD.encode(r#"{"id":"key"}"#);
        let ask = async |state: &str| {
            let address = format!("http://127.0.0.1:{port}/callback?state={state}&payload={payload}");
            reqwest::Client::builder().no_proxy().build().unwrap().get(address).send().await.unwrap().status().as_u16()
        };
        assert_eq!([ask("guess").await, ask("secret").await], [404, 200]);
        assert_eq!(answer.await.unwrap(), Ok(json!({ "id": "key" })));
    }
}
