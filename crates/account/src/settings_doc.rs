//! Synced settings document (`profile_settings.data`) and deterministic 3-way merge,
//! ported faithfully from `src/lib/account/settingsDoc.ts`.
//!
//! Only settings differing from defaults travel (I-009). API keys and add-on manifest URLs travel
//! in `secrets` (plain JSON under RLS) or `sealed` (PBKDF2-SHA256 + AES-256-GCM passphrase blob).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::secrets::{self, Secrets, DEFAULT_ROUNDS};

/// Settings keys describing this machine, not the person.
pub const DEVICE_ONLY: &[&str] = &["metadataSource"];

/// Settings keys representing the user's own external accounts; travel in `secrets`, not `settings`.
pub const SECRET_KEYS: &[&str] = &["tmdbKey", "omdbKey", "mdblistKey", "seekrKey"];

/// Whether a settings key travels in the synced `settings` map at all.
pub fn is_synced_setting(key: &str) -> bool {
    !DEVICE_ONLY.contains(&key) && !SECRET_KEYS.contains(&key)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doc {
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
    #[serde(default)]
    pub keybinds: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub prefs: BTreeMap<String, Value>,
    /// Keys and add-on links in plain text; travel as `secrets` or `sealed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Secrets>,
    /// A `sealed` field this device can't open (no or wrong passphrase); passed back unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unopened: Option<String>,
}

/// Pending passphrase operation on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LockPending {
    Set,
    Remove,
    /// Gives up what was sealed with a passphrase nobody knows any more.
    Reset,
}

/// This device's passphrase state for a profile's secrets (kept in Keychain only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passphrase: Option<String>,
    /// Previous passphrase while rotating, still able to open the server's copy until next write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<LockPending>,
}

impl Lock {
    pub fn candidate_passphrases(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for p in [self.passphrase.as_deref(), self.previous.as_deref()].into_iter().flatten().filter(|s| !s.is_empty())
        {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.passphrase.is_none() && self.previous.is_none() && self.pending.is_none()
    }
}

/// Decision for how this sync round sends secrets and whether to forget a stale local passphrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealingDecision {
    pub seal: Option<String>,
    pub forget: bool,
}

/// Mirrors `sealing(lock, remote)` in `src/lib/account/settingsDoc.ts`.
pub fn sealing(lock: &Lock, remote: Option<&Map<String, Value>>) -> SealingDecision {
    let goes = matches!(lock.pending, Some(LockPending::Remove | LockPending::Reset));
    let Some(pass) = lock.passphrase.as_deref().filter(|s| !s.is_empty() && !goes) else {
        return SealingDecision { seal: None, forget: false };
    };
    let remote_sealed = remote.and_then(|r| r.get("sealed")).is_some_and(Value::is_string);
    if lock.pending == Some(LockPending::Set) || remote_sealed {
        SealingDecision { seal: Some(pass.to_owned()), forget: false }
    } else {
        SealingDecision { seal: None, forget: true }
    }
}

/// Canonical JSON with recursively sorted object keys so equal values compare identically.
pub fn stable_json(v: &Value) -> String {
    serde_json::to_string(&canonicalize(v)).unwrap_or_else(|_| "null".into())
}

#[derive(PartialEq)]
enum CanonicalNumber {
    Unsigned(u64),
    Signed(i64),
    Float(f64),
}

fn canonical_number(n: &serde_json::Number) -> CanonicalNumber {
    const U64_UPPER_BOUND: f64 = 18_446_744_073_709_551_616.0;
    const I64_MIN_F64: f64 = -9_223_372_036_854_775_808.0;

    if let Some(u) = n.as_u64() {
        CanonicalNumber::Unsigned(u)
    } else if let Some(i) = n.as_i64() {
        CanonicalNumber::Signed(i)
    } else if let Some(f) = n.as_f64() {
        if f.is_finite() && f.fract() == 0.0 {
            if f == 0.0 {
                return CanonicalNumber::Unsigned(0);
            }
            if f > 0.0 && f < U64_UPPER_BOUND {
                return CanonicalNumber::Unsigned(f as u64);
            }
            if (I64_MIN_F64..0.0).contains(&f) {
                return CanonicalNumber::Signed(f as i64);
            }
        }
        CanonicalNumber::Float(f)
    } else {
        CanonicalNumber::Float(f64::NAN)
    }
}

