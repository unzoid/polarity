//! API keys and add-on links sealed with the optional passphrase (`docs/supabase-storage.md §3.7`),
//! plus salted PBKDF2-HMAC-SHA256 profile PIN hashing (`docs/supabase-storage.md §10`).
//!
//! Wire formats are bit-for-bit compatible with `src/lib/account/secrets.ts` and `src/lib/account/pin.ts`:
//! - Sealed secrets: `"s1." + base64(salt 16 B) + "." + base64(nonce 12 B) + "." + base64(AES-256-GCM ciphertext + tag)`
//!   with `key = PBKDF2-HMAC-SHA256(passphrase.normalize("NFC"), salt, 600_000)`.
//! - Profile PIN hash: `"pbkdf2-sha256$<iterations>$<base64url(salt)>$<base64url(hash)>"`
//!   with 600,000 rounds, 16-byte salt, 32-byte hash.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use icu_normalizer::ComposingNormalizer;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

/// Settings keys (`tmdbKey`, `omdbKey`, …) and add-on manifest URLs sealed together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secrets {
    pub keys: BTreeMap<String, String>,
    pub addons: Vec<String>,
}

pub const SEAL_PREFIX: &str = "s1";
pub const DEFAULT_ROUNDS: u32 = 600_000;

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

fn derive_aes_key(passphrase: &str, salt: &[u8], rounds: u32) -> Option<LessSafeKey> {
    let iters = NonZeroU32::new(rounds)?;
    let normalized = if passphrase.is_ascii() {
        std::borrow::Cow::Borrowed(passphrase)
    } else {
        ComposingNormalizer::new_nfc().normalize(passphrase)
    };
    let mut raw = [0u8; 32];
    pbkdf2::derive(PBKDF2_HMAC_SHA256, iters, salt, normalized.as_bytes(), &mut raw);
    let unbound = UnboundKey::new(&AES_256_GCM, &raw).ok()?;
    Some(LessSafeKey::new(unbound))
}

/// Seals `secrets` with `passphrase` using 600,000 PBKDF2-HMAC-SHA256 rounds and AES-256-GCM.
pub fn seal(passphrase: &str, secrets: &Secrets) -> Result<String, String> {
    seal_with_rounds(passphrase, secrets, DEFAULT_ROUNDS)
}

/// Seals `secrets` with an explicit PBKDF2 round count (use `DEFAULT_ROUNDS` in production; lower in tests).
pub fn seal_with_rounds(passphrase: &str, secrets: &Secrets, rounds: u32) -> Result<String, String> {
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut salt).map_err(|_| "random salt failed".to_owned())?;
    rng.fill(&mut nonce_bytes).map_err(|_| "random nonce failed".to_owned())?;

    let key = derive_aes_key(passphrase, &salt, rounds).ok_or_else(|| "invalid key derivation rounds".to_owned())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut buf = serde_json::to_vec(secrets).map_err(|e| e.to_string())?;
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut buf).map_err(|_| "AES-GCM encryption failed".to_owned())?;

    Ok(format!("{SEAL_PREFIX}.{}.{}.{}", STANDARD.encode(salt), STANDARD.encode(nonce_bytes), STANDARD.encode(&buf)))
}

/// Opens a sealed string produced by [`seal`] or `src/lib/account/secrets.ts`, or `None` on wrong
/// passphrase, damaged ciphertext, or unrecognized format.
pub fn open(passphrase: &str, text: &str) -> Option<Secrets> {
    open_with_rounds(passphrase, text, DEFAULT_ROUNDS)
}

