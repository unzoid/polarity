//! Friends of whoever watches: who is there, what they watch, and who asks them into a watch party.
//!
//! The account keeps who knows whom. It tells the others only what the user lets it, and nobody hears of files and
//! links of the user. While friends are off this app says and asks nothing.

use crate::backend::Backend;
use crate::household::known_avatar;
use crate::party::{dial, ws_http};
use crate::presence::Playing;
use crate::sync::now;
use crate::title::Kind;
use crate::words::t;
use futures::{SinkExt as _, StreamExt as _};
use polar_account::{
    AccountError, AuthSession, FriendEntry, FriendRelationState, FriendRequestResult, FriendSettings, SupabaseClient,
    SupabaseConfig,
};
use polar_app::party::PartySocketPlan;
use polar_library::keychain::Chunked;
use polar_party::{encode_access_token, encode_heartbeat, encode_join, normalize_code, realtime_ws_url};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

/// How many letters there are in the code of a friend.
pub const LETTERS: usize = 8;
/// What the core files its sign-in under, in the store this app gave it.
const SIGN_IN: &str = "polar.account.session";
/// The most the core puts into one entry of that store. Reading does not depend on it.
const ENTRY: usize = 2048;
/// Friends hear of something new no more often than this.
const PACE: Duration = Duration::from_secs(15);
/// The server forgets who said nothing for five minutes.
const AGAIN: Duration = Duration::from_secs(180);
/// The server closes a line on which nobody says anything.
const PULSE: Duration = Duration::from_secs(25);
const PATIENCE: Duration = Duration::from_secs(10);
/// How long to wait for another line, the more often it broke the longer.
const WAITS: [u64; 7] = [2, 5, 15, 30, 60, 120, 300];
/// Several changes in a row are asked for once.
const SETTLED: Duration = Duration::from_millis(500);
/// An invitation is over after this long, and there are no more than so many.
const INVITED: Duration = Duration::from_secs(120);
const MOST_INVITES: usize = 3;
const LONGEST: usize = 120;

/// What a friend is watching.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watching {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub label: Option<String>,
}

/// What a friend who is there lets others know.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct There {
    /// The code of the watch party they are in.
    pub party: Option<String>,
    pub watching: Option<Watching>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bond {
    Friend,
    /// They asked the user.
    Asks,
    /// The user asked them.
    Asked,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Friend {
    pub id: String,
    pub name: String,
    pub avatar: &'static str,
    pub bond: Bond,
    pub there: Option<There>,
}

/// A friend asks the user into a watch party.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub from: String,
    pub name: String,
    pub avatar: &'static str,
    pub party: String,
}

/// What friends may see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sees {
    Online,
    Watching,
    Party,
}

impl Sees {
    pub const ALL: [Self; 3] = [Self::Online, Self::Watching, Self::Party];

    pub fn name(self) -> &'static str {
        match self {
            Self::Online => t("Show That I'm Here"),
            Self::Watching => t("Show What I Watch"),
            Self::Party => t("Let Friends Join Me"),
        }
    }
}

/// All there is to show about friends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Circle {
    /// `None` until the account said so.
    pub is_on: Option<bool>,
    pub code: String,
    pub sees: Vec<Sees>,
    /// Who asks comes first, then who is in a party, who watches, and who is there.
    pub friends: Vec<Friend>,
    pub invites: Vec<Invite>,
    pub problem: Option<String>,
}

#[derive(Default)]
struct Inner {
    whose: Option<String>,
    settings: Option<Option<FriendSettings>>,
    entries: Vec<FriendEntry>,
    there: HashMap<String, There>,
    invites: Vec<(Invite, Instant)>,
    problem: Option<String>,
    watching: Option<Watching>,
    session: Option<AuthSession>,
}

/// What this device knows of the friends of whoever watches.
#[derive(Default)]
pub(crate) struct Desk {
    inner: Mutex<Inner>,
    /// Where the account is.
    pub server: Mutex<Option<Arc<SupabaseClient>>>,
    changed: Notify,
    /// Somebody else watches, or friends were turned on or off.
    pub turned: Arc<Notify>,
    /// Local state relevant to presence (watching, privacy, party code, invites) changed.
    pub wake: Notify,
    work: Mutex<Option<JoinHandle<()>>>,
}