fn canonicalize(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by_key(|(k, _)| *k);
            Value::Object(entries.into_iter().map(|(k, val)| (k.clone(), canonicalize(val))).collect())
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        Value::Number(n) => match canonical_number(n) {
            CanonicalNumber::Unsigned(u) => Value::Number(u.into()),
            CanonicalNumber::Signed(i) => Value::Number(i.into()),
            CanonicalNumber::Float(_) => Value::Number(n.clone()),
        },
        other => other.clone(),
    }
}

/// Zero-allocation key-order-independent JSON equality (normalizing integral floats to integers).
fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => canonical_number(x) == canonical_number(y),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(a, b)| values_equal(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, xv)| y.get(k).is_some_and(|yv| values_equal(xv, yv)))
        }
        _ => false,
    }
}

fn same_opt_value(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => values_equal(x, y),
        _ => false,
    }
}

/// Entries in `values` differing from `defaults`, filtered by `keep`.
pub fn changed_from(
    values: &BTreeMap<String, Value>,
    defaults: &BTreeMap<String, Value>,
    keep: impl Fn(&str) -> bool,
) -> BTreeMap<String, Value> {
    values
        .iter()
        .filter(|(k, v)| keep(k) && !same_opt_value(Some(v), defaults.get(*k)))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Every key in `defaults` (filtered by `keep`) taken from `changed` when present, else its default.
pub fn with_defaults(
    changed: &BTreeMap<String, Value>,
    defaults: &BTreeMap<String, Value>,
    keep: impl Fn(&str) -> bool,
) -> BTreeMap<String, Value> {
    defaults
        .iter()
        .filter(|(k, _)| keep(k))
        .map(|(k, def)| (k.clone(), changed.get(k).unwrap_or(def).clone()))
        .collect()
}

/// Encodes `doc` into the JSON object stored in `profile_settings.data`.
pub fn to_wire(doc: &Doc, passphrase: Option<&str>) -> Result<Map<String, Value>, String> {
    to_wire_with_rounds(doc, passphrase, DEFAULT_ROUNDS)
}

pub fn to_wire_with_rounds(doc: &Doc, passphrase: Option<&str>, rounds: u32) -> Result<Map<String, Value>, String> {
    let mut wire = Map::new();
    wire.insert("settings".into(), serde_json::to_value(&doc.settings).map_err(|e| e.to_string())?);
    wire.insert("keybinds".into(), serde_json::to_value(&doc.keybinds).map_err(|e| e.to_string())?);
    wire.insert("prefs".into(), serde_json::to_value(&doc.prefs).map_err(|e| e.to_string())?);
    if let Some(unopened) = &doc.unopened {
        wire.insert("sealed".into(), Value::String(unopened.clone()));
    } else if let (Some(sec), Some(pass)) = (&doc.secrets, passphrase.filter(|s| !s.is_empty())) {
        wire.insert("sealed".into(), Value::String(secrets::seal_with_rounds(pass, sec, rounds)?));
    } else if let Some(sec) = &doc.secrets {
        wire.insert("secrets".into(), serde_json::to_value(sec).map_err(|e| e.to_string())?);
    }
    Ok(wire)
}

/// Decodes a `profile_settings.data` JSON object, opening `sealed` with the first matching passphrase.
pub fn from_wire(v: &Map<String, Value>, passphrases: &[&str]) -> Doc {
    from_wire_with_rounds(v, passphrases, DEFAULT_ROUNDS)
}

pub fn from_wire_with_rounds(v: &Map<String, Value>, passphrases: &[&str], rounds: u32) -> Doc {
    fn parse_opt_obj<T>(
        v: &Map<String, Value>,
        key: &str,
        f: impl Fn(&str, &Value) -> Option<T>,
    ) -> BTreeMap<String, T> {
        v.get(key)
            .and_then(Value::as_object)
            .map(|obj| obj.iter().filter_map(|(k, val)| f(k, val).map(|x| (k.clone(), x))).collect())
            .unwrap_or_default()
    }
    let mut doc = Doc {
        settings: parse_opt_obj(v, "settings", |k, val| is_synced_setting(k).then(|| val.clone())),
        keybinds: parse_opt_obj(v, "keybinds", |_, val| {
            Some(val.as_array()?.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect())
        }),
        prefs: parse_opt_obj(v, "prefs", |_, val| Some(val.clone())),
        ..Doc::default()
    };
    if let Some(sealed) = v.get("sealed").and_then(Value::as_str) {
        doc.secrets = passphrases.iter().find_map(|p| secrets::open_with_rounds(p, sealed, rounds));
        if doc.secrets.is_none() {
            doc.unopened = Some(sealed.to_owned());
        }
    } else if let Some(sec_obj) = v.get("secrets").and_then(Value::as_object) {
        doc.secrets = Some(read_secrets(sec_obj));
    }
    doc
}

/// Parses a plain `secrets` JSON object leniently (strings only, add-ons deduplicated and sorted).
pub fn read_secrets(v: &Map<String, Value>) -> Secrets {
    let keys = v
        .get("keys")
        .and_then(Value::as_object)
        .map(|obj| obj.iter().filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_owned()))).collect())
        .unwrap_or_default();
    let addons = v
        .get("addons")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect::<BTreeSet<_>>().into_iter().collect()
        })
        .unwrap_or_default();
    Secrets { keys, addons }
}

