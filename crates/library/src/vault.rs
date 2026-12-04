//! API keys and add-on links kept in the system's keychain instead of the data file (#195).
//!
//! `polarity.json` is readable by every program the user runs. Where there is a keychain, the
//! secrets in it (the settings' API keys and every installed add-on's link) go into one keychain
//! entry, [`NAME`], and the file keeps the rest with those fields emptied and
//! `secretsInKeychain: true`. Where there is none (a Linux desktop without a Secret Service, phone
//! builds for now) or it refuses, they stay in the file, as before.
//!
//! The file is written after the keychain, so a crash between the two leaves a file whose secrets
//! are older than the keychain's; at start-up a secret in the file wins over the keychain's (it was
//! written while the keychain refused, or by an older build), and the keychain fills only what the
//! file left empty. When the keychain can't be read at start-up the file says nothing about what
//! is in it, so it is never written over in that run: secrets entered meanwhile stay in the file
//! and move into the keychain at a later start.
//!
//! An add-on's link is filed under its manifest id (`id#n` for the n-th add-on with the same id):
//! links don't change once installed, and the id is in the file next to the emptied link.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::keychain::{Chunked, SecretStore, StoreError};

/// The keychain entry holding them.
pub const NAME: &str = "polar.vault";

/// The settings fields holding an API key, as `polarity.json` names them.
pub const KEY_FIELDS: [&str; 4] = ["tmdbKey", "seekrKey", "mdblistKey", "omdbKey"];

/// The file's flag: its secrets are in the keychain.
pub const FLAG: &str = "secretsInKeychain";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets {
    /// Settings field -> key, only the ones set.
    pub keys: BTreeMap<String, String>,
    /// `id#n` -> link.
    pub addons: BTreeMap<String, String>,
}

impl Secrets {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.addons.is_empty()
    }

    /// What `file` (the data file as JSON) holds.
    pub fn of(file: &Value) -> Self {
        Self::of_excluding(file, &[])
    }

    /// What `file` holds, leaving out add-ons whose URLs are public and bundled with the app.
    pub fn of_excluding(file: &Value, public_addons: &[&str]) -> Self {
        let mut secrets = Secrets::default();
        for field in KEY_FIELDS {
            if let Some(key) = file.pointer(&format!("/settings/{field}")).and_then(Value::as_str) {
                if !key.is_empty() {
                    secrets.keys.insert(field.into(), key.into());
                }
            }
        }
        for_each_addon(file, |slot, url| {
            if !url.is_empty() && !public_addons.contains(&url) {
                secrets.addons.insert(slot, url.into());
            }
        });
        secrets
    }

    /// The link filed for the add-on at `slot` (see [`slots`]).
    pub fn addon(&self, slot: &str) -> Option<&str> {
        self.addons.get(slot).map(String::as_str)
    }

    pub fn key(&self, field: &str) -> Option<&str> {
        self.keys.get(field).map(String::as_str)
    }
}

/// The `id#n` slot of each add-on, in order, given their manifest ids in order.
pub fn slots<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    ids.into_iter()
        .map(|id| {
            let n = seen.entry(id).or_default();
            *n += 1;
            format!("{id}#{}", *n - 1)
        })
        .collect()
}

fn for_each_addon(file: &Value, mut f: impl FnMut(String, &str)) {
    let Some(addons) = file.get("addons").and_then(Value::as_array) else { return };
    let ids = addons.iter().map(|a| a.pointer("/manifest/id").and_then(Value::as_str).unwrap_or(""));
    for (slot, addon) in slots(ids).into_iter().zip(addons) {
        f(slot, addon.get("manifestUrl").and_then(Value::as_str).unwrap_or(""));
    }
}

/// Empties every secret field of `file` (keeping public bundled add-on URLs) and sets its flag.
fn strip(file: &mut Value, public_addons: &[&str]) {
    if let Some(settings) = file.get_mut("settings").and_then(Value::as_object_mut) {
        for field in KEY_FIELDS {
            if settings.contains_key(field) {
                settings.insert(field.into(), Value::Null);
            }
        }
    }
    if let Some(addons) = file.get_mut("addons").and_then(Value::as_array_mut) {
        for addon in addons {
            if let Some(addon) = addon.as_object_mut() {
                let url = addon.get("manifestUrl").and_then(Value::as_str).unwrap_or("");
                if !public_addons.contains(&url) {
                    addon.insert("manifestUrl".into(), Value::String(String::new()));
                }
            }
        }
    }
    set_flag(file, true);
}

