//! The Polarity account: who watches here, and the same library on all of their devices.
//!
//! Lists, progress, playlists, settings and add-ons go to the account. Marks, the sign-ins at other services and
//! films from this computer stay here.

use crate::accounts::told;
use crate::ages::Limit;
use crate::backend::{Backend, Settings, connect_index};
use crate::files;
use crate::security::Factor;
use crate::sync::now;
use crate::words::t;
use polar_account::{AVATARS, SecretsSyncState, avatar_def, is_pin};
use polar_app::{AccountStatus, AppError, TvClaimOutcome};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

/// What the core calls whoever uses the app without an account.
pub(crate) const LOCAL: &str = "local";
/// Wrong tries at a PIN that cost nothing, and how long somebody waits after the next one. That doubles each time.
const FREE_TRIES: u32 = 3;
const FIRST_WAIT: u64 = 30_000;
const LONGEST_WAIT: u64 = 3_600_000;
/// How often it is asked whether somebody said yes on another device.
const ASKING: Duration = Duration::from_secs(3);

/// One of those who watch with the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewer {
    pub id: String,
    pub name: String,
    pub avatar: &'static str,
    pub has_pin: bool,
    /// Which titles are meant for them, if not all.
    pub limit: Option<Limit>,
}

/// How it stands with the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Household {
    /// Who is signed in.
    pub email: Option<String>,
    pub viewers: Vec<Viewer>,
    /// Who watches now.
    pub now: Option<String>,
    /// When all of it was the same here and there, in milliseconds since 1970.
    pub synced: Option<u64>,
    pub is_syncing: bool,
    pub problem: Option<String>,
    pub seal: Seal,
}

/// Whether the keys and add-ons of a viewer can be read at the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seal {
    Open,
    /// Only with the words somebody chose, which this device knows.
    Sealed,
    /// The same, but this device does not know them.
    Shut,
}

/// The two colours of an avatar, and what it is called.
pub fn avatars() -> impl Iterator<Item = (&'static str, [u32; 2])> {
    AVATARS.iter().map(|avatar| (avatar.id, colors(avatar.id)))
}

/// The avatar that `avatar` is a name of, also of those it had before.
pub fn known_avatar(avatar: &str) -> &'static str {
    avatar_def(avatar).id
}

pub fn colors(avatar: &str) -> [u32; 2] {
    let avatar = avatar_def(avatar);
    [avatar.from, avatar.to].map(|color| u32::from_str_radix(&color[1..], 16).unwrap_or(0x808080))
}

/// Why somebody does not get in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// Not that PIN. The next try is taken after this many seconds.
    Pin(u64),
    Said(String),
}

/// The core has only these words for it.
pub(crate) const WRONG_CODE: &str = "That code is wrong or has expired.";

/// Why a code from a mail does not let somebody in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is wrong or too old.
    Code,
    Said(String),
}

/// What the other device calls this one.
const COMPUTER: &str = if cfg!(windows) {
    "Windows PC"
} else if cfg!(target_os = "macos") {
    "Mac"
} else {
    "Linux PC"
};

impl Refused {
    pub fn words(self) -> String {
        match self {
            Self::Code => t("That code is wrong or has expired.").into(),
            Self::Said(words) => words,
        }
    }
}

/// Another device is to say yes to this one.
#[derive(Clone, Debug)]
pub struct Request {
    pub code: String,
    poll: String,
    until: u64,
}

impl Request {
    /// How long the code still works.
    pub fn left(&self) -> Duration {
        Duration::from_millis(self.until.saturating_sub(now()))
    }
}

impl Household {
    pub fn viewer(&self) -> Option<&Viewer> {
        self.viewers.iter().find(|viewer| Some(&viewer.id) == self.now.as_ref())
    }

    /// Whether somebody has to say who they are before anything is shown.
    pub fn asks_who(&self) -> bool {
        self.email.is_some()
            && (self.viewers.len() > 1 || self.viewer().is_none_or(|viewer| viewer.has_pin || viewer.limit.is_some()))
    }

    /// Whether anybody may add somebody. A child could leave its own limit that way.
    pub fn is_open_to_all(&self) -> bool {
        !self.viewers.iter().any(|viewer| viewer.limit.is_some())
    }

    /// Whether anybody may sign out before they said who they are.
    pub fn may_all_leave(&self) -> bool {
        let limited = self.viewers.iter().filter(|viewer| viewer.limit.is_some()).count();
        limited == 0 || limited == self.viewers.len()
    }

    /// Whether whoever watches now may change the account and the others. If all have a limit, somebody has to.
    pub fn may_manage(&self) -> bool {
        self.viewer().is_none_or(|viewer| viewer.limit.is_none())
            || self.viewers.iter().all(|viewer| viewer.limit.is_some())
    }
}

/// How long somebody waits after so many wrong PINs, in milliseconds.
fn wait_after(fails: u32) -> u64 {
    match fails.checked_sub(FREE_TRIES) {
        None => 0,
        Some(more) => FIRST_WAIT.saturating_mul(1 << more.min(20)).min(LONGEST_WAIT),
    }
}

/// `settings` with the look, the movement and the language of `like`.
fn looks_of(like: &Settings, settings: Settings) -> Settings {
    let like = like.clone();
    Settings { color_scheme: like.color_scheme, reduce_motion: like.reduce_motion, language: like.language, ..settings }
}