fn value_maps_equal(a: &BTreeMap<String, Value>, b: &BTreeMap<String, Value>) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|((ka, va), (kb, vb))| ka == kb && values_equal(va, vb))
}

/// Whether two documents carry the same synced data (ignoring `unopened` and JSON key order).
pub fn same_doc(a: &Doc, b: &Doc) -> bool {
    value_maps_equal(&a.settings, &b.settings)
        && a.keybinds == b.keybinds
        && value_maps_equal(&a.prefs, &b.prefs)
        && a.secrets == b.secrets
}

/// Three-way per-key merge of two edits (`local` and `remote`) against `base`.
///
/// Mirrors `mergeDocs(base, local, remote)` in `src/lib/account/settingsDoc.ts`.
pub fn merge_docs(base: &Doc, local: &Doc, remote: &Doc) -> Doc {
    let (secrets, unopened) = if let Some(unopened) = &remote.unopened {
        (local.secrets.clone(), Some(unopened.clone()))
    } else if let (Some(loc_sec), Some(rem_sec)) = (&local.secrets, &remote.secrets) {
        let empty = Secrets::default();
        let was = base.secrets.as_ref().unwrap_or(&empty);
        let keys = merge_maps(&was.keys, &loc_sec.keys, &rem_sec.keys, |a, b| a == b);
        let was_set: BTreeSet<&str> = was.addons.iter().map(String::as_str).collect();
        let loc_set: BTreeSet<&str> = loc_sec.addons.iter().map(String::as_str).collect();
        let removed: BTreeSet<&str> = was_set.difference(&loc_set).copied().collect();
        let mut merged_set: BTreeSet<String> = rem_sec.addons.iter().cloned().collect();
        for a in loc_set.difference(&was_set) {
            merged_set.insert((*a).to_owned());
        }
        let addons: Vec<String> = merged_set.into_iter().filter(|a| !removed.contains(a.as_str())).collect();
        (Some(Secrets { keys, addons }), None)
    } else {
        (local.secrets.clone().or_else(|| remote.secrets.clone()), None)
    };
    Doc {
        settings: merge_maps(&base.settings, &local.settings, &remote.settings, same_opt_value),
        keybinds: merge_maps(&base.keybinds, &local.keybinds, &remote.keybinds, |a, b| a == b),
        prefs: merge_maps(&base.prefs, &local.prefs, &remote.prefs, same_opt_value),
        secrets,
        unopened,
    }
}

/// First sync round on a device: remote settings win, while local add-ons and keys absent on the
/// server are preserved.
pub fn first_doc(local: &Doc, remote: &Doc) -> Doc {
    opened_doc(local, local, remote)
}