/// The letters of a code out of what somebody typed or pasted. The letters that look like numbers are in none.
pub fn code_of(text: &str) -> String {
    let last = text.trim().rsplit(['/', '=']).next().unwrap_or_default().to_uppercase();
    last.chars()
        .filter(|letter| matches!(letter, '2'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z'))
        .take(LETTERS)
        .collect()
}

/// A code as people read it to each other.
fn spelled(code: &str) -> String {
    if code.len() == LETTERS && code.is_ascii() { format!("{}-{}", &code[..4], &code[4..]) } else { code.to_owned() }
}

fn words(value: &Value, most: usize) -> Option<String> {
    let words: String = value.as_str()?.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect();
    let words = words.trim();
    (!words.is_empty()).then(|| words.chars().take(most).collect())
}

/// The code of a party, if it is one.
fn party_of(value: &Value) -> Option<String> {
    let code = value.as_str()?;
    (code.len() == crate::party::LETTERS && normalize_code(code) == code).then(|| code.to_owned())
}

/// Reads what somebody else's device said.
fn there_of(said: &Value, id: &str) -> Option<There> {
    let said = said.as_object().filter(|said| said.get("id").and_then(Value::as_str) == Some(id))?;
    let watching = said.get("watching").and_then(|on| {
        let kind = [Kind::Movie, Kind::Series].into_iter().find(|kind| on["type"] == kind.name())?;
        let id = on["metaId"].as_str().filter(|id| {
            (1..=200).contains(&id.len()) && !id.contains(|letter: char| letter.is_whitespace() || letter.is_control())
        })?;
        Some(Watching {
            kind,
            id: id.to_owned(),
            title: words(&on["title"], LONGEST)?,
            label: words(&on["label"], LONGEST / 2),
        })
    });
    Some(There { party: said.get("party").and_then(party_of), watching })
}

fn plain(error: &AccountError) -> String {
    t(&error.to_string()).to_owned()
}

impl Desk {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_server(&self, server: Option<SupabaseClient>) {
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = server.map(Arc::new);
    }

    /// Something only this device knows is different.
    fn change(&self, change: impl FnOnce(&mut Inner)) {
        change(&mut self.inner());
        self.changed.notify_one();
    }

    pub(crate) fn forget_session(&self) {
        self.inner().session = None;
    }

    pub fn show(&self, playing: Option<&Playing>) {
        let next = playing.filter(|playing| !playing.is_file);
        let mut inner = self.inner();
        let is_same = match (&inner.watching, next) {
            (None, None) => true,
            (Some(old), Some(playing)) => {
                let kind = if playing.episode.is_some() { Kind::Series } else { Kind::Movie };
                old.kind == kind
                    && old.id == playing.id
                    && old.title == playing.title
                    && match (old.label.as_deref(), playing.episode) {
                        (None, None) => true,
                        (Some(label), Some([season, episode])) => {
                            let mut buf = [0u8; 32];
                            let total = buf.len();
                            use std::io::Write as _;
                            let mut cur = &mut buf[..];
                            write!(cur, "S{season} E{episode}").is_ok() && {
                                let written = total - cur.len();
                                label.as_bytes() == &buf[..written]
                            }
                        }
                        _ => false,
                    }
            }
            _ => false,
        };
        if is_same {
            return;
        }
        inner.watching = next.map(|playing| Watching {
            kind: if playing.episode.is_some() { Kind::Series } else { Kind::Movie },
            id: playing.id.clone(),
            title: playing.title.clone(),
            label: playing.episode.map(|[season, episode]| format!("S{season} E{episode}")),
        });
        drop(inner);
        self.wake.notify_one();
    }
}

impl Backend {
    /// Says where the account is, to the core and to what this app asks there itself.
    pub(crate) fn settle_at(&self, address: &str, key: &str) -> bool {
        let is_one = self.core.account.configure(address, key, self.http.clone());
        self.desk.set_server(
            SupabaseConfig::normalized(address, key)
                .filter(|_| is_one)
                .map(|config| SupabaseClient::new(config, self.http.clone())),
        );
        is_one
    }

    /// Waits until something about the friends is different.
    pub async fn friends_changed(&self) {
        self.desk.changed.notified().await;
    }

    /// `None` as long as nobody is signed in.
    pub fn friends(&self) -> Option<Circle> {
        let inner = self.desk.inner();
        inner.whose.as_ref()?;
        let mut friends: Vec<_> = inner
            .entries
            .iter()
            .map(|entry| Friend {
                id: entry.id.clone(),
                name: entry.name.clone(),
                avatar: known_avatar(&entry.avatar),
                bond: match (entry.state, entry.incoming) {
                    (FriendRelationState::Accepted, _) => Bond::Friend,
                    (FriendRelationState::Pending, true) => Bond::Asks,
                    (FriendRelationState::Pending, false) => Bond::Asked,
                    (FriendRelationState::Blocked, _) => Bond::Blocked,
                },
                there: inner.there.get(&entry.id).cloned(),
            })
            .collect();
        friends.sort_by_cached_key(|friend| {
            let place = match (friend.bond, &friend.there) {
                (Bond::Asks, _) => 0,
                (Bond::Friend, Some(There { party: Some(_), .. })) => 1,
                (Bond::Friend, Some(There { watching: Some(_), .. })) => 2,
                (Bond::Friend, Some(_)) => 3,
                (Bond::Friend, None) => 4,
                (Bond::Asked, _) => 5,
                (Bond::Blocked, _) => 6,
            };
            (place, friend.name.to_lowercase())
        });
        let settings = inner.settings.as_ref();
        let own = settings.and_then(Option::as_ref);
        let sees = |sees: &Sees| {
            own.is_some_and(|own| match sees {
                Sees::Online => own.online,
                Sees::Watching => own.online && own.watching,
                Sees::Party => own.online && own.join,
            })
        };
        Some(Circle {
            is_on: settings.map(Option::is_some),
            code: own.map(|own| spelled(&own.code)).unwrap_or_default(),
            sees: Sees::ALL.into_iter().filter(sees).collect(),
            friends,
            invites: inner.invites.iter().map(|(invite, _)| invite.clone()).collect(),
            problem: inner.problem.clone(),
        })
    }

    /// Listens to friends until the app ends, whoever watches.
    pub fn keep_friends(self: &Arc<Self>) {
        let mut work = self.desk.work.lock().unwrap_or_else(PoisonError::into_inner);
        if work.is_none() {
            let weak = Arc::downgrade(self);
            *work = Some(self.spawn(Self::listen_to_friends(weak)));
        }
    }

    /// Tells friends that nobody is here any more, and listens no longer.
    pub(crate) async fn leave_friends(&self) {
        let work = self.desk.work.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(work) = work {
            work.abort();
            work.await.ok();
        }
        self.leave_circle().await;
    }

    /// Tells the friends of whoever watched that they do not any more.
    pub(crate) async fn leave_circle(&self) {
        let (whose, was_any) = {
            let mut inner = self.desk.inner();
            let was_on = matches!(inner.settings, Some(Some(_)));
            let was_any = inner.whose.is_some()
                || inner.settings.is_some()
                || !inner.entries.is_empty()
                || !inner.there.is_empty()
                || !inner.invites.is_empty()
                || inner.problem.is_some();
            let watching = inner.watching.take();
            let before = std::mem::replace(&mut *inner, Inner { watching, ..Inner::default() });
            (before.whose.filter(|_| was_on), was_any)
        };
        if was_any {
            self.desk.changed.notify_one();
        }
        if let Some(whose) = whose {
            self.tell_there(&whose, &Value::Null).await.ok();
        }
    }

    /// The sign-in the core has, renewed if it has to be.
    pub(crate) async fn signed_in(&self) -> Result<(Arc<SupabaseClient>, String), AccountError> {
        let server = self
            .desk
            .server
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(AccountError::NotConfigured)?;
        let nobody = || AccountError::Unauthorized("Sign in to sync your account.".into());
        let read = || {
            let kept = Chunked::new(self.secrets.clone(), ENTRY).get(SIGN_IN).ok().flatten()?;
            serde_json::from_slice::<AuthSession>(&kept).ok()
        };
        let mut session = {
            let cached = self.desk.inner().session.clone();
            match cached {
                Some(session) => session,
                None => {
                    let loaded = read().ok_or_else(nobody)?;
                    self.desk.inner().session = Some(loaded.clone());
                    loaded
                }
            }
        };
        if session.needs_refresh(now() / 1000) {
            // Whoever asks the core for something has it renewed. Two of them would throw each other out.
            self.core.account_refresh_profiles().await.map_err(|error| AccountError::Network(error.to_string()))?;
            session = read().ok_or_else(nobody)?;
            self.desk.inner().session = Some(session.clone());
        }
        Ok((server, session.access_token))
    }

    async fn tell_there(&self, whose: &str, there: &Value) -> Result<(), AccountError> {
        let (server, token) = self.signed_in().await?;
        // A server that answers nothing took it as well.
        match server.rpc(&token, "friend_set_presence", &json!({ "p": whose, "state": there })).await {
            Err(error @ AccountError::Network(_)) => Err(error),
            _ => Ok(()),
        }
    }

    async fn listen_to_friends(own: std::sync::Weak<Self>) {
        let Some(turned) = own.upgrade().map(|this| this.desk.turned.clone()) else { return };
        let mut fails = 0;
        loop {
            let Some(this) = own.upgrade() else { return };
            let whose = this.active_viewer();
            if this.desk.inner().whose != whose {
                this.leave_circle().await;
                this.desk.change(|inner| inner.whose = whose.clone());
                fails = 0;
            }
            let Some(whose) = whose else {
                drop(this);
                turned.notified().await;
                continue;
            };
            let began = Instant::now();
            let desk_turned = turned.clone();
            let result = tokio::select! {
                () = desk_turned.notified() => None,
                result = this.be_there(&whose) => Some(result),
            };
            drop(this);
            let Some(result) = result else { continue };
            match result {
                Ok(false) => {
                    turned.notified().await;
                    continue;
                }
                Ok(true) => {}
                Err(error) => tracing::info!("no line to friends: {error:#}"),
            }
            if began.elapsed() > PATIENCE * 3 {
                fails = 0;
            }
            let wait = Duration::from_secs(WAITS[fails.min(WAITS.len() - 1)]);
            fails += 1;
            tokio::select! {
                () = turned.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    /// Is there for friends of `whose` for as long as the line holds.
    /// Returns `Ok(false)` when friends are turned off so the caller can park without holding `Arc<Backend>`.
    async fn be_there(&self, whose: &str) -> anyhow::Result<bool> {
        let (server, token) = self.signed_in().await?;
        let settings = match server.friend_settings(&token, whose).await {
            Ok(settings) => settings,
            Err(error) => {
                self.desk.change(|inner| inner.problem = Some(plain(&error)));
                return Err(error.into());
            }
        };
        let is_on = settings.is_some();
        self.desk.change(|inner| (inner.settings, inner.problem) = (Some(settings), None));
        if !is_on {
            return Ok(false);
        }
        self.look_for_friends(whose).await?;

        let topic = format!("realtime:invites:{whose}");
        let ws_url =
            realtime_ws_url(&server.config().url, &server.config().publishable_key).map_err(anyhow::Error::msg)?;
        let plan = PartySocketPlan { ws_url, topic: topic.clone(), join_frame: encode_join(&topic, &token, whose, 1) };
        let http = ws_http()?;
        let mut line = tokio::time::timeout(PATIENCE, dial(http, plan)).await??;

        let (mut reference, mut pulse, mut renewed) = (2, Instant::now(), Instant::now());
        let mut told: Option<(Value, Instant)> = None;
        let (mut count, mut settle) = (0_u64, None::<Instant>);
        loop {
            let now = Instant::now();
            let own = self.own_presence(whose);
            let mut pace_due = None;
            let should_send = match &told {
                None => true,
                Some((_, at)) if now.saturating_duration_since(*at) >= AGAIN => true,
                Some((before, at)) if *before != own => {
                    if now.saturating_duration_since(*at) >= PACE {
                        true
                    } else {
                        pace_due = Some(*at + PACE);
                        false
                    }
                }
                Some(_) => false,
            };
            if should_send {
                count += 1;
                let mut said = own.clone();
                if said.is_object() {
                    said["seq"] = json!(count);
                }
                self.tell_there(whose, &said).await?;
                told = Some((own, Instant::now()));
            }
            if settle.is_some_and(|at| at <= Instant::now()) {
                settle = None;
                self.look_for_friends(whose).await?;
            }
            if pulse.elapsed() >= PULSE {
                pulse = Instant::now();
                reference += 1;
                line.send(Message::text(encode_heartbeat(reference))).await?;
            }
            if renewed.elapsed() >= AGAIN * 3 {
                renewed = Instant::now();
                reference += 1;
                let (_, token) = self.signed_in().await?;
                line.send(Message::text(encode_access_token(&topic, &token, reference))).await?;
                // Whoever went without a word is not there any more.
                self.look_for_friends(whose).await?;
            }
            let (expired, invite_due) = {
                let is_over = |(_, at): &(Invite, Instant)| at.elapsed() >= INVITED;
                let mut inner = self.desk.inner();
                let before = inner.invites.len();
                inner.invites.retain(|invite| !is_over(invite));
                (inner.invites.len() != before, inner.invites.iter().map(|(_, at)| *at + INVITED).min())
            };
            if expired {
                self.desk.changed.notify_one();
            }
            let again_due = told.as_ref().map(|(_, at)| *at + AGAIN);
            let next_deadline =
                [pace_due, settle, again_due, Some(pulse + PULSE), Some(renewed + AGAIN * 3), invite_due]
                    .into_iter()
                    .flatten()
                    .min()
                    .unwrap_or(pulse + PULSE);
            tokio::select! {
                heard = line.next() => match heard {
                    Some(Ok(Message::Text(words))) => {
                        let Ok(said) = serde_json::from_str::<Value>(&words) else { continue };
                        if said["topic"] != topic {
                            continue;
                        }
                        match said["event"].as_str().unwrap_or_default() {
                            "phx_error" | "phx_close" => anyhow::bail!("the server closed it"),
                            "phx_reply" if said["ref"] == "1" && said["payload"]["status"] != "ok" => anyhow::bail!("the server does not let us in"),
                            "broadcast" if said["payload"]["event"] == "changed" => settle = Some(Instant::now() + SETTLED),
                            "broadcast" => self.hear_friend(&said["payload"]),
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => anyhow::bail!("it broke"),
                    Some(Ok(_)) => {}
                },
                () = self.desk.wake.notified() => {}
                () = tokio::time::sleep_until(next_deadline.into()) => {}
            }
        }
    }

    /// What friends may know now. Null is that nobody is here.
    fn own_presence(&self, whose: &str) -> Value {
        let (want_party, watching) = {
            let inner = self.desk.inner();
            let Some(settings) = inner.settings.as_ref().and_then(Option::as_ref).filter(|settings| settings.online)
            else {
                return Value::Null;
            };
            let watching = inner.watching.as_ref().filter(|_| settings.watching).cloned();
            (settings.join, watching)
        };
        let mut said = json!({ "id": whose });
        if want_party && let Some(party) = self.live_party_code() {
            said["party"] = json!(party);
        }
        if let Some(on) = watching {
            said["watching"] = json!({ "type": on.kind.name(), "metaId": on.id, "title": on.title });
            if let Some(label) = on.label {
                said["watching"]["label"] = json!(label);
            }
        }
        said
    }

    fn hear_friend(&self, said: &Value) {
        let (event, words) = (said["event"].as_str().unwrap_or_default(), &said["payload"]);
        let Some(from) = words["from"].as_str() else { return };
        let own = (event == "invite").then(|| self.party_code()).flatten();
        let mut inner = self.desk.inner();
        let Some(friend) =
            inner.entries.iter().find(|entry| entry.id == from && entry.state == FriendRelationState::Accepted)
        else {
            return;
        };
        let mut notify_wake = false;
        match event {
            "presence" => {
                let there = there_of(&words["presence"], from);
                let changed = match there {
                    Some(there) => {
                        inner.there.get(from) != Some(&there) && {
                            inner.there.insert(from.to_owned(), there);
                            true
                        }
                    }
                    None => inner.there.remove(from).is_some(),
                };
                if !changed {
                    return;
                }
            }
            "invite" => {
                let Some(party) = party_of(&words["party"]).filter(|party| Some(party) != own.as_ref()) else { return };
                let invite = Invite {
                    from: from.to_owned(),
                    name: friend.name.clone(),
                    avatar: known_avatar(&friend.avatar),
                    party,
                };
                if inner.invites.iter().any(|(known, _)| *known == invite) {
                    return;
                }
                inner.invites.push((invite, Instant::now()));
                let first = inner.invites.len().saturating_sub(MOST_INVITES);
                inner.invites.drain(..first);
                notify_wake = true;
            }
            _ => return,
        }
        drop(inner);
        self.desk.changed.notify_one();
        if notify_wake {
            self.desk.wake.notify_one();
        }
    }

    /// Asks who the friends are, and who of them is there.
    async fn look_for_friends(&self, whose: &str) -> Result<(), AccountError> {
        let (server, token) = self.signed_in().await?;
        let entries = server.friend_list(&token, whose).await?;
        let there = server.rpc(&token, "friend_list_presence", &json!({ "p": whose })).await.unwrap_or_default();
        let there = there.as_array().into_iter().flatten().filter_map(|row| {
            let id = row["id"].as_str()?;
            let is_friend = entries.iter().any(|entry| entry.id == id && entry.state == FriendRelationState::Accepted);
            Some((id.to_owned(), there_of(&row["presence"], id).filter(|_| is_friend)?))
        });
        let there = there.collect();
        self.desk.change(|inner| {
            if inner.whose.as_deref() == Some(whose) {
                (inner.entries, inner.there, inner.problem) = (entries, there, None);
            }
        });
        Ok(())
    }

    /// Does something about friends at the account, and looks again how it stands.
    async fn about_friends<T>(
        &self,
        act: impl AsyncFnOnce(&SupabaseClient, &str, &str) -> Result<T, AccountError>,
    ) -> Result<T, String> {
        let whose = self.desk.inner().whose.clone().ok_or_else(|| t("Sign in to have friends here.").to_owned())?;
        let (server, token) = self.signed_in().await.map_err(|error| plain(&error))?;
        let done = act(&server, &token, &whose).await.map_err(|error| plain(&error))?;
        self.look_for_friends(&whose).await.map_err(|error| plain(&error))?;
        Ok(done)
    }

    pub async fn turn_friends(self: Arc<Self>, is_on: bool) -> Result<(), String> {
        let whose = self.desk.inner().whose.clone().ok_or_else(|| t("Sign in to have friends here.").to_owned())?;
        let (server, token) = self.signed_in().await.map_err(|error| plain(&error))?;
        let settings = if is_on {
            Some(server.friend_on(&token, &whose).await.map_err(|error| plain(&error))?)
        } else {
            server.friend_off(&token, &whose).await.map_err(|error| plain(&error))?;
            None
        };
        self.desk.change(|inner| {
            (inner.settings, inner.problem) = (Some(settings), None);
            if !is_on {
                (inner.entries, inner.there, inner.invites) = Default::default();
            }
        });
        self.desk.turned.notify_one();
        Ok(())
    }

    pub async fn let_friends_see(self: Arc<Self>, sees: Sees, is_on: bool) -> Result<(), String> {
        let before = self
            .desk
            .inner()
            .settings
            .clone()
            .flatten()
            .ok_or_else(|| t("Friends are off for this profile.").to_owned())?;
        let mut next = before.clone();
        match sees {
            Sees::Online => next.online = is_on,
            Sees::Watching => next.watching = is_on,
            Sees::Party => next.join = is_on,
        }
        // Nobody sees more for a moment than the user wants them to.
        self.desk.change(|inner| inner.settings = Some(Some(next.clone())));
        self.desk.wake.notify_one();
        let done = self
            .about_friends(async |server, token, whose| {
                server.friend_set_privacy(token, whose, next.online, next.watching, next.join).await
            })
            .await;
        if done.is_err() {
            self.desk.change(|inner| inner.settings = Some(Some(before)));
            self.desk.wake.notify_one();
        }
        done
    }

    /// Asks whoever has `code` to be a friend. Returns what came of it.
    pub async fn ask_friend(self: Arc<Self>, code: String) -> Result<&'static str, String> {
        let code = code_of(&code);
        if code.len() != LETTERS {
            return Err(t("The code of a friend has 8 letters and numbers.").into());
        }
        if self.desk.inner().settings.iter().flatten().any(|own| own.code == code) {
            return Err(t("That is your own code.").into());
        }
        let done =
            self.about_friends(async |server, token, whose| server.friend_request(token, whose, &code).await).await?;
        Ok(match done {
            FriendRequestResult::Sent => t("They were asked."),
            FriendRequestResult::Accepted => t("You are friends now."),
            FriendRequestResult::Already => t("You asked them before, or are friends already."),
            FriendRequestResult::Blocked => t("You blocked them. Unblock them first."),
        })
    }

    pub async fn answer_friend(self: Arc<Self>, id: String, is_welcome: bool) -> Result<(), String> {
        self.about_friends(async |server, token, whose| server.friend_respond(token, whose, &id, is_welcome).await)
            .await
    }

    /// Ends a friendship, or takes back that somebody was asked.
    pub async fn drop_friend(self: Arc<Self>, id: String) -> Result<(), String> {
        self.about_friends(async |server, token, whose| server.friend_remove(token, whose, &id).await).await
    }

    pub async fn block_friend(self: Arc<Self>, id: String, is_blocked: bool) -> Result<(), String> {
        self.about_friends(async |server, token, whose| {
            if is_blocked {
                server.friend_block(token, whose, &id).await
            } else {
                server.friend_unblock(token, whose, &id).await
            }
        })
        .await
    }

    /// The code before does not lead to the user any more.
    pub async fn renew_friend_code(self: Arc<Self>) -> Result<(), String> {
        let code =
            self.about_friends(async |server, token, whose| server.friend_reset_code(token, whose).await).await?;
        self.desk.change(|inner| {
            if let Some(Some(own)) = &mut inner.settings {
                own.code = code;
            }
        });
        Ok(())
    }

    /// Asks a friend into the party the user is in.
    pub async fn invite_friend(self: Arc<Self>, id: String) -> Result<(), String> {
        let party = self.live_party_code().ok_or_else(|| t("Start or join a watch party first.").to_owned())?;
        self.about_friends(async |server, token, whose| server.friend_invite(token, whose, &id, &party).await).await
    }

    /// The user goes to the party, or does not want to.
    pub fn drop_invite(&self, party: &str) {
        self.desk.change(|inner| inner.invites.retain(|(invite, _)| invite.party != party));
        self.desk.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;
    use crate::secrets::Forgetful;
    use polar_app::ArcSecretStore;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;
    use tokio::sync::broadcast;

    const OWN: &str = "00000000-0000-4000-8000-000000000001";
    const ADA: &str = "00000000-0000-4000-8000-00000000000a";
    const BO: &str = "00000000-0000-4000-8000-00000000000b";

    /// What the account knows, and everything it was asked.
    #[derive(Default)]
    struct Account {
        settings: Option<Value>,
        friends: Vec<Value>,
        asked: Vec<(String, Value)>,
    }

    fn answer(account: &mut Account, name: &str, asked: &Value) -> Value {
        account.asked.push((name.to_owned(), asked.clone()));
        let settings = || json!({ "code": "ABCD2345", "show_online": true, "show_watching": false, "joinable": true });
        match name {
            "friend_settings" => json!(account.settings.iter().collect::<Vec<_>>()),
            "friend_on" => {
                account.settings = Some(settings());
                json!("ABCD2345")
            }
            "friend_off" => {
                account.settings = None;
                Value::Null
            }
            "friend_privacy" => {
                let own = account.settings.as_mut().unwrap();
                ["show_online", "show_watching", "joinable"].iter().for_each(|part| own[*part] = asked[*part].clone());
                Value::Null
            }
            "friend_code_reset" => json!("WXYZ6789"),
            "friend_list" => json!(account.friends),
            "friend_list_presence" => {
                json!([{ "id": ADA, "presence": { "id": ADA, "seq": 1 } }, { "id": BO, "presence": { "id": BO, "seq": 1 } }])
            }
            "friend_request" => json!(if asked["friend_code"] == "NOPE2345" { "unknown" } else { "sent" }),
            "friend_respond" => {
                account.friends.iter_mut().for_each(|friend| {
                    if friend["id"] == asked["other"] {
                        friend["state"] = json!("accepted")
                    }
                });
                Value::Null
            }
            _ => Value::Null,
        }
    }

    async fn serve(door: TcpListener, account: Arc<Mutex<Account>>, news: broadcast::Sender<Value>) {
        while let Ok((mut stream, _)) = door.accept().await {
            let (account, mut news) = (account.clone(), news.subscribe());
            tokio::spawn(async move {
                let mut head = [0; 40];
                let count = stream.peek(&mut head).await.unwrap_or_default();
                if head[..count].starts_with(b"GET /realtime") {
                    let mut line = tokio_tungstenite::accept_async(stream).await.unwrap();
                    let Some(Ok(Message::Text(words))) = line.next().await else { return };
                    let words: Value = serde_json::from_str(&words).unwrap();
                    assert_eq!(
                        (&words["topic"], &words["payload"]["config"]["private"]),
                        (&json!(format!("realtime:invites:{OWN}")), &json!(true))
                    );
                    let reply = json!({ "topic": words["topic"], "event": "phx_reply", "ref": words["ref"], "payload": { "status": "ok" } });
                    line.send(Message::text(reply.to_string())).await.unwrap();
                    account.lock().unwrap().asked.push(("line".into(), Value::Null));
                    while let Ok(said) = news.recv().await {
                        if said == "cut" {
                            return;
                        }
                        let said =
                            json!({ "topic": words["topic"], "event": "broadcast", "ref": null, "payload": said });
                        line.send(Message::text(said.to_string())).await.ok();
                    }
                    return;
                }
                let mut asked = Vec::new();
                let (path, body) = loop {
                    let mut part = [0; 8192];
                    let count = stream.read(&mut part).await.unwrap_or_default();
                    asked.extend_from_slice(&part[..count]);
                    let text = String::from_utf8_lossy(&asked).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length = head
                        .lines()
                        .find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.parse().ok())
                        .unwrap_or(0);
                    if body.len() >= length || count == 0 {
                        break (
                            head.split(' ').nth(1).unwrap().to_owned(),
                            serde_json::from_str(body).unwrap_or_default(),
                        );
                    }
                };
                let body = if path.contains("/auth/v1/verify") {
                    json!({ "access_token": "in", "refresh_token": "again", "expires_in": 3600, "user": { "id": "user", "email": "viewer@example.com" } })
                } else if let Some(name) = path.strip_prefix("/rest/v1/rpc/") {
                    answer(&mut account.lock().unwrap(), name, &body)
                } else if path.starts_with("/rest/v1/profiles") {
                    json!([{ "id": OWN, "name": "Viewer", "avatar": "milo" }])
                } else {
                    json!([])
                };
                let body = body.to_string();
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all((head + &body).as_bytes()).await.ok();
            });
        }
    }

    #[track_caller]
    fn until(backend: &Backend, what: &str, is_so: impl Fn(&Circle) -> bool) -> Circle {
        for _ in 0..400 {
            if let Some(circle) = backend.friends().filter(&is_so) {
                return circle;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("{what}: {:#?}", backend.friends());
    }

    #[test]
    fn a_code_is_found_in_what_was_pasted() {
        assert_eq!(code_of(" abcd-2345 "), "ABCD2345");
        assert_eq!(code_of("https://example.com/friend?code=ab0o1i2345cd"), "AB2345CD");
        assert_eq!((spelled("ABCD2345"), spelled("AB")), ("ABCD-2345".into(), "AB".into()));
    }

    #[test]
    fn nobody_believes_what_a_stranger_makes_up() {
        let said =
            json!({ "id": ADA, "party": "abc", "watching": { "type": "movie", "metaId": "tt 1", "title": "A" } });
        assert_eq!(there_of(&said, ADA), Some(There::default()));
        assert_eq!(there_of(&said, BO), None);
        let said = json!({ "id": ADA, "party": "ABC234", "watching": { "type": "series", "metaId": "tt1", "title": " The\nSky ", "label": "" } });
        let watching = Watching { kind: Kind::Series, id: "tt1".into(), title: "The Sky".into(), label: None };
        assert_eq!(there_of(&said, ADA), Some(There { party: Some("ABC234".into()), watching: Some(watching) }));
    }

    #[test]
    fn friends_hear_only_what_they_may() {
        let tokio = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let door = tokio.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = door.local_addr().unwrap().port();
        let friend = |id: &str, name: &str, state: &str| json!({ "id": id, "name": name, "avatar": "noor", "state": state, "incoming": state == "pending" });
        let account = Arc::new(Mutex::new(Account {
            friends: vec![friend(ADA, "Ada", "accepted"), friend(BO, "Bo", "pending")],
            ..Account::default()
        }));
        let news = broadcast::Sender::new(8);
        tokio.spawn(serve(door, account.clone(), news.clone()));
        let asked = |name: &str| {
            account
                .lock()
                .unwrap()
                .asked
                .iter()
                .filter(|(own, _)| own == name)
                .map(|(_, body)| body.clone())
                .collect::<Vec<_>>()
        };

        let root = std::env::temp_dir().join(format!("polarity-friends-{}", std::process::id()));
        let backend =
            Backend::open(Folders::under(root.clone()), ArcSecretStore::new(Arc::new(Forgetful::default()))).unwrap();
        assert!(backend.settle_at(&format!("http://127.0.0.1:{port}"), "key"));
        backend.keep_friends();
        assert_eq!(backend.friends(), None);
        let run = |work: std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send>>| {
            backend.runtime.block_on(backend.spawn(work)).unwrap()
        };
        backend
            .runtime
            .block_on(backend.spawn(backend.clone().enter_code("viewer@example.com".into(), "123456".into())))
            .unwrap()
            .unwrap();

        // Nothing is turned on or said by itself.
        until(&backend, "it is known to be off", |circle| circle.is_on == Some(false));
        std::thread::sleep(Duration::from_millis(1200));
        assert!(
            asked("friend_set_presence").is_empty()
                && asked("friend_default_on").is_empty()
                && asked("friend_list").is_empty()
        );

        run(Box::pin(backend.clone().turn_friends(true))).unwrap();
        let circle = until(&backend, "friends are there", |circle| circle.friends.len() == 2);
        assert_eq!((&*circle.code, circle.sees), ("ABCD-2345", vec![Sees::Online, Sees::Party]));
        let bonds: Vec<_> =
            circle.friends.iter().map(|friend| (&*friend.name, friend.bond, friend.there.is_some())).collect();
        assert_eq!(
            bonds,
            [("Bo", Bond::Asks, false), ("Ada", Bond::Friend, true)],
            "nobody sees where somebody is who is no friend yet"
        );
        for _ in 0..200 {
            if !asked("friend_set_presence").is_empty() && !asked("line").is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(asked("friend_set_presence")[0]["state"], json!({ "id": OWN, "seq": 1 }));

        // What plays is only told if the user wants that, and never of a file.
        let playing = |is_file| Playing {
            title: "The Sky".into(),
            id: "tt1".into(),
            episode: Some([1, 2]),
            episode_title: None,
            art: None,
            position: 1.0,
            length: 10.0,
            is_paused: false,
            is_file,
        };
        backend.show(Some(&playing(false)));
        assert_eq!(backend.own_presence(OWN), json!({ "id": OWN }));
        run(Box::pin(backend.clone().let_friends_see(Sees::Watching, true))).unwrap();
        assert_eq!(
            backend.own_presence(OWN)["watching"],
            json!({ "type": "series", "metaId": "tt1", "title": "The Sky", "label": "S1 E2" })
        );
        backend.show(Some(&playing(true)));
        assert_eq!(backend.own_presence(OWN), json!({ "id": OWN }));
        run(Box::pin(backend.clone().let_friends_see(Sees::Online, false))).unwrap();
        assert_eq!(backend.own_presence(OWN), Value::Null);

        // They say what they do, and ask the user into a party. Strangers can not.
        let there = json!({ "id": ADA, "seq": 2, "party": "ABC234" });
        news.send(json!({ "event": "presence", "payload": { "from": ADA, "presence": there } })).unwrap();
        news.send(json!({ "event": "invite", "payload": { "from": ADA, "party": "ABC234" } })).unwrap();
        news.send(json!({ "event": "invite", "payload": { "from": BO, "party": "XYZ234" } })).unwrap();
        let circle = until(&backend, "she asks", |circle| !circle.invites.is_empty());
        assert_eq!(circle.friends[1].there.as_ref().unwrap().party.as_deref(), Some("ABC234"));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(backend.friends().unwrap().invites.iter().map(|invite| &*invite.name).collect::<Vec<_>>(), ["Ada"]);
        backend.drop_invite("ABC234");
        assert!(backend.friends().unwrap().invites.is_empty());

        run(Box::pin(backend.clone().answer_friend(BO.into(), true))).unwrap();
        until(&backend, "both are friends", |circle| circle.friends.iter().all(|friend| friend.bond == Bond::Friend));
        let ask =
            |code: &str| backend.runtime.block_on(backend.spawn(backend.clone().ask_friend(code.into()))).unwrap();
        assert!(ask("wxyz-6789").is_ok() && ask("ABCD2345").is_err() && ask("nope2345").is_err() && ask("hi").is_err());

        // Nobody can be asked into a party that is not there.
        assert!(run(Box::pin(backend.clone().invite_friend(ADA.into()))).is_err() && asked("friend_invite").is_empty());

        // A line that breaks is made anew, and whoever leaves says so.
        news.send(json!("cut")).unwrap();
        for _ in 0..200 {
            if asked("line").len() > 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(asked("line").len() > 1);
        backend.runtime.block_on(backend.leave_friends());
        assert_eq!(asked("friend_set_presence").last().unwrap()["state"], Value::Null);
        assert_eq!(backend.friends(), None);
        run(Box::pin(backend.clone().turn_friends(false))).unwrap_err();
        std::fs::remove_dir_all(&root).ok();
    }
}