pub(crate) fn refused(error: AppError) -> Refused {
    match error.to_string() {
        words if words == WRONG_CODE => Refused::Code,
        words => Refused::Said(plain(words)),
    }
}

fn plain(error: impl ToString) -> String {
    t(&error.to_string()).to_owned()
}

impl Backend {
    /// Says where accounts are. A look or a test only knows one it is told of as it starts.
    pub(crate) fn know_household(&self) {
        if let Some(database) = self.dev_database() {
            self.settle_at(&database.url, &database.key);
            return;
        }
        let is_real = self.folders.is_real;
        let address = told(option_env!("POLARITY_ACCOUNTS").filter(|_| is_real), "POLARITY_ACCOUNTS");
        let key = told(option_env!("POLARITY_ACCOUNTS_KEY").filter(|_| is_real), "POLARITY_ACCOUNTS_KEY");
        self.settle_at(&address, &key);
    }

    /// Whoever left before the second step begins anew.
    pub async fn end_owed_step(&self) {
        let _one = self.syncing.lock().await;
        if self.memory().owes_step {
            self.forget_sign_in().await;
        }
    }

    /// Whether somebody is signed in, without allocating the full [`Household`].
    pub(crate) fn is_signed_in(&self) -> bool {
        if self.memory().owes_step {
            return false;
        }
        let status = self.core.account_status();
        status.configured && status.email.is_some()
    }

    /// Who watches now if signed in, without allocating the full [`Household`].
    pub(crate) fn active_viewer(&self) -> Option<String> {
        if self.memory().owes_step {
            return None;
        }
        let status = self.core.account_status();
        (status.configured && status.email.is_some()).then_some(status.active_profile_id).flatten()
    }

    /// `None` if this copy of the app was built without accounts.
    pub fn household(&self) -> Option<Household> {
        let mut status = self.core.account_status();
        // Nobody is in before they showed that it is them.
        if self.memory().owes_step {
            (status.email, status.active_profile_id) = (None, None);
            status.profiles.clear();
        }
        let viewers = status.profiles.into_iter().map(|profile| Viewer {
            avatar: avatar_def(&profile.avatar).id,
            has_pin: profile.lock.as_ref().is_some_and(|lock| lock.pin_hash.is_some()),
            limit: profile
                .lock
                .as_ref()
                .and_then(|lock| Some(Limit { age: lock.viewing_limit?, hides_unrated: lock.hide_unrated })),
            id: profile.id,
            name: profile.name,
        });
        let problem = self.problem.lock().unwrap_or_else(PoisonError::into_inner).clone();
        status.configured.then(|| Household {
            email: status.email,
            viewers: viewers.collect(),
            now: status.active_profile_id,
            synced: status.last_synced_at_ms,
            is_syncing: self.is_syncing.load(Ordering::Acquire),
            problem,
            seal: match status.secrets_state {
                SecretsSyncState::Plain => Seal::Open,
                SecretsSyncState::Sealed => Seal::Sealed,
                SecretsSyncState::Locked => Seal::Shut,
            },
        })
    }

    /// Waits until something about the account is different.
    pub async fn household_changed(&self) {
        self.at_home.notified().await;
    }

    /// Waits until something was changed here that the other devices do not know.
    pub async fn own_changed(&self) {
        self.own.notified().await;
    }

    /// Sends a code of six digits to an address. That is also how somebody gets an account.
    pub async fn send_code(self: Arc<Self>, email: String) -> Result<(), String> {
        self.core.account_send_code(&email, None).await.map_err(plain)
    }

    /// Returns the authenticators of which one is still asked for a code. Until then nobody is in.
    pub async fn enter_code(self: Arc<Self>, email: String, code: String) -> Result<Vec<Factor>, Refused> {
        self.come_in(self.core.account_verify_code(&email, &code)).await
    }

