//! The sign-in, keys and the links of add-ons where the system keeps secrets, away from the files: the Credential
//! Manager of Windows, the keychain of macOS or the Secret Service of Linux.

use crate::channel::OWN;
use crate::folders::Folders;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use polar_app::ArcSecretStore;
use polar_library::keychain::{SecretStore, StoreError};
use polar_library::saver::write_atomic;
use polar_library::vault;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

const FILE: &str = "secrets.json";

/// A long value is several entries, and two writers must not mix theirs.
/// Reads are cached in memory under the same lock to avoid repeated OS IPC.
#[derive(Default)]
struct System(Mutex<HashMap<String, Option<Vec<u8>>>>);

fn told(error: keyring::Error) -> StoreError {
    use keyring::Error;
    match error {
        Error::NoDefaultStore
        | Error::NotSupportedByStore(_)
        | Error::NoStorageAccess(_)
        | Error::PlatformFailure(_) => StoreError::Unavailable(error.to_string()),
        other => StoreError::Failed(other.to_string()),
    }
}

impl SecretStore for System {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = cache.get(name) {
            return Ok(cached.clone());
        }
        let fetched = match keyring::Entry::new(OWN.service, name).and_then(|entry| entry.get_secret()) {
            Ok(secret) => Some(secret),
            Err(keyring::Error::NoEntry) => None,
            Err(error) => return Err(told(error)),
        };
        cache.insert(name.to_owned(), fetched.clone());
        Ok(fetched)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let result = keyring::Entry::new(OWN.service, name).and_then(|entry| entry.set_secret(value)).map_err(told);
        if result.is_ok() {
            cache.insert(name.to_owned(), Some(value.to_owned()));
        } else {
            cache.remove(name);
        }
        result
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let result = match keyring::Entry::new(OWN.service, name).and_then(|entry| entry.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(told(error)),
        };
        if result.is_ok() {
            cache.insert(name.to_owned(), None);
        } else {
            cache.remove(name);
        }
        result
    }
}

/// Gone as soon as the app ends.
#[derive(Default)]
pub struct Forgetful(Mutex<HashMap<String, Vec<u8>>>);

impl SecretStore for Forgetful {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).get(name).cloned())
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(name.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(name);
        Ok(())
    }
}

/// A file only the user can read, for a computer without a place for secrets. Keys and links stay with the
/// settings then, where the core puts them.
struct InFile {
    path: PathBuf,
    /// What they are, by name and in Base64.
    all: Mutex<BTreeMap<String, String>>,
}

impl InFile {
    fn open(path: PathBuf) -> Self {
        let all = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { path, all: Mutex::new(all) }
    }

    /// Without the file if there is nothing to keep.
    fn write(&self, all: &BTreeMap<String, String>) -> Result<(), StoreError> {
        let written = if all.is_empty() {
            match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            serde_json::to_vec(all).map_err(Into::into).and_then(|bytes| write_atomic(&self.path, &bytes))
        };
        written.map_err(|error| StoreError::Failed(error.to_string()))
    }

    /// Hands everything over once the system has a place for it.
    fn move_to(&self, system: &impl SecretStore) -> Result<(), StoreError> {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some((name, value)) = all.first_key_value() {
            if let Ok(value) = STANDARD.decode(value) {
                system.set(name, &value)?;
            }
            all.pop_first();
            self.write(&all)?;
        }
        Ok(())
    }
}

/// The core only leaves keys and links in its own file if nobody else takes them.
fn refuse_keys(name: &str) -> Result<(), StoreError> {
    if name == vault::NAME { Err(StoreError::Unavailable("this computer has no place for it".into())) } else { Ok(()) }
}

impl SecretStore for InFile {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        refuse_keys(name)?;
        let all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        let value = all.get(name).map(|value| STANDARD.decode(value)).transpose();
        value.map_err(|error| StoreError::Failed(error.to_string()))
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
        refuse_keys(name)?;
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        all.insert(name.to_owned(), STANDARD.encode(value));
        self.write(&all)
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        refuse_keys(name)?;
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        if all.remove(name).is_some() { self.write(&all) } else { Ok(()) }
    }
}

/// Whether the system has a place for secrets that it does not ask for again and again.
#[cfg(windows)]
fn has_place() -> bool {
    true
}

/// macOS gives a secret back to the very program that kept it. One that nobody signed is another one after each
/// update, and the user would have to type their password for every secret.
#[cfg(target_os = "macos")]
fn has_place() -> bool {
    use security_framework::os::macos::code_signing::{Flags, SecCode};
    let is_signed = || {
        let of_somebody = "anchor apple generic".parse()?;
        SecCode::for_self(Flags::NONE)?.check_validity(Flags::NONE, &of_somebody)
    };
    is_signed().is_ok()
}

/// Not every desktop has one that runs.
#[cfg(target_os = "linux")]
fn has_place() -> bool {
    let asked = keyring::Entry::new(OWN.service, "polar.auth").and_then(|entry| entry.get_secret());
    matches!(asked, Ok(_) | Err(keyring::Error::NoEntry))
}

/// Where the secrets of the app are. With a folder of its own to work in, such as for a test, it keeps
/// them in that folder, and a sign-in only until it ends.
pub fn store(folders: &Folders) -> ArcSecretStore {
    if !folders.is_real {
        let has_stand_in = cfg!(debug_assertions)
            && std::env::var_os("POLARITY_ACCOUNTS")
                .is_some_and(|address| address.to_string_lossy().starts_with("http://127.0.0.1"));
        return if has_stand_in {
            ArcSecretStore::new(Arc::new(Forgetful::default()))
        } else {
            ArcSecretStore::unavailable()
        };
    }
    let file = InFile::open(folders.data.join(FILE));
    if !has_place() {
        return ArcSecretStore::new(Arc::new(file));
    }
    let system = System::default();
    match file.move_to(&system) {
        Ok(()) => ArcSecretStore::new(Arc::new(system)),
        Err(error) => {
            tracing::warn!("the system did not take what was in a file: {error}");
            ArcSecretStore::new(Arc::new(file))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polar_app::core::MAX_SECRET_ENTRY;
    use polar_library::keychain::Chunked;

    #[test]
    fn a_file_keeps_secrets_until_the_system_does() {
        let path = std::env::temp_dir().join(format!("polarity-secrets-{}", std::process::id())).join(FILE);
        let long = vec![7; MAX_SECRET_ENTRY + 1];
        let store = Chunked::new(InFile::open(path.clone()), MAX_SECRET_ENTRY);
        assert_eq!(store.get("a"), Ok(None));
        store.set("a", b"one").unwrap();
        store.set("b", &long).unwrap();
        assert!(matches!(store.get(vault::NAME), Err(StoreError::Unavailable(_))));
        assert!(matches!(store.set(vault::NAME, b"key"), Err(StoreError::Unavailable(_))));
        assert!(!std::fs::read_to_string(&path).unwrap().contains("one"), "nobody reads it in passing");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let again = InFile::open(path.clone());
        let system = Forgetful::default();
        again.move_to(&system).unwrap();
        assert!(!path.exists(), "it is in one place");
        let system = Chunked::new(system, MAX_SECRET_ENTRY);
        assert_eq!((system.get("a"), system.get("b")), (Ok(Some(b"one".to_vec())), Ok(Some(long))));

        let store = InFile::open(path.clone());
        store.set("a", b"two").unwrap();
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert!(!path.exists() && store.get("a") == Ok(None));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