/// Opens a sealed string with an explicit PBKDF2 round count.
pub fn open_with_rounds(passphrase: &str, text: &str, rounds: u32) -> Option<Secrets> {
    let mut parts = text.split('.');
    let prefix = parts.next()?;
    let salt_b64 = parts.next()?;
    let nonce_b64 = parts.next()?;
    let cipher_b64 = parts.next()?;
    if prefix != SEAL_PREFIX || parts.next().is_some() {
        return None;
    }

    let salt = STANDARD.decode(salt_b64).ok()?;
    let nonce_bytes = STANDARD.decode(nonce_b64).ok()?;
    let mut ciphertext = STANDARD.decode(cipher_b64).ok()?;
    if salt.len() != SALT_LEN || nonce_bytes.len() != NONCE_LEN {
        return None;
    }

    let key = derive_aes_key(passphrase, &salt, rounds)?;
    let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes).ok()?;
    let plain = key.open_in_place(nonce, Aad::empty(), &mut ciphertext).ok()?;
    let value: serde_json::Value = serde_json::from_slice(plain).ok()?;
    let obj = value.as_object()?;
    let keys_obj = obj.get("keys")?.as_object()?;
    let addons_arr = obj.get("addons")?.as_array()?;

    let mut keys = BTreeMap::new();
    for (k, v) in keys_obj {
        if let Some(s) = v.as_str() {
            keys.insert(k.clone(), s.to_owned());
        }
    }
    let addons = addons_arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    Some(Secrets { keys, addons })
}

// --- Profile PIN hashing (src/lib/account/pin.ts) ----------------------------

pub const PIN_LENGTH: usize = 4;
pub const PIN_ITERATIONS: u32 = 600_000;
const PIN_ALGORITHM: &str = "pbkdf2-sha256";
const PIN_HASH_LEN: usize = 32;
const PIN_MAX_ITERATIONS: u32 = 10_000_000;