    /// The same with whatever `enter` does to sign in.
    pub(crate) async fn come_in(
        &self,
        enter: impl Future<Output = Result<AccountStatus, AppError>>,
    ) -> Result<Vec<Factor>, Refused> {
        let _one = self.syncing.lock().await;
        if self.memory().owes_step {
            self.forget_sign_in().await;
        }
        *self.before.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.core.settings());
        self.remember(|memory| memory.owes_step = true);
        let owed = match enter.await {
            Ok(_) => {
                self.desk.forget_session();
                self.owed_steps().await
            }
            Err(error) => Err(refused(error)),
        };
        match &owed {
            Ok(owed) if owed.is_empty() => self.arrive(),
            Ok(_) => {}
            // It can have signed in and failed after that.
            Err(_) => self.forget_sign_in().await,
        }
        owed
    }

    /// Lets somebody in who has a code of one of their authenticators.
    pub async fn enter_step(self: Arc<Self>, factor: String, code: String) -> Result<(), Refused> {
        let _one = self.syncing.lock().await;
        self.step_up(&factor, &code).await?;
        self.arrive();
        Ok(())
    }

    pub(crate) async fn forget_sign_in(&self) {
        if self.core.account_status().signed_in
            && let Err(error) = self.core.account_sign_out(false).await
        {
            tracing::error!("still signed in: {error}");
            return;
        }
        self.remember(|memory| memory.owes_step = false);
        self.turn();
    }

    /// Asks for a code that somebody types on a device that is signed in.
    pub async fn ask_other_device(self: Arc<Self>) -> Result<Request, String> {
        let request = self.core.account_tv_start(COMPUTER).await.map_err(plain)?;
        Ok(Request {
            code: polar_account::format_tv_code(&request.code),
            poll: request.poll,
            until: request.expires_at_ms,
        })
    }

    pub async fn wait_for_other_device(self: Arc<Self>, request: Request) -> Result<(), String> {
        while now() < request.until {
            tokio::time::sleep(ASKING).await;
            let before = self.core.settings();
            let _one = self.syncing.lock().await;
            match self.core.account_tv_claim(&request.poll).await {
                // Whoever said yes is in already, so nobody asks for a second step.
                Ok(TvClaimOutcome::Approved(_)) => {
                    *self.before.lock().unwrap_or_else(PoisonError::into_inner) = Some(before);
                    self.arrive();
                    return Ok(());
                }
                Ok(TvClaimOutcome::Pending) => {}
                Ok(TvClaimOutcome::Denied) => return Err(t("The other device said no.").into()),
                Ok(TvClaimOutcome::Expired) => break,
                Err(error) => tracing::info!("no answer about a sign-in: {error}"),
            }
        }
        Err(t("The code ran out. Try again.").into())
    }

    /// Which device waits for a yes to `code`.
    pub async fn look_at_device(self: Arc<Self>, code: String) -> Result<String, String> {
        self.core.account_tv_look(&code).await.map_err(plain)
    }

    pub async fn answer_device(self: Arc<Self>, code: String, is_welcome: bool) -> Result<(), String> {
        self.core.account_tv_answer(&code, is_welcome).await.map_err(plain)
    }

    fn arrive(&self) {
        self.remember(|memory| (memory.took_along, memory.owes_step) = (false, false));
        self.turn();
    }

    /// Another space is the one of the core, and all that goes with it has to follow. Needs to be told on the runtime.
    fn turn(&self) {
        connect_index(&self.core, &self.http);
        self.book.turn_to(&self.core.account_status().active_space);
        self.refused.lock().unwrap_or_else(PoisonError::into_inner).clear();
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.desk.forget_session();
        self.marked.notify_one();
        self.at_home.notify_one();
        self.own.notify_one();
        self.desk.turned.notify_one();
        self.desk.wake.notify_one();
    }

    /// Lets somebody in who says who they are.
    pub async fn open_viewer(self: Arc<Self>, id: String, pin: Option<String>) -> Result<(), No> {
        let known = self.household().and_then(|household| household.viewers.into_iter().find(|viewer| viewer.id == id));
        let viewer = known.ok_or_else(|| No::Said(t("This profile is gone.").into()))?;
        if viewer.has_pin {
            self.try_pin(&id, pin.unwrap_or_default()).await?;
        }
        let _one = self.syncing.lock().await;
        let (before, key) = (self.book.space(), self.core.settings().tmdb_key);
        if before != id {
            self.core.account_select_profile(&id, false).await.map_err(|error| No::Said(plain(error)))?;
        }
        if viewer.limit.is_some() && !self.catalog.knows_ages() {
            // Whoever opened it had a key, and it is the same home.
            if key.is_some() {
                let result = self.change_settings(|settings| (settings.tmdb_key, settings.tmdb_enabled) = (key, true));
                result.map_err(|error| No::Said(plain(error)))?;
            }
            if !self.catalog.knows_ages() {
                if before != id
                    && self
                        .household()
                        .is_some_and(|household| household.viewers.iter().any(|viewer| viewer.id == before))
                {
                    self.core.account_select_profile(&before, false).await.map_err(|error| No::Said(plain(error)))?;
                    connect_index(&self.core, &self.http);
                }
                return Err(No::Said(t("This profile has an age limit, and only TMDB knows the ages. Open a profile that has a TMDB key first.").into()));
            }
        }
        self.turn();
        Ok(())
    }

    /// Takes a PIN, unless there were too many wrong ones just now.
    pub async fn try_pin(&self, id: &str, pin: String) -> Result<(), No> {
        let (fails, until) = self.memory().tries.get(id).copied().unwrap_or_default();
        // A clock that was set back does not make anybody wait for longer.
        let left = until.saturating_sub(now()).min(wait_after(fails));
        if left > 0 {
            return Err(No::Pin(left.div_ceil(1000)));
        }
        if self.core.account_verify_profile_pin_async(id, pin).await {
            self.remember(|memory| {
                memory.tries.remove(id);
            });
            return Ok(());
        }
        let wait = wait_after(fails + 1);
        self.remember(|memory| {
            memory.tries.insert(id.to_owned(), (fails + 1, now() + wait));
        });
        Err(No::Pin(wait / 1000))
    }

    /// Adds somebody. The first one watches at once.
    pub async fn add_viewer(self: Arc<Self>, name: String, avatar: &'static str) -> Result<String, String> {
        let new = self.core.account_create_profile(&name, Some(avatar)).await.map_err(plain)?;
        if self.household().is_some_and(|household| household.now.is_none()) {
            let _one = self.syncing.lock().await;
            self.core.account_select_profile(&new.id, false).await.map_err(plain)?;
            // The app looks as it did a moment ago.
            if let Some(before) = &*self.before.lock().unwrap_or_else(PoisonError::into_inner) {
                self.core.update_settings(looks_of(before, self.core.settings())).map_err(plain)?;
            }
            self.turn();
        }
        self.at_home.notify_one();
        Ok(new.id)
    }

    pub async fn change_viewer(self: Arc<Self>, id: String, name: String, avatar: &'static str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(t("A name has 1 to 40 letters.").into());
        }
        self.core.account_update_profile(&id, Some(name), Some(avatar)).await.map_err(plain)?;
        self.at_home.notify_one();
        Ok(())
    }

    /// Gives a viewer another PIN, or none.
    pub async fn set_pin(self: Arc<Self>, id: String, pin: Option<String>) -> Result<(), String> {
        if pin.as_deref().is_some_and(|pin| !is_pin(pin)) {
            return Err(t("A PIN has 4 digits.").into());
        }
        let known = self.core.account_status().profiles.into_iter().find(|profile| profile.id == id);
        let lock = known.and_then(|profile| profile.lock).unwrap_or_default();
        self.core
            .account_update_profile_lock(&id, Some(pin), lock.viewing_limit, lock.hide_unrated)
            .await
            .map_err(plain)?;
        self.at_home.notify_one();
        Ok(())
    }

    /// Gives a viewer another age limit, or none.
    pub async fn set_limit(self: Arc<Self>, id: String, limit: Option<Limit>) -> Result<(), String> {
        let (age, hides_unrated) = limit.map_or((None, false), |limit| (Some(limit.age), limit.hides_unrated));
        self.core.account_update_profile_lock(&id, None, age, hides_unrated).await.map_err(plain)?;
        self.at_home.notify_one();
        Ok(())
    }

    /// Takes somebody away with all they kept, on every device.
    pub async fn remove_viewer(self: Arc<Self>, id: String) -> Result<(), String> {
        let _one = self.syncing.lock().await;
        self.core.account_delete_profile(&id).await.map_err(plain)?;
        self.turn();
        self.book.forget(&id);
        Ok(())
    }

    /// Signs out on this device. What the account keeps is gone here then, and what was here before is back.
    pub async fn leave_household(self: Arc<Self>) -> Result<(), String> {
        self.clone().sync_account().await;
        let _one = self.syncing.lock().await;
        self.leave_circle().await;
        self.core.account_sign_out(false).await.map_err(plain)?;
        self.turn();
        Ok(())
    }

    /// Deletes the account with all that the server keeps of it, which nobody can bring back.
    pub async fn delete_household(self: Arc<Self>) -> Result<(), String> {
        let _one = self.syncing.lock().await;
        let (server, token) = self.signed_in().await.map_err(plain)?;
        server.rpc(&token, "delete_own_account", &json!({})).await.map_err(plain)?;
        let viewers = self.household().map(|household| household.viewers).unwrap_or_default();
        self.leave_circle().await;
        self.core.account_sign_out(false).await.map_err(plain)?;
        self.turn();
        viewers.iter().for_each(|viewer| self.book.forget(&viewer.id));
        Ok(())
    }

    /// Whether something was watched or kept here before anybody signed in, and nobody said yet what to do with it.
    pub fn has_own_things(&self) -> bool {
        if self.book.space() == LOCAL || self.memory().took_along {
            return false;
        }
        let store = self.core.store.lock().unwrap_or_else(PoisonError::into_inner);
        let is_own = |id: &str| files::path_of(id).is_none();
        store.data.spaces.get(LOCAL).is_some_and(|space| {
            space.library.keys().any(|id| is_own(id))
                || space.progress.values().any(|progress| is_own(&progress.meta_id))
        })
    }

    /// Nobody is asked about it any more.
    pub fn leave_own_things(&self) {
        self.remember(|memory| memory.took_along = true);
    }

    /// Adds what was here before to whoever watches now, also the add-ons and keys.
    pub async fn take_along(self: Arc<Self>) -> Result<(), String> {
        {
            let _one = self.syncing.lock().await;
            let space = self.book.space();
            self.core.account_select_profile(&space, true).await.map_err(plain)?;
            let missing = self.core.account_copy_setup(LOCAL).await.map_err(plain)?;
            if !missing.is_empty() {
                tracing::warn!("{} add-ons did not come along", missing.len());
            }
            // Whoever never changed a setting likes those that were here.
            let before = self.before.lock().unwrap_or_else(PoisonError::into_inner).take();
            let now =
                Settings { tmdb_key: None, omdb_key: None, mdblist_key: None, seekr_key: None, ..self.core.settings() };
            let untouched = looks_of(&now, Settings::default());
            let is_new = serde_json::to_value(now).ok() == serde_json::to_value(untouched).ok();
            if let Some(before) = before.filter(|_| is_new) {
                self.core.update_settings(before).map_err(plain)?;
            }
            self.book.take_along();
            self.leave_own_things();
            self.turn();
        }
        self.sync_account().await;
        Ok(())
    }

    /// What is known of films on this computer is nobody else's business, and says where they are.
    pub(crate) fn own_files_stay(&self) {
        let result = self.core.persist_if(|data| {
            let mut is_any = false;
            for dirty in data.spaces.values_mut().filter_map(|space| space.dirty.as_mut()) {
                let count = dirty.progress.len() + dirty.library.len();
                dirty.progress.retain(|id| files::path_of(id).is_none());
                dirty.library.retain(|id| files::path_of(id).is_none());
                is_any |= count != dirty.progress.len() + dirty.library.len();
            }
            is_any
        });
        if let Err(error) = result {
            tracing::error!("what is known of a file was not saved: {error}");
        }
    }

    /// Makes the account and this device the same. Returns whether something here is different now.
    pub async fn sync_account(self: Arc<Self>) -> bool {
        let is_ready = self.active_viewer().is_some();
        if !is_ready || self.is_syncing.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.at_home.notify_one();
        self.is_behind.store(false, Ordering::Release);
        self.own_files_stay();
        let result = self.core.account_sync_now().await;
        let (is_other, problem) = match result {
            Ok(summary) => {
                if summary.settings_changed {
                    connect_index(&self.core, &self.http);
                }
                // It tells of what came with it as well.
                self.is_behind.store(false, Ordering::Release);
                summary.warnings.iter().for_each(|warning| tracing::warn!("the account: {warning}"));
                let pulled = summary.pulled_library + summary.pulled_progress + summary.hydrated_titles;
                (pulled > 0 || summary.settings_changed, summary.warnings.into_iter().next())
            }
            Err(error) => {
                tracing::warn!("the account: {error}");
                self.is_behind.store(true, Ordering::Release);
                (false, Some(plain(error)))
            }
        };
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = problem;
        self.is_syncing.store(false, Ordering::Release);
        self.at_home.notify_one();
        is_other
    }

    /// Hears who else watches with the account by now.
    pub async fn refresh_viewers(self: Arc<Self>) {
        if self.is_signed_in() {
            if let Err(error) = self.core.account_refresh_profiles().await {
                tracing::warn!("the account: {error}");
            }
            self.at_home.notify_one();
        }
    }

    /// Has nobody read the keys and add-ons at the account without these words.
    pub async fn seal(self: Arc<Self>, words: String) -> Result<(), String> {
        self.core.account_set_passphrase(&words).map_err(plain)?;
        self.sync_account().await;
        Ok(())
    }

    pub async fn unseal(self: Arc<Self>) -> Result<(), String> {
        self.core.account_remove_passphrase().map_err(plain)?;
        self.sync_account().await;
        Ok(())
    }

    /// For words nobody knows any more. What is sealed at the account is given up for what is on this computer.
    pub async fn reset_seal(self: Arc<Self>) -> Result<(), String> {
        self.core.account_reset_secrets().map_err(plain)?;
        self.sync_account().await;
        Ok(())
    }

    /// Opens what was sealed on another device.
    pub async fn open_seal(self: Arc<Self>, words: String) -> Result<(), String> {
        let result = self.core.account_unlock_passphrase(&words).await;
        connect_index(&self.core, &self.http);
        self.at_home.notify_one();
        result.map(|_| ()).map_err(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;
    use crate::marks::{Mark, Marked};
    use crate::secrets::Forgetful;
    use crate::title::Kind;
    use polar_app::ArcSecretStore;
    use polar_library::{LibraryItem, Progress};
    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tokio::io::AsyncWriteExt as _;
    use tokio::net::TcpListener;

    /// The rows of each table, by what makes each of them another one.
    #[derive(Default)]
    struct Tables(BTreeMap<String, BTreeMap<String, Value>>, Vec<Value>);

    impl Tables {
        /// Answers as the server does, as far as anybody asks here.
        fn answer(&mut self, method: &str, target: &str, body: &str) -> (u16, String) {
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            let asked = |name: &str| query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
            let given: Value = serde_json::from_str(body).unwrap_or_default();
            let user = json!({ "id": "user", "email": "viewer@example.com" });
            let session =
                json!({ "access_token": "in", "refresh_token": "again", "expires_in": 3600, "user": user }).to_string();
            match path {
                "/auth/v1/otp" | "/auth/v1/logout" => return (200, "{}".into()),
                "/auth/v1/verify" if given["token"] == "123456" || given["token_hash"] == "yes" => {
                    return (200, session);
                }
                "/auth/v1/user" => return (200, json!({ "id": "user", "factors": self.1 }).to_string()),
                "/auth/v1/factors" => {
                    assert_eq!(given["factor_type"], "totp");
                    let id = format!("factor{}", self.1.len());
                    self.1.push(json!({ "id": id, "factor_type": "totp", "status": "unverified", "friendly_name": given["friendly_name"] }));
                    return (
                        200,
                        json!({ "id": id, "totp": { "uri": "otpauth://totp/a", "secret": "ABCD" } }).to_string(),
                    );
                }
                path if path.starts_with("/auth/v1/factors/") => {
                    let mut parts = path.split('/').skip(4);
                    let (id, act) = (parts.next().unwrap(), parts.next());
                    match (method, act) {
                        ("DELETE", None) => self.1.retain(|factor| factor["id"] != id),
                        (_, Some("challenge")) => return (200, json!({ "id": "challenge" }).to_string()),
                        _ if given["challenge_id"] != "challenge" || given["code"] != "654321" => {
                            return (422, json!({ "error_code": "mfa_verification_failed" }).to_string());
                        }
                        _ => {
                            self.1
                                .iter_mut()
                                .filter(|factor| factor["id"] == id)
                                .for_each(|factor| factor["status"] = json!("verified"));
                            let user = json!({ "id": "user", "email": "viewer@example.com" });
                            return (200, json!({ "access_token": "in", "refresh_token": "newer", "expires_in": 3600, "user": user }).to_string());
                        }
                    }
                    return (200, "{}".into());
                }
                "/auth/v1/verify" => return (403, json!({ "error_code": "otp_expired" }).to_string()),
                "/rest/v1/rpc/polar_every_episode" => return (200, "true".into()),
                "/rest/v1/rpc/delete_own_account" => {
                    *self = Self::default();
                    return (204, String::new());
                }
                "/functions/v1/tv-sign-in" => {
                    let answer = match given["action"].as_str() {
                        Some("start") => json!({ "code": "HJKMNPQR", "poll": "poll", "expiresIn": 60 }),
                        _ => json!({ "state": "approved", "tokenHash": "yes" }),
                    };
                    return (200, answer.to_string());
                }
                _ => {}
            }
            let name = path.trim_start_matches("/rest/v1/");
            let rows = self.0.entry(name.to_owned()).or_default();
            let row = asked("id").or(asked("profile_id")).map(|id| id.trim_start_matches("eq.").to_owned());
            let is_own = |known: &Value| row.is_none() || [&known["id"], &known["profile_id"]].contains(&&json!(row));
            let new = if given.is_array() { given.as_array().cloned().unwrap() } else { vec![given.clone()] };
            let now = "2026-12-01T12:00:00.000Z";
            match method {
                "GET" => {}
                "DELETE" => rows.retain(|_, known| !is_own(known)),
                "PATCH" => rows.values_mut().filter(|known| is_own(known)).for_each(|known| {
                    for (name, value) in given.as_object().unwrap() {
                        known[name] = value.clone();
                    }
                }),
                _ => {
                    for mut new in new {
                        new["synced_at"] = json!(now);
                        if name == "profiles" {
                            new["id"] = json!(format!("viewer-{}", rows.len() + 1));
                            (new["pin_hash"], new["viewing_limit"]) = (Value::Null, Value::Null);
                        }
                        let key = ["profile_id", "id", "meta_id"].map(|part| new[part].to_string()).join(" ");
                        rows.insert(key, new);
                    }
                }
            }
            let shown: Vec<_> = rows.values().filter(|known| is_own(known)).cloned().collect();
            (
                200,
                if method == "POST" && name == "profiles" {
                    json!([shown.last()]).to_string()
                } else {
                    json!(shown).to_string()
                },
            )
        }
    }

    struct Home {
        root: PathBuf,
        backend: Arc<Backend>,
        tables: Arc<Mutex<Tables>>,
    }

    impl Home {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("polarity-home-{name}-{}", std::process::id()));
            let backend =
                Backend::open(Folders::under(root.clone()), ArcSecretStore::new(Arc::new(Forgetful::default())))
                    .unwrap();
            let tables = Arc::new(Mutex::new(Tables::default()));
            let port = backend.runtime.block_on(async {
                let door = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
                let port = door.local_addr().unwrap().port();
                let tables = tables.clone();
                tokio::spawn(async move {
                    while let Ok((mut stream, _)) = door.accept().await {
                        let tables = tables.clone();
                        tokio::spawn(async move {
                            let Some((method, target, body)) = crate::accounts::read(&mut stream).await else { return };
                            let (status, words) = tables.lock().unwrap().answer(&method, &target, &body);
                            let head = format!("HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", words.len());
                            stream.write_all((head + &words).as_bytes()).await.ok();
                        });
                    }
                });
                port
            });
            assert!(backend.settle_at(&format!("http://127.0.0.1:{port}"), "key"));
            Self { root, backend, tables }
        }

        fn wait<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> T {
            self.backend.runtime.block_on(self.backend.spawn(work)).unwrap()
        }

        fn sign_in(&self) {
            self.wait(self.backend.clone().enter_code("viewer@example.com".into(), "123456".into())).unwrap();
        }

        fn rows(&self, table: &str) -> Vec<Value> {
            self.tables.lock().unwrap().0.get(table).map(|rows| rows.values().cloned().collect()).unwrap_or_default()
        }

        fn keep(&self, id: &str) {
            let item = LibraryItem {
                id: id.into(),
                ty: "movie".into(),
                name: "The Sky Film".into(),
                poster: None,
                added_at: 5,
                updated_at: 5,
            };
            self.backend.core.toggle_library(item).unwrap();
        }

        fn watch(&self, id: &str) {
            let progress = json!({ "metaId": id, "videoId": id, "type": "movie", "name": "The Sky Film", "position": 600.0, "duration": 6000.0, "updatedAt": 0 });
            self.backend.keep_place(serde_json::from_value::<Progress>(progress).unwrap());
        }

        fn rate(&self, id: &str, score: u8) {
            let title =
                Marked { kind: Kind::Movie, name: "The Sky Film".into(), art: None, anime: false, marks: Vec::new() };
            self.backend.book.open_page().put(id, title, Mark { score, ..Mark::default() });
        }

        fn kept(&self) -> Vec<String> {
            self.backend.core.library().into_iter().map(|item| item.id).collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.root).ok();
        }
    }

    #[test]
    fn everybody_has_their_own_things() {
        let home = Home::new("own");
        home.keep("tt1");
        home.rate("tt1", 80);
        let wrong = home.wait(home.backend.clone().enter_code("viewer@example.com".into(), "000000".into()));
        assert_eq!(wrong, Err(Refused::Code));
        home.sign_in();
        let household = home.backend.household().unwrap();
        assert_eq!(
            (household.email.as_deref(), household.viewers.len(), household.asks_who()),
            (Some("viewer@example.com"), 0, true)
        );

        let first = home.wait(home.backend.clone().add_viewer("Ada".into(), "ember")).unwrap();
        assert!(!home.backend.household().unwrap().asks_who(), "who is alone is not asked");
        assert!(home.kept().is_empty() && home.backend.marked().is_empty() && home.backend.has_own_things());
        home.wait(home.backend.clone().take_along()).unwrap();
        assert_eq!((home.kept(), home.backend.marked()["tt1"].halves()), (vec!["tt1".to_owned()], Some(8)));
        assert!(!home.backend.has_own_things());
        assert_eq!(home.rows("library").len(), 1);

        let second = home.wait(home.backend.clone().add_viewer("Bo".into(), "bo")).unwrap();
        assert_eq!(
            home.backend.household().unwrap().now.as_deref(),
            Some(&*first),
            "somebody new does not take the place"
        );
        home.wait(home.backend.clone().open_viewer(second.clone(), None)).unwrap();
        assert!(home.kept().is_empty() && home.backend.marked().is_empty());
        home.rate("tt2", 40);
        home.wait(home.backend.clone().open_viewer(first.clone(), None)).unwrap();
        assert_eq!(home.backend.marked().into_keys().collect::<Vec<_>>(), ["tt1"]);
        home.wait(home.backend.clone().open_viewer(second.clone(), None)).unwrap();
        assert_eq!(home.backend.marked().into_keys().collect::<Vec<_>>(), ["tt2"]);

        home.wait(home.backend.clone().remove_viewer(second)).unwrap();
        assert_eq!(home.backend.household().unwrap().now, Some(first));
        home.wait(home.backend.clone().leave_household()).unwrap();
        let household = home.backend.household().unwrap();
        assert_eq!((household.email, household.viewers.len()), (None, 0));
        assert_eq!(
            (home.kept(), home.backend.marked().len()),
            (vec!["tt1".to_owned()], 1),
            "what was here before is back"
        );
    }

    #[test]
    fn a_deleted_account_leaves_nothing_but_what_was_here_before() {
        let home = Home::new("delete");
        home.keep("tt1");
        home.sign_in();
        for name in ["Ada", "Bo"] {
            let id = home.wait(home.backend.clone().add_viewer(name.into(), "ember")).unwrap();
            home.wait(home.backend.clone().open_viewer(id, None)).unwrap();
            home.keep("tt2");
            home.rate("tt2", 40);
        }
        home.wait(home.backend.clone().sync_account());
        assert_eq!((home.rows("profiles").len(), home.rows("library").len()), (2, 1));

        home.wait(home.backend.clone().delete_household()).unwrap();
        assert!(home.rows("profiles").is_empty());
        let household = home.backend.household().unwrap();
        assert_eq!((household.email, household.viewers.len(), household.now), (None, 0, None));
        assert_eq!((home.kept(), home.backend.marked().len()), (vec!["tt1".to_owned()], 0));
        let marks = |folder: &std::path::Path| {
            let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
            files.filter(|file| file.file_name().to_string_lossy().contains("viewer-")).count()
        };
        assert_eq!(marks(&home.backend.folders.data), 0, "their marks are gone as well");

        // Nobody is signed in any more, so there is nothing to delete.
        assert!(home.wait(home.backend.clone().delete_household()).is_err());
    }

    #[test]
    fn another_device_goes_on_with_it_but_never_hears_of_files() {
        let home = Home::new("devices");
        let request = home.wait(home.backend.clone().ask_other_device()).unwrap();
        assert_eq!(request.code, "HJKM-NPQR");
        home.wait(home.backend.clone().wait_for_other_device(request)).unwrap();
        let id = home.wait(home.backend.clone().add_viewer("Ada".into(), "ember")).unwrap();
        home.watch("tt1");
        home.watch("file:C:\\Films\\The Sky Film.mkv");
        assert!(home.backend.is_behind.load(Ordering::Acquire));
        home.wait(home.backend.clone().sync_account());
        assert!(!home.backend.is_behind.load(Ordering::Acquire));
        let rows = home.rows("progress");
        assert_eq!(rows.iter().map(|row| row["meta_id"].as_str().unwrap()).collect::<Vec<_>>(), ["tt1"]);
        assert_eq!(home.backend.core.continue_watching().len(), 2, "here it is known");

        // What was here before goes along, but not that either.
        home.wait(home.backend.clone().leave_household()).unwrap();
        home.watch("file:C:\\Films\\Other.mkv");
        home.sign_in();
        assert!(!home.backend.has_own_things(), "a file is nothing to take along");
        home.wait(home.backend.clone().take_along()).unwrap();
        assert_eq!(home.rows("progress").len(), 1);
        assert_eq!(home.backend.household().unwrap().now.as_deref(), Some(&*id));
        let told = home
            .tables
            .lock()
            .unwrap()
            .0
            .values()
            .flat_map(BTreeMap::values)
            .any(|row| row.to_string().contains("Films"));
        assert!(!told);
    }

    #[test]
    fn a_pin_is_asked_and_guessing_takes_long() {
        let home = Home::new("pin");
        home.sign_in();
        let id = home.wait(home.backend.clone().add_viewer("Ada".into(), "ember")).unwrap();
        assert!(home.wait(home.backend.clone().set_pin(id.clone(), Some("12".into()))).is_err());
        home.wait(home.backend.clone().set_pin(id.clone(), Some("1234".into()))).unwrap();
        assert!(home.backend.household().unwrap().asks_who());
        let open = |pin: &str| home.wait(home.backend.clone().open_viewer(id.clone(), Some(pin.into())));
        assert_eq!([open("0000"), open("0001"), open("0002")], [Err(No::Pin(0)), Err(No::Pin(0)), Err(No::Pin(30))]);
        assert!(matches!(open("1234"), Err(No::Pin(1..=30))), "also the right one has to wait");
        home.backend.remember(|memory| memory.tries.get_mut(&id).unwrap().1 = 0);
        assert_eq!(open("1234"), Ok(()));
        assert!(home.backend.memory().tries.is_empty());
    }

    #[test]
    fn nobody_is_in_before_the_second_step() {
        let home = Home::new("step");
        let own = || home.backend.clone();
        home.sign_in();
        let new = home.wait(own().add_factor(None)).unwrap();
        assert_eq!((&*new.link, &*new.secret), ("otpauth://totp/a", "ABCD"));
        assert!(home.wait(own().factors()).unwrap().is_empty(), "it did not show a code yet");
        assert_eq!(home.wait(own().confirm_factor(new.id.clone(), "111111".into())), Err(Refused::Code));
        home.wait(own().confirm_factor(new.id.clone(), "654321".into())).unwrap();
        home.wait(own().leave_household()).unwrap();

        let enter = || home.wait(own().enter_code("viewer@example.com".into(), "123456".into())).unwrap();
        let asked = enter();
        assert_eq!(asked.iter().map(|factor| &*factor.name).collect::<Vec<_>>(), ["Authenticator 1"]);
        let is_in = || home.backend.household().unwrap().email.is_some();
        assert!(!is_in() && home.backend.core.account_status().signed_in);
        assert_eq!(home.wait(own().enter_step(new.id.clone(), "111111".into())), Err(Refused::Code));
        home.wait({
            let own = own();
            async move { own.end_owed_step().await }
        });
        assert!(!is_in() && !home.backend.core.account_status().signed_in, "who goes away is out");
        enter();
        home.wait(own().enter_step(new.id.clone(), "654321".into())).unwrap();
        assert!(is_in() && !home.backend.memory().owes_step);

        assert_eq!(
            home.wait(own().drop_factors(vec![new.id.clone()], (new.id.clone(), "0".into()))),
            Err(Refused::Code)
        );
        home.wait(own().drop_factors(vec![new.id.clone()], (new.id, "654321".into()))).unwrap();
        assert!(home.wait(own().factors()).unwrap().is_empty());
    }

    #[test]
    fn a_limit_hides_what_is_above_it_and_needs_a_key() {
        let home = Home::new("limit");
        let own = || home.backend.clone();
        home.sign_in();
        let grown = home.wait(own().add_viewer("Ada".into(), "ember")).unwrap();
        let child = home.wait(own().add_viewer("Bo".into(), "bo")).unwrap();
        home.wait(own().set_limit(child.clone(), Some(Limit { age: 12, hides_unrated: true }))).unwrap();
        assert!(home.backend.household().unwrap().may_manage() && !home.backend.household().unwrap().is_open_to_all());
        assert!(matches!(home.wait(own().open_viewer(child.clone(), None)), Err(No::Said(_))), "nobody knows an age");
        assert_eq!(home.backend.household().unwrap().now.as_deref(), Some(&*grown), "whoever watched goes on");

        home.backend
            .change_settings(|settings| settings.tmdb_key = Some("0123456789abcdef0123456789abcdef".into()))
            .unwrap();
        home.wait(own().open_viewer(child.clone(), None)).unwrap();
        assert!(home.backend.catalog.knows_ages() && home.backend.catalog.has_limit());
        assert!(!home.backend.household().unwrap().may_manage());
        let title = |id: u64| {
            let preview = polar_addon::MetaPreview {
                id: format!("tmdb:{id}"),
                ty: "movie".into(),
                name: "A film".into(),
                ..Default::default()
            };
            crate::title::Title::from_preview(preview)
        };
        for (id, age) in [(1, Some("PG")), (2, Some("R")), (3, None)] {
            home.backend.catalog.know(&title(id), age);
        }
        let sees = |id| {
            home.wait({
                let own = own();
                async move { own.catalog.may_see(&title(id)).await }
            })
        };
        assert_eq!([sees(1), sees(2), sees(3)], [true, false, false]);
        home.wait(own().open_viewer(grown, None)).unwrap();
        assert_eq!([sees(1), sees(2), sees(3)], [true; 3]);
    }

    #[test]
    fn waiting_doubles_up_to_an_hour() {
        assert_eq!([0, 2, 3, 4, 40].map(wait_after), [0, 0, 30_000, 60_000, 3_600_000]);
        assert_eq!(
            (colors("ember"), colors("amber"), avatars().count() > 10),
            ([0xc2410c, 0xfacc15], [0xc2410c, 0xfacc15], true)
        );
    }
}
