//! Builds of the dev channel have no accounts built in, so that nobody tries something out on those of others.
//! Whoever works on the app pastes a code with the address of a database for that. Only they see any of this, so
//! it is all in English.

use crate::backend::Backend;
use crate::channel::IS_DEV;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use polar_app::ArcSecretStore;
use polar_app::core::MAX_SECRET_ENTRY;
use polar_library::keychain::Chunked;
use serde::Deserialize;
use std::sync::Arc;

/// Where the code is among the secrets, and how it begins. Both are as in the app before this one.
pub(crate) const PLACE: &str = "polar.devdb";
const START: &str = "polarity-db:";

#[derive(Debug, PartialEq, Deserialize)]
pub(crate) struct Database {
    pub url: String,
    pub key: String,
}

fn open(code: &str) -> Result<Database, &'static str> {
    let code: String = code.split_whitespace().collect();
    let packed = code.strip_prefix(START).ok_or("A connection code starts with polarity-db:")?;
    let read = || serde_json::from_slice::<Database>(&URL_SAFE_NO_PAD.decode(packed).ok()?).ok();
    let mut database = read().ok_or("That code isn't complete. Copy the whole code and paste it again.")?;
    database.url.truncate(database.url.trim_end_matches('/').len());
    match problem(&database) {
        Some(problem) => Err(problem),
        None => Ok(database),
    }
}

/// Why nobody may connect to it. A key that opens everything must never be in an app.
fn problem(Database { url, key }: &Database) -> Option<&'static str> {
    let is_name = |name: &str| {
        (1..=63).contains(&name.len())
            && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    if !url.strip_prefix("https://").and_then(|rest| rest.strip_suffix(".supabase.co")).is_some_and(is_name) {
        return Some("The database address should look like https://<project>.supabase.co.");
    }
    if key.starts_with("sb_secret_") {
        return Some("That's a secret key. Use the project's publishable key.");
    }
    let is_plain = |rest: &str| {
        !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    };
    match role(key).as_deref() {
        _ if key.strip_prefix("sb_publishable_").is_some_and(is_plain) => None,
        Some("anon") => None,
        Some("service_role") => Some("That's the service role key, a secret. Use the project's publishable key."),
        _ => Some("The key should be the project's publishable key (sb_publishable_…)."),
    }
}

/// Whose key it is, for the older kind of them.
fn role(key: &str) -> Option<String> {
    let mut parts = key.split('.');
    let (_, claims, _, None) = (parts.next()?, parts.next()?, parts.next()?, parts.next()) else { return None };
    let claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()?;
    claims["role"].as_str().map(str::to_owned)
}

fn kept(secrets: &ArcSecretStore) -> Option<Database> {
    let code = Chunked::new(secrets.clone(), MAX_SECRET_ENTRY).get(PLACE).ok()??;
    open(std::str::from_utf8(&code).ok()?).ok()
}

impl Backend {
    /// The database somebody connected this build to. All other builds know theirs.
    pub(crate) fn dev_database(&self) -> Option<Database> {
        IS_DEV.then(|| kept(&self.secrets)).flatten()
    }

    /// Where it is.
    pub fn dev_database_host(&self) -> Option<String> {
        self.dev_database().map(|database| database.url.trim_start_matches("https://").to_owned())
    }

    /// From the next start on the app is at the database of `code`, or at none. Whoever is signed in is so at the
    /// one before.
    pub async fn connect_dev_database(self: Arc<Self>, code: Option<String>) -> Result<(), String> {
        if let Some(code) = &code {
            open(code)?;
        }
        let _one = self.syncing.lock().await;
        self.forget_sign_in().await;
        let secrets = Chunked::new(self.secrets.clone(), MAX_SECRET_ENTRY);
        let done = match code {
            Some(code) => secrets.set(PLACE, code.as_bytes()),
            None => secrets.delete(PLACE),
        };
        done.map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::Forgetful;

    fn code(url: &str, key: &str) -> String {
        let words = serde_json::json!({ "url": url, "key": key }).to_string();
        format!("{START}{}", URL_SAFE_NO_PAD.encode(words))
    }

    #[test]
    fn a_code_leads_to_a_database_and_never_has_a_secret_key() {
        let url = "https://example-project.supabase.co";
        let older = |role: &str| {
            let claims = serde_json::json!({ "role": role }).to_string();
            format!("head.{}.sign", URL_SAFE_NO_PAD.encode(claims))
        };
        for key in ["sb_publishable_example-1_a".to_owned(), older("anon")] {
            assert_eq!(open(&code(url, &key)), Ok(Database { url: url.into(), key }));
        }
        let whole = code(&format!("{url}/"), "sb_publishable_example");
        let (start, end) = whole.split_at(30);
        assert_eq!(open(&format!("  {start}\r\n {end}\n")).unwrap().url, url, "mail programs break lines");

        for (code, why) in [
            (end.to_owned(), "starts with"),
            (start.to_owned(), "isn't complete"),
            (START.to_owned(), "isn't complete"),
            (code("http://example-project.supabase.co", "sb_publishable_example"), "address"),
            (code("https://example.com/.supabase.co", "sb_publishable_example"), "address"),
            (code(url, "sb_secret_example"), "secret key"),
            (code(url, &older("service_role")), "service role"),
            (code(url, &older("somebody")), "publishable"),
            (code(url, "sb_publishable_"), "publishable"),
        ] {
            assert!(open(&code).unwrap_err().contains(why), "{code}: {why}");
        }
    }

    #[test]
    fn it_is_where_the_app_before_this_one_left_it() {
        let secrets = ArcSecretStore::new(Arc::new(Forgetful::default()));
        assert_eq!(kept(&secrets), None);
        let code = code("https://example-project.supabase.co", "sb_publishable_example");
        Chunked::new(secrets.clone(), MAX_SECRET_ENTRY).set("polar.devdb", code.as_bytes()).unwrap();
        assert_eq!(kept(&secrets), open(&code).ok());
        assert_eq!(kept(&ArcSecretStore::unavailable()), None);
    }
}