/// Returns `true` when `s` is exactly four ASCII digits.
pub fn is_pin(s: &str) -> bool {
    s.len() == PIN_LENGTH && s.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPinHash {
    pub iterations: u32,
    pub salt: Vec<u8>,
    pub hash: Vec<u8>,
}

/// Parses a stored `pbkdf2-sha256$<iterations>$<salt>$<hash>` profile PIN hash.
pub fn parse_pin_hash(stored: &str) -> Option<ParsedPinHash> {
    let mut parts = stored.split('$');
    let alg = parts.next()?;
    let count_str = parts.next()?;
    let salt_b64 = parts.next()?;
    let hash_b64 = parts.next()?;
    if parts.next().is_some() || alg != PIN_ALGORITHM {
        return None;
    }
    if count_str.is_empty()
        || count_str.len() > 9
        || count_str.starts_with('0')
        || !count_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let iterations: u32 = count_str.parse().ok()?;
    if iterations == 0 || iterations > PIN_MAX_ITERATIONS {
        return None;
    }
    let salt = URL_SAFE_NO_PAD.decode(salt_b64).ok()?;
    let hash = URL_SAFE_NO_PAD.decode(hash_b64).ok()?;
    if salt.len() < 8 || hash.len() < 16 {
        return None;
    }
    Some(ParsedPinHash { iterations, salt, hash })
}

/// Hashes a 4-digit PIN with 600,000 PBKDF2-HMAC-SHA256 iterations and a 16-byte random salt.
pub fn hash_pin(pin: &str) -> Result<String, String> {
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    rng.fill(&mut salt).map_err(|_| "random salt failed".to_owned())?;
    hash_pin_with_params(pin, PIN_ITERATIONS, &salt)
}

/// Deterministic PIN hash helper for tests (and internal use).
pub fn hash_pin_with_params(pin: &str, iterations: u32, salt: &[u8]) -> Result<String, String> {
    if !is_pin(pin) {
        return Err(format!("A PIN is {PIN_LENGTH} digits."));
    }
    let iters = NonZeroU32::new(iterations).ok_or_else(|| "iterations must be > 0".to_owned())?;
    let mut out = [0u8; PIN_HASH_LEN];
    pbkdf2::derive(PBKDF2_HMAC_SHA256, iters, salt, pin.as_bytes(), &mut out);
    Ok(format!("{PIN_ALGORITHM}${iterations}${}${}", URL_SAFE_NO_PAD.encode(salt), URL_SAFE_NO_PAD.encode(out)))
}

/// Constant-time verification of a 4-digit PIN against a stored hash.
pub fn verify_pin(pin: &str, stored: &str) -> bool {
    if !is_pin(pin) {
        return false;
    }
    let Some(parsed) = parse_pin_hash(stored) else {
        return false;
    };
    let Some(iters) = NonZeroU32::new(parsed.iterations) else {
        return false;
    };
    pbkdf2::verify(PBKDF2_HMAC_SHA256, iters, &parsed.salt, pin.as_bytes(), &parsed.hash).is_ok()
}

/// Returns `true` when `stored` was hashed with fewer rounds than [`PIN_ITERATIONS`].
pub fn needs_rehash(stored: &str) -> bool {
    parse_pin_hash(stored).map(|p| p.iterations).unwrap_or(0) < PIN_ITERATIONS
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 1_000;

    fn sample_secrets() -> Secrets {
        Secrets {
            keys: BTreeMap::from([
                ("tmdbKey".into(), "0123456789abcdef0123456789abcdef".into()),
                ("omdbKey".into(), "abcd1234".into()),
            ]),
            addons: vec!["https://a.example/manifest.json".into()],
        }
    }

    #[test]
    fn right_passphrase_opens_what_was_sealed() {
        let s = sample_secrets();
        let text = seal_with_rounds("correct horse", &s, R).unwrap();
        assert!(text.starts_with("s1."));
        assert_eq!(open_with_rounds("correct horse", &text, R), Some(s));
    }

    #[test]
    fn nothing_readable_in_sealed_text_and_each_seal_differs() {
        let s = sample_secrets();
        let a = seal_with_rounds("pw", &s, R).unwrap();
        let b = seal_with_rounds("pw", &s, R).unwrap();
        assert_ne!(a, b);
        let cipher_bytes = STANDARD.decode(a.split('.').nth(3).unwrap()).unwrap();
        let cipher_lossy = String::from_utf8_lossy(&cipher_bytes);
        for plain in ["0123456789abcdef", "abcd1234", "a.example", "tmdbKey"] {
            assert!(!cipher_lossy.contains(plain));
        }
    }

    #[test]
    fn wrong_passphrase_damaged_text_or_other_format_opens_to_none() {
        let s = sample_secrets();
        let text = seal_with_rounds("pw", &s, R).unwrap();
        assert_eq!(open_with_rounds("pW", &text, R), None);

        let parts: Vec<&str> = text.split('.').collect();
        let mut raw = STANDARD.decode(parts[3]).unwrap();
        raw[0] ^= 1;
        let damaged = format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], STANDARD.encode(&raw));
        assert_eq!(open_with_rounds("pw", &damaged, R), None);
        assert_eq!(open_with_rounds("pw", &format!("s2{}", &text[2..]), R), None);
        assert_eq!(open_with_rounds("pw", "s1.x.y", R), None);
        assert_eq!(open_with_rounds("pw", "s1.!!.!!.!!", R), None);
    }

    #[test]
    fn passphrase_compared_in_unicode_nfc_form() {
        let s = sample_secrets();
        let text = seal_with_rounds("caf\u{00e9}", &s, R).unwrap();
        assert_eq!(open_with_rounds("cafe\u{0301}", &text, R), Some(s));
    }

    #[test]
    fn opens_desktop_webcrypto_sealed_fixture() {
        // Generated directly by `src/lib/account/secrets.ts` via Bun WebCrypto with R = 1000.
        let desktop_wire = "s1.t/+rbuXdQA/W9QMrlIYPzg==.fQYIHHUuqfZk9yY0.bbsnh/5cBMuqq1frCRrFhRE8l3pLRPKGKwcN1r7VD1goyBE6gsnnr4tpGD2b1oN8M80RtBXc3l2szjkMagZgKcXBDh5gNR98JK1cuXEapLeby9m93QCY9CnEuN8j17HklELkk85NJaB1";
        let opened = open_with_rounds("correct horse", desktop_wire, R).expect("must decrypt Desktop fixture");
        assert_eq!(
            opened,
            Secrets {
                keys: BTreeMap::from([("tmdbKey".into(), "TOKEN".into()), ("omdbKey".into(), "xxx".into())]),
                addons: vec!["https://a.example/manifest.json".into()],
            }
        );
    }

    #[test]
    fn pin_hash_matches_desktop_webcrypto_fixture_bit_for_bit() {
        let salt: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let expected = "pbkdf2-sha256$1000$AQIDBAUGBwgJCgsMDQ4PEA$xHv71vlCMKkRxA2XFBIKrsampK1oIhZ1-026fM3MU_4";
        let hash = hash_pin_with_params("1234", 1000, &salt).unwrap();
        assert_eq!(hash, expected);
        assert!(verify_pin("1234", expected));
        assert!(!verify_pin("0000", expected));
        assert!(!verify_pin("12345", expected));
        assert!(needs_rehash(expected));
    }
}