fn set_flag(file: &mut Value, on: bool) {
    if let Some(file) = file.as_object_mut() {
        file.insert(FLAG.into(), Value::Bool(on));
    }
}

/// Where this device's secrets are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    Keychain,
    /// In the data file: there is no keychain, or it refused.
    File,
    /// The file says the keychain has them, but it couldn't be read this run.
    Unreadable,
}

/// The keychain side of the data file, for one run.
pub struct Vault<S> {
    keys: Chunked<S>,
    place: Place,
    /// The secrets last put in the keychain, or last refused by it; `None` = try at the next save.
    last: Option<Secrets>,
    /// Public bundled add-on URLs that stay in the data file rather than triggering keychain writes.
    public_addons: &'static [&'static str],
}

impl<S: SecretStore> Vault<S> {
    /// Reads the keychain when the file's flag says to and returns what to fill in: the keychain's
    /// secrets the file doesn't have itself. `file` is the data file as read.
    pub fn open(keys: Chunked<S>, file: &Value) -> (Self, Secrets) {
        Self::open_with_public(keys, file, &[])
    }

    /// Like [`Vault::open`], keeping `public_addons` out of the keychain so a fresh install with
    /// only bundled public add-ons never touches the system keychain.
    pub fn open_with_public(keys: Chunked<S>, file: &Value, public_addons: &'static [&'static str]) -> (Self, Secrets) {
        let in_file = Secrets::of_excluding(file, public_addons);
        let flagged = file.get(FLAG).and_then(Value::as_bool).unwrap_or(false);
        if !flagged {
            return (Vault { keys, place: Place::File, last: None, public_addons }, Secrets::default());
        }
        match read(&keys) {
            Ok(stored) => {
                let stored = stored.unwrap_or_default();
                let diff = |src: &BTreeMap<String, String>, have: &BTreeMap<String, String>| {
                    src.iter().filter(|(k, _)| !have.contains_key(*k)).map(|(k, v)| (k.clone(), v.clone())).collect()
                };
                let missing =
                    Secrets { keys: diff(&stored.keys, &in_file.keys), addons: diff(&stored.addons, &in_file.addons) };
                let last = in_file.is_empty().then_some(stored);
                (Vault { keys, place: Place::Keychain, last, public_addons }, missing)
            }
            Err(_) => (Vault { keys, place: Place::Unreadable, last: None, public_addons }, Secrets::default()),
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// Before `file` (the data file about to be written) is saved: its secrets go into the
    /// keychain when it takes them, and out of `file`. On a keychain error `file` keeps them and
    /// the error is returned for the log; the keychain isn't tried again until they change, so a
    /// system without one isn't asked on every save.
    pub fn take(&mut self, file: &mut Value) -> Result<(), StoreError> {
        if self.place == Place::Unreadable {
            set_flag(file, true);
            return Ok(());
        }
        let secrets = Secrets::of_excluding(file, self.public_addons);
        // Nobody with nothing to keep is asked for the keychain.
        if self.place == Place::File && secrets.is_empty() {
            set_flag(file, false);
            return Ok(());
        }
        if self.last.as_ref() != Some(&secrets) {
            self.last = Some(secrets.clone());
            if let Err(e) = write(&self.keys, &secrets) {
                // The keychain may still hold older ones: the file no longer points at them.
                self.place = Place::File;
                set_flag(file, false);
                return Err(e);
            }
            self.place = Place::Keychain;
        }
        match self.place {
            Place::Keychain => strip(file, self.public_addons),
            _ => set_flag(file, false),
        }
        Ok(())
    }
}

fn read<S: SecretStore>(keys: &Chunked<S>) -> Result<Option<Secrets>, StoreError> {
    // A value this module didn't write holds nothing it can use.
    Ok(keys.get(NAME)?.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

fn write<S: SecretStore>(keys: &Chunked<S>, secrets: &Secrets) -> Result<(), StoreError> {
    if secrets.is_empty() {
        return keys.delete(NAME);
    }
    let bytes = serde_json::to_vec(secrets).map_err(|e| StoreError::Failed(e.to_string()))?;
    keys.set(NAME, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Memory {
        entries: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        broken: Rc<Cell<Option<bool>>>,
        calls: Rc<Cell<usize>>,
    }

    impl Memory {
        fn check(&self) -> Result<(), StoreError> {
            self.calls.set(self.calls.get() + 1);
            match self.broken.get() {
                Some(true) => Err(StoreError::Unavailable("no service".into())),
                Some(false) => Err(StoreError::Failed("locked".into())),
                None => Ok(()),
            }
        }
        fn vault(&self) -> Option<Secrets> {
            self.entries.borrow().get(NAME).map(|bytes| serde_json::from_slice(&bytes[1..]).unwrap())
        }
    }

    impl SecretStore for Memory {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
            self.check()?;
            Ok(self.entries.borrow().get(name).cloned())
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
            self.check()?;
            self.entries.borrow_mut().insert(name.into(), value.to_vec());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), StoreError> {
            self.check()?;
            self.entries.borrow_mut().remove(name);
            Ok(())
        }
    }

    fn open(mem: &Memory, file: &Value) -> (Vault<Memory>, Secrets) {
        Vault::open(Chunked::new(mem.clone(), 1 << 20), file)
    }

    fn file(key: Option<&str>, links: &[(&str, &str)]) -> Value {
        json!({
            "version": 1,
            "settings": { "tmdbKey": key, "language": "en-US", "seekrKey": null },
            "addons": links.iter().map(|(id, url)| json!({ "manifestUrl": url, "manifest": { "id": id, "name": "A" } })).collect::<Vec<_>>(),
        })
    }

    const LINK: &str = "https://addon.example.com/TOKEN/manifest.json";

    #[test]
    fn vault_roundtrip_precedence_slots_and_empty_cleanup() {
        // Move secrets to keychain and strip file.
        let mem = Memory::default();
        let mut f =
            file(Some("KEY"), &[("org.example.a", LINK), ("org.example.b", "https://b.example.org/manifest.json")]);
        let (mut vault, fill) = open(&mem, &f);
        assert!(fill.is_empty() && vault.place() == Place::File);
        vault.take(&mut f).unwrap();
        assert_eq!(
            (
                vault.place(),
                &f["settings"]["tmdbKey"],
                &f["settings"]["language"],
                &f["addons"][0]["manifestUrl"],
                &f["addons"][1]["manifest"]["id"],
                &f[FLAG]
            ),
            (Place::Keychain, &Value::Null, &json!("en-US"), &json!(""), &json!("org.example.b"), &json!(true))
        );
        assert!(!f.to_string().contains("KEY") && !f.to_string().contains("example.com"));
        let stored = mem.vault().unwrap();
        assert_eq!((stored.key("tmdbKey"), stored.addon("org.example.a#0")), (Some("KEY"), Some(LINK)));

        // Next start fills back in and skips redundant keychain writes.
        let (mut vault, fill) = open(&mem, &f);
        assert_eq!(
            (vault.place(), fill.key("tmdbKey"), fill.addon("org.example.a#0")),
            (Place::Keychain, Some("KEY"), Some(LINK))
        );
        let mut again =
            file(Some("KEY"), &[("org.example.a", LINK), ("org.example.b", "https://b.example.org/manifest.json")]);
        let calls = mem.calls.get();
        vault.take(&mut again).unwrap();
        assert_eq!((mem.calls.get(), &again), (calls, &f));

        // Secret in file wins over keychain and updates keychain on next save.
        f["settings"]["tmdbKey"] = json!("NEW");
        let (mut vault, fill) = open(&mem, &f);
        assert_eq!((fill.key("tmdbKey"), fill.addon("org.example.a#0")), (None, Some(LINK)));
        let mut saved = file(Some("NEW"), &[("org.example.a", LINK)]);
        vault.take(&mut saved).unwrap();
        assert_eq!(mem.vault().unwrap().key("tmdbKey"), Some("NEW"));

        // Removing all secrets deletes keychain entry.
        vault.take(&mut file(None, &[])).unwrap();
        assert!(mem.entries.borrow().is_empty());

        // Duplicate add-on ids get distinct slots.
        assert_eq!(slots(["a", "b", "a", "a"]), ["a#0", "b#0", "a#1", "a#2"]);
        let dup = file(None, &[("a", "https://one.example.com/"), ("a", "https://two.example.com/")]);
        assert_eq!(Secrets::of(&dup).addon("a#1"), Some("https://two.example.com/"));
    }

    #[test]
    fn vault_handles_missing_unreadable_refused_and_public_addons() {
        // Nothing to keep never touches keychain.
        let mem = Memory::default();
        let mut f = file(None, &[]);
        open(&mem, &f).0.take(&mut f).unwrap();
        assert_eq!((mem.calls.get(), &f[FLAG]), (0, &json!(false)));

        // Missing keychain keeps secrets in file and asks only once.
        mem.broken.set(Some(true));
        let mut f = file(Some("KEY"), &[]);
        let (mut vault, _) = open(&mem, &f);
        assert!(
            vault.take(&mut f).is_err()
                && vault.place() == Place::File
                && f["settings"]["tmdbKey"] == "KEY"
                && f[FLAG] == false
        );
        let calls = mem.calls.get();
        let mut again = file(Some("KEY"), &[]);
        vault.take(&mut again).unwrap();
        assert_eq!((mem.calls.get(), &again["settings"]["tmdbKey"]), (calls, &json!("KEY")));

        // Unreadable keychain is never overwritten; next start merges file + keychain.
        let mem = Memory::default();
        let mut f = file(Some("KEY"), &[("org.example.a", LINK)]);
        open(&mem, &f).0.take(&mut f).unwrap();
        mem.broken.set(Some(false));
        let (mut vault, fill) = open(&mem, &f);
        assert!(vault.place() == Place::Unreadable && fill.is_empty());
        let mut saved = file(Some("OTHER"), &[("org.example.a", "")]);
        mem.broken.set(None);
        let calls = mem.calls.get();
        vault.take(&mut saved).unwrap();
        assert_eq!(
            (mem.calls.get(), &saved["settings"]["tmdbKey"], &saved[FLAG]),
            (calls, &json!("OTHER"), &json!(true))
        );
        let (_, fill) = open(&mem, &saved);
        assert_eq!((fill.key("tmdbKey"), fill.addon("org.example.a#0")), (None, Some(LINK)));

        // Refused write unflags file so older keychain secret is ignored next start.
        let mem = Memory::default();
        let mut f = file(Some("KEY"), &[]);
        let (mut vault, _) = open(&mem, &f);
        vault.take(&mut f).unwrap();
        mem.broken.set(Some(false));
        let mut changed = file(Some("NEWER"), &[]);
        assert!(
            vault.take(&mut changed).is_err() && changed["settings"]["tmdbKey"] == "NEWER" && changed[FLAG] == false
        );
        mem.broken.set(None);
        assert!(open(&mem, &changed).1.is_empty());

        // Bundled public add-ons stay in file and don't trigger keychain writes.
        const PUBLIC: &[&str] = &["https://public.example.org/manifest.json"];
        let mem = Memory::default();
        let mut f = file(None, &[("org.example.sub", PUBLIC[0])]);
        let (mut vault, _) = Vault::open_with_public(Chunked::new(mem.clone(), 1 << 20), &f, PUBLIC);
        vault.take(&mut f).unwrap();
        assert_eq!((mem.calls.get(), &f[FLAG], &f["addons"][0]["manifestUrl"]), (0, &json!(false), &json!(PUBLIC[0])));
        let mut with_key = file(Some("KEY"), &[("org.example.sub", PUBLIC[0]), ("org.example.user", LINK)]);
        vault.take(&mut with_key).unwrap();
        assert_eq!(
            (
                &with_key[FLAG],
                &with_key["settings"]["tmdbKey"],
                &with_key["addons"][0]["manifestUrl"],
                &with_key["addons"][1]["manifestUrl"]
            ),
            (&json!(true), &Value::Null, &json!(PUBLIC[0]), &json!(""))
        );
        let stored = mem.vault().unwrap();
        assert_eq!(
            (stored.key("tmdbKey"), stored.addon("org.example.sub#0"), stored.addon("org.example.user#0")),
            (Some("KEY"), None, Some(LINK))
        );
    }
}