/// Merge after a previously locked account's secrets are opened with a newly entered passphrase.
pub fn opened_doc(base: &Doc, local: &Doc, remote: &Doc) -> Doc {
    let mut base_with_local_secrets = base.clone();
    base_with_local_secrets.secrets = local.secrets.clone();
    let mut doc = merge_docs(&base_with_local_secrets, local, remote);
    if let (Some(merged_sec), Some(loc_sec)) = (doc.secrets.as_mut(), &local.secrets) {
        for (k, v) in &loc_sec.keys {
            merged_sec.keys.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let set: BTreeSet<String> = merged_sec.addons.iter().chain(&loc_sec.addons).cloned().collect();
        merged_sec.addons = set.into_iter().collect();
    }
    doc
}

fn keep_unknown<T: Clone>(out: &mut BTreeMap<String, T>, saved: &BTreeMap<String, T>, knows: impl Fn(&str) -> bool) {
    for (k, v) in saved {
        if !knows(k) && !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
}

/// Preserves unknown keys from `saved` (from newer Polarity versions) so older versions don't drop them.
pub fn with_unknown(
    doc: &Doc,
    saved: Option<&Doc>,
    knows_setting: impl Fn(&str) -> bool,
    knows_keybind: impl Fn(&str) -> bool,
    knows_pref: impl Fn(&str) -> bool,
) -> Doc {
    let Some(saved) = saved else { return doc.clone() };
    let mut out = doc.clone();
    keep_unknown(&mut out.settings, &saved.settings, knows_setting);
    keep_unknown(&mut out.keybinds, &saved.keybinds, knows_keybind);
    keep_unknown(&mut out.prefs, &saved.prefs, knows_pref);
    out
}

fn merge_maps<T: Clone>(
    base: &BTreeMap<String, T>,
    local: &BTreeMap<String, T>,
    remote: &BTreeMap<String, T>,
    same: impl Fn(Option<&T>, Option<&T>) -> bool,
) -> BTreeMap<String, T> {
    let all_keys: BTreeSet<&String> = base.keys().chain(local.keys()).chain(remote.keys()).collect();
    all_keys
        .into_iter()
        .filter_map(|k| {
            let chosen = if !same(local.get(k), base.get(k)) { local.get(k) } else { remote.get(k) };
            chosen.map(|v| (k.clone(), v.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const R: u32 = 1_000;

    fn map_of(v: Value) -> BTreeMap<String, Value> {
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    fn doc_with_settings(v: Value) -> Doc {
        Doc { settings: map_of(v), ..Doc::default() }
    }

    fn make_secrets(addons: &[&str], keys: &[(&str, &str)]) -> Secrets {
        Secrets {
            keys: keys.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
            addons: addons.iter().map(|a| (*a).into()).collect(),
        }
    }

    #[test]
    fn only_changed_synced_keys_go_in() {
        let defaults = map_of(
            json!({ "autoplayNext": true, "seekStep": 10, "subtitleStyle": { "size": 1, "color": "#FFFFFF" }, "tmdbKey": null, "metadataSource": "cinemeta" }),
        );
        let now = map_of(
            json!({ "autoplayNext": true, "seekStep": 30, "subtitleStyle": { "color": "#FFFFFF", "size": 1 }, "tmdbKey": "secret", "metadataSource": "tmdb" }),
        );
        assert_eq!(changed_from(&now, &defaults, is_synced_setting), map_of(json!({ "seekStep": 30 })));
    }

    #[test]
    fn with_defaults_fills_missing_and_ignores_unknown() {
        let defaults =
            map_of(json!({ "autoplayNext": true, "seekStep": 10, "tmdbKey": null, "metadataSource": "cinemeta" }));
        let changed = map_of(json!({ "seekStep": 30, "unknown": 1 }));
        assert_eq!(
            with_defaults(&changed, &defaults, is_synced_setting),
            map_of(json!({ "autoplayNext": true, "seekStep": 30 }))
        );
    }

    #[test]
    fn old_document_keys_and_addons_are_not_taken() {
        let old = json!({ "settings": { "seekStep": 5, "tmdbKey": "k", "omdbKey": "o", "metadataSource": "tmdb" }, "addons": ["https://a.example/manifest.json"], "keybinds": {}, "prefs": {} });
        let doc = from_wire_with_rounds(old.as_object().unwrap(), &[], R);
        assert_eq!((doc.settings, doc.secrets), (map_of(json!({ "seekStep": 5 })), None));
    }

    #[test]
    fn passphrase_seals_and_reopens_secrets_and_preserves_unopened() {
        let doc = Doc {
            settings: map_of(json!({ "seekStep": 5 })),
            secrets: Some(make_secrets(&["https://a.example/manifest.json"], &[("tmdbKey", "k")])),
            ..Doc::default()
        };
        let wire = to_wire_with_rounds(&doc, Some("pass phrase"), R).unwrap();
        assert!(wire.contains_key("sealed") && !wire.contains_key("secrets"));
        assert!(!serde_json::to_string(&wire).unwrap().contains("a.example"));
        assert_eq!(from_wire_with_rounds(&wire, &["pass phrase"], R), doc);

        let locked = from_wire_with_rounds(&wire, &[], R);
        assert!(locked.secrets.is_none());
        assert_eq!(locked.unopened.as_deref(), wire.get("sealed").and_then(Value::as_str));
        assert_eq!(to_wire_with_rounds(&locked, None, R).unwrap().get("sealed"), wire.get("sealed"));
        assert_eq!(
            from_wire_with_rounds(&wire, &["other"], R).unopened.as_deref(),
            wire.get("sealed").and_then(Value::as_str)
        );
    }

    #[test]
    fn rotation_opens_with_previous_passphrase() {
        let doc = Doc { secrets: Some(make_secrets(&[], &[("tmdbKey", "k")])), ..Doc::default() };
        let wire = to_wire_with_rounds(&doc, Some("old"), R).unwrap();
        assert_eq!(from_wire_with_rounds(&wire, &["new", "old"], R).secrets, doc.secrets);
        assert!(from_wire_with_rounds(&wire, &["new"], R).unopened.is_some());
    }

    #[test]
    fn same_doc_ignores_unopened_and_key_order() {
        let a = doc_with_settings(json!({ "a": 1, "b": { "x": 1, "y": 2 } }));
        let mut b = doc_with_settings(json!({ "b": { "y": 2, "x": 1 }, "a": 1 }));
        b.unopened = Some("s1.x.y.z".into());
        assert!(same_doc(&a, &b));
        b.prefs.insert("matureContent".into(), json!("hide"));
        assert!(!same_doc(&a, &b));
    }

    #[test]
    fn merge_docs_keeps_each_sides_edits_and_default_resets() {
        let base = doc_with_settings(json!({ "seekStep": 30, "autoplayNext": false }));
        let here = doc_with_settings(json!({ "seekStep": 5, "autoplayNext": false }));
        let there = doc_with_settings(json!({ "seekStep": 30, "subtitleSize": 2 }));
        assert_eq!(merge_docs(&base, &here, &there), doc_with_settings(json!({ "seekStep": 5, "subtitleSize": 2 })));
    }

    #[test]
    fn merge_docs_prefers_local_on_conflict_and_merges_addon_sets() {
        let base = Doc { secrets: Some(make_secrets(&["a", "b"], &[("tmdbKey", "1")])), ..Doc::default() };
        let here = Doc { secrets: Some(make_secrets(&["a", "b", "c"], &[("tmdbKey", "1")])), ..Doc::default() };
        let there = Doc { secrets: Some(make_secrets(&["a"], &[("tmdbKey", "2")])), ..Doc::default() };
        assert_eq!(merge_docs(&base, &here, &there).secrets, Some(make_secrets(&["a", "c"], &[("tmdbKey", "2")])));
    }

    #[test]
    fn first_doc_keeps_local_addons_and_missing_keys() {
        let here = Doc {
            settings: map_of(json!({ "seekStep": 5 })),
            secrets: Some(make_secrets(&["mine"], &[("tmdbKey", "mine"), ("omdbKey", "mine")])),
            ..Doc::default()
        };
        let there = Doc {
            settings: map_of(json!({ "seekStep": 30 })),
            secrets: Some(make_secrets(&["theirs"], &[("tmdbKey", "theirs")])),
            ..Doc::default()
        };
        let merged = first_doc(&here, &there);
        assert_eq!(merged.settings, map_of(json!({ "seekStep": 30 })));
        assert_eq!(
            merged.secrets,
            Some(make_secrets(&["mine", "theirs"], &[("omdbKey", "mine"), ("tmdbKey", "theirs")]))
        );
    }

    #[test]
    fn unopened_remote_stays_unopened_when_merged() {
        let here = Doc {
            settings: map_of(json!({ "seekStep": 5 })),
            secrets: Some(make_secrets(&["mine"], &[])),
            ..Doc::default()
        };
        let there = Doc { unopened: Some("s1.other".into()), ..Doc::default() };
        let merged = merge_docs(&here, &here, &there);
        assert_eq!(merged.unopened.as_deref(), Some("s1.other"));
        assert_eq!(
            to_wire_with_rounds(&merged, Some("my phrase"), R).unwrap().get("sealed"),
            Some(&Value::String("s1.other".into()))
        );
    }

    #[test]
    fn with_unknown_preserves_future_keys() {
        let saved = Doc {
            settings: map_of(json!({ "seekStep": 5, "futureThing": 1 })),
            prefs: map_of(json!({ "futurePref": true })),
            keybinds: BTreeMap::from([("futureAction".into(), vec!["X".into()])]),
            ..Doc::default()
        };
        let here = with_unknown(
            &doc_with_settings(json!({ "seekStep": 10 })),
            Some(&saved),
            |k| k == "seekStep",
            |_| false,
            |_| false,
        );
        assert_eq!(here.settings, map_of(json!({ "futureThing": 1, "seekStep": 10 })));
        assert_eq!(
            merge_docs(&saved, &here, &doc_with_settings(json!({ "seekStep": 5, "futureThing": 2 }))).settings,
            map_of(json!({ "seekStep": 10, "futureThing": 2 }))
        );
    }

    #[test]
    fn sealing_decisions_match_desktop_rules() {
        let plain = json!({ "settings": {}, "secrets": { "keys": {}, "addons": [] } });
        let sealed = json!({ "settings": {}, "sealed": "s1.x.y.z" });
        let neither = json!({ "settings": {} });
        let lock = |pass: Option<&str>, pending| Lock { passphrase: pass.map(str::to_owned), previous: None, pending };
        let cases = [
            (Lock::default(), plain.as_object(), None, false),
            (lock(Some("p"), None), sealed.as_object(), Some("p"), false),
            (lock(Some("p"), None), neither.as_object(), None, true),
            (lock(Some("p"), None), None, None, true),
            (lock(Some("p"), Some(LockPending::Set)), plain.as_object(), Some("p"), false),
            (lock(Some("p"), Some(LockPending::Remove)), sealed.as_object(), None, false),
            (lock(Some("p"), None), plain.as_object(), None, true),
        ];
        for (l, remote, want_seal, forget) in cases {
            assert_eq!(sealing(&l, remote), SealingDecision { seal: want_seal.map(str::to_owned), forget });
        }
    }

    #[test]
    fn integral_floats_equal_integers_in_values_stable_json_and_merge_docs() {
        assert!(values_equal(&json!(5), &json!(5.0)));
        assert!(values_equal(&json!(-5), &json!(-5.0)));
        assert!(values_equal(&json!(0), &json!(0.0)));
        assert!(values_equal(&json!(0), &json!(-0.0)));
        assert!(values_equal(&json!({ "a": [5, -2, 0] }), &json!({ "a": [5.0, -2.0, -0.0] })));
        assert!(!values_equal(&json!(5), &json!(5.5)));
        assert!(!values_equal(&json!(9_007_199_254_740_993_u64), &json!(9_007_199_254_740_992.0_f64)));

        assert_eq!(stable_json(&json!(5)), "5");
        assert_eq!(stable_json(&json!(5.0)), "5");
        assert_eq!(stable_json(&json!(-5.0)), "-5");
        assert_eq!(stable_json(&json!(-0.0)), "0");
        assert_eq!(stable_json(&json!(1.25)), "1.25");
        assert_eq!(stable_json(&json!({ "b": -0.0, "a": 5.0 })), stable_json(&json!({ "a": 5, "b": 0 })));

        let base = doc_with_settings(json!({ "seekStep": 5 }));
        let local = doc_with_settings(json!({ "seekStep": 5.0 }));
        let remote = doc_with_settings(json!({ "seekStep": 15 }));
        assert!(same_doc(&base, &local));
        assert!(changed_from(&local.settings, &base.settings, is_synced_setting).is_empty());
        assert_eq!(merge_docs(&base, &local, &remote), doc_with_settings(json!({ "seekStep": 15 })));
    }

    #[test]
    fn display_language_syncs_per_profile_and_is_not_device_only_or_secret() {
        assert!(is_synced_setting("displayLanguage"));
        let defaults = map_of(json!({ "displayLanguage": "", "language": "en-US", "metadataSource": "cinemeta" }));
        let changed = map_of(json!({ "displayLanguage": "ar", "language": "en-US", "metadataSource": "tmdb" }));
        assert_eq!(changed_from(&changed, &defaults, is_synced_setting), map_of(json!({ "displayLanguage": "ar" })));

        // Resetting back to "" (system default) produces an empty diff and restores "" via with_defaults.
        let system_default = map_of(json!({ "displayLanguage": "", "language": "en-US" }));
        let diff = changed_from(&system_default, &defaults, is_synced_setting);
        assert!(diff.is_empty());
        assert_eq!(
            with_defaults(&diff, &defaults, is_synced_setting),
            map_of(json!({ "displayLanguage": "", "language": "en-US" }))
        );

        let doc = doc_with_settings(json!({ "displayLanguage": "pt-BR" }));
        let wire = to_wire_with_rounds(&doc, None, R).unwrap();
        assert_eq!(from_wire_with_rounds(&wire, &[], R), doc);
    }
}
