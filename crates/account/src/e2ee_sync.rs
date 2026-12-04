//! Pure-Rust E2EE Hybrid Logical Clock (HLC) delta op-log and compacted snapshot sync engine.
//!
//! Designed for zero-knowledge multi-device sync over append-only R2/D1 edge storage:
//! - Every mutation carries an [`Hlc`] `(wall_ms, logical, device_id)` with deterministic total
//!   ordering (`Ord`) and causal `tick` / `receive` rules.
//! - [`SyncState::apply_ops`] performs commutative, associative, idempotent Last-Write-Wins (LWW)
//!   merging across library items (including display title & poster metadata so fresh sign-in
//!   requires zero `fillUntitled` storms), per-episode progress, playlists, anime links, and
//!   per-key settings.
//! - [`EncryptedEnvelope`] seals delta batches and compacted snapshots with AES-256-GCM using
//!   `ring` (matching `secrets.rs` `s1.` PBKDF2-HMAC-SHA256 NFC key derivation) and AAD bound to
//!   `(account_id, profile_id, kind, seq)`.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use icu_normalizer::ComposingNormalizer;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest::{digest, SHA256};
use ring::hkdf::{self, HKDF_SHA256};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::progress_codec::PlaylistRef;
use crate::secrets::DEFAULT_ROUNDS;

/// Magic header for binary E2EE sync envelopes (`"PSYN"`).
pub const ENVELOPE_MAGIC: &[u8; 4] = b"PSYN";
/// Current binary wire version for [`EncryptedEnvelope`].
pub const ENVELOPE_VERSION: u8 = 1;
/// Current schema version for [`CompactedSnapshot`].
pub const SNAPSHOT_VERSION: u8 = 1;

const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const HEADER_LEN: usize = 4 + 1 + 1 + NONCE_LEN; // magic(4) + version(1) + kind(1) + nonce(12)
const AAD_DOMAIN: &[u8] = b"polarity.e2ee.sync.aad.v1\0";
const SUBKEY_SALT: &[u8] = b"polarity.e2ee.sync.subkey.v1";

/// Errors produced by E2EE sync cryptography, serialization, or snapshot verification.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncCryptoError {
    #[error("key derivation rounds must be > 0")]
    InvalidRounds,
    #[error("secure random generation failed")]
    RandomFailed,
    #[error("invalid AES-256 key material")]
    InvalidKey,
    #[error("envelope encryption failed")]
    EncryptionFailed,
    #[error("envelope decryption or authentication failed")]
    DecryptionFailed,
    #[error("malformed sync envelope header")]
    MalformedEnvelope,
    #[error("unsupported sync envelope version {0}")]
    UnsupportedVersion(u8),
    #[error("envelope kind mismatch")]
    KindMismatch,
    #[error("serialization error: {0}")]
    Serialization(String),
    #[error("snapshot integrity hash mismatch")]
    SnapshotHashMismatch,
    #[error("unsupported snapshot version {0}")]
    UnsupportedSnapshotVersion(u8),
}

// ---------------------------------------------------------------------------
// Hybrid Logical Clock (HLC)
// ---------------------------------------------------------------------------

/// Hybrid Logical Clock timestamp with deterministic total ordering:
/// `(wall_ms, logical, device_id)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hlc {
    pub wall_ms: u64,
    pub logical: u16,
    pub device_id: String,
}

impl Hlc {
    pub fn new(wall_ms: u64, logical: u16, device_id: impl Into<String>) -> Self {
        Self { wall_ms, logical, device_id: device_id.into() }
    }

    pub fn zero(device_id: impl Into<String>) -> Self {
        Self::new(0, 0, device_id)
    }

    /// Advances the local HLC for a newly generated local event at `now_wall_ms`.
    ///
    /// Guarantees the returned timestamp is strictly greater than the previous local HLC even if
    /// the local wall clock moves backward or ticks multiple times within the same millisecond.
    pub fn tick(&mut self, now_wall_ms: u64) -> Self {
        if now_wall_ms > self.wall_ms {
            self.wall_ms = now_wall_ms;
            self.logical = 0;
        } else {
            self.bump_logical();
        }
        self.clone()
    }

    /// Advances the local HLC upon receiving an operation stamped with `remote` at `now_wall_ms`.
    ///
    /// Preserves causal happens-before order: the resulting `(wall_ms, logical)` is strictly
    /// greater than both the previous local clock and `remote`.
    pub fn receive(&mut self, remote: &Hlc, now_wall_ms: u64) -> Self {
        let max_wall = self.wall_ms.max(remote.wall_ms).max(now_wall_ms);
        if max_wall == self.wall_ms && max_wall == remote.wall_ms {
            let max_logical = self.logical.max(remote.logical);
            self.set_next_logical(max_wall, max_logical);
        } else if max_wall == self.wall_ms {
            self.bump_logical();
        } else if max_wall == remote.wall_ms {
            self.set_next_logical(max_wall, remote.logical);
        } else {
            self.wall_ms = now_wall_ms;
            self.logical = 0;
        }
        self.clone()
    }

    fn bump_logical(&mut self) {
        self.set_next_logical(self.wall_ms, self.logical);
    }

    fn set_next_logical(&mut self, base_wall: u64, base_logical: u16) {
        match base_logical.checked_add(1) {
            Some(next) => {
                self.wall_ms = base_wall;
                self.logical = next;
            }
            None => {
                self.wall_ms = base_wall.saturating_add(1);
                self.logical = 0;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Sync Operations & LWW State Model
// ---------------------------------------------------------------------------

/// Atomic state mutation appended to a profile's encrypted delta op-log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SyncOp {
    /// Upserts a library item carrying display title & poster metadata so fresh sign-ins
    /// render immediately without `fillUntitled` upstream fan-out storms.
    LibraryUpsert {
        hlc: Hlc,
        meta_id: String,
        #[serde(rename = "type")]
        ty: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background: Option<String>,
        added_at: u64,
    },
    /// Tombstones a removed library item.
    LibraryTombstone { hlc: Hlc, meta_id: String },
    /// Upserts playback progress for a movie or specific series episode.
    ProgressUpsert {
        hlc: Hlc,
        meta_id: String,
        video_id: String,
        #[serde(rename = "type")]
        ty: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        season: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        episode: Option<u32>,
        position_s: u64,
        duration_s: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        poster: Option<String>,
    },
    /// Upserts a user playlist and its ordered title references.
    PlaylistUpsert { hlc: Hlc, playlist_id: String, name: String, items: Vec<PlaylistRef> },
    /// Tombstones a deleted playlist.
    PlaylistTombstone { hlc: Hlc, playlist_id: String },
    /// Upserts a manual anime crosswalk link.
    AnimeLinkUpsert {
        hlc: Hlc,
        anilist: u32,
        canonical: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mal: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kitsu: Option<u32>,
    },
    /// Tombstones a removed anime crosswalk link.
    AnimeLinkTombstone { hlc: Hlc, anilist: u32 },
    /// Per-key LWW setting update so concurrent edits to different keys both survive.
    SettingSet { hlc: Hlc, key: String, value: Value },
    /// Per-key LWW setting removal.
    SettingDelete { hlc: Hlc, key: String },
}

impl SyncOp {
    pub fn hlc(&self) -> &Hlc {
        match self {
            Self::LibraryUpsert { hlc, .. }
            | Self::LibraryTombstone { hlc, .. }
            | Self::ProgressUpsert { hlc, .. }
            | Self::PlaylistUpsert { hlc, .. }
            | Self::PlaylistTombstone { hlc, .. }
            | Self::AnimeLinkUpsert { hlc, .. }
            | Self::AnimeLinkTombstone { hlc, .. }
            | Self::SettingSet { hlc, .. }
            | Self::SettingDelete { hlc, .. } => hlc,
        }
    }
}

/// Last-Write-Wins register supporting tombstones (`value: None`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", bound(deserialize = "T: Deserialize<'de>"))]
pub struct LwwRecord<T> {
    pub hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<T>,
}

impl<T: Serialize + Clone> LwwRecord<T> {
    pub fn live(hlc: Hlc, value: T) -> Self {
        Self { hlc, value: Some(value) }
    }

    pub fn tombstone(hlc: Hlc) -> Self {
        Self { hlc, value: None }
    }

    pub fn is_tombstone(&self) -> bool {
        self.value.is_none()
    }

    /// Commutative, associative, idempotent merge of two LWW registers.
    ///
    /// Higher [`Hlc`] wins unconditionally. In the pathological case where two distinct payloads
    /// share the exact same `(wall_ms, logical, device_id)`, a deterministic tie-breaker
    /// (tombstone beats live; otherwise lexicographically larger canonical JSON wins) preserves
    /// strict CRDT commutativity and convergence.
    pub fn merge_from(&mut self, incoming: Self) {
        match incoming.hlc.cmp(&self.hlc) {
            std::cmp::Ordering::Greater => *self = incoming,
            std::cmp::Ordering::Less => {}
            std::cmp::Ordering::Equal => {
                if Self::tie_breaks_over(&incoming.value, &self.value) {
                    *self = incoming;
                }
            }
        }
    }

    fn tie_breaks_over(candidate: &Option<T>, current: &Option<T>) -> bool {
        match (candidate, current) {
            (None, Some(_)) => true,
            (Some(_), None) | (None, None) => false,
            (Some(a), Some(b)) => canonical_serialize(a) > canonical_serialize(b),
        }
    }
}

/// Library item value stored inside [`SyncState::library`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryRecord {
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    pub added_at: u64,
}

/// Episode or movie playback progress value stored inside [`SyncState::progress`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressRecord {
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    pub position_s: u64,
    pub duration_s: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
}

/// Playlist value stored inside [`SyncState::playlists`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRecord {
    pub name: String,
    pub items: Vec<PlaylistRef>,
}

/// Anime crosswalk link stored inside [`SyncState::anime_links`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeLinkRecord {
    pub canonical: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mal: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kitsu: Option<u32>,
}

/// Materialized per-profile CRDT/LWW sync state.
///
/// Every collection uses [`BTreeMap`] so serialization and canonical SHA-256 hashing are
/// deterministic and completely independent of op delivery order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncState {
    pub library: BTreeMap<String, LwwRecord<LibraryRecord>>,
    /// Nested map: `meta_id -> (video_id -> LwwRecord<ProgressRecord>)`.
    pub progress: BTreeMap<String, BTreeMap<String, LwwRecord<ProgressRecord>>>,
    pub playlists: BTreeMap<String, LwwRecord<PlaylistRecord>>,
    pub anime_links: BTreeMap<u32, LwwRecord<AnimeLinkRecord>>,
    pub settings: BTreeMap<String, LwwRecord<Value>>,
}

/// Compacted snapshot persisted to R2 when a profile's op-log grows past the compaction threshold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactedSnapshot {
    pub version: u8,
    pub epoch: u64,
    pub head_seq: u64,
    pub state_hash: String,
    pub state: SyncState,
}

impl SyncState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a single [`SyncOp`] using deterministic LWW conflict resolution.
    pub fn apply_op(&mut self, op: SyncOp) {
        match op {
            SyncOp::LibraryUpsert { hlc, meta_id, ty, name, poster, background, added_at } => {
                merge_entry(
                    &mut self.library,
                    meta_id,
                    LwwRecord::live(hlc, LibraryRecord { ty, name, poster, background, added_at }),
                );
            }
            SyncOp::LibraryTombstone { hlc, meta_id } => {
                merge_entry(&mut self.library, meta_id, LwwRecord::tombstone(hlc));
            }
            SyncOp::ProgressUpsert {
                hlc,
                meta_id,
                video_id,
                ty,
                season,
                episode,
                position_s,
                duration_s,
                name,
                poster,
            } => {
                let by_video = self.progress.entry(meta_id).or_default();
                merge_entry(
                    by_video,
                    video_id,
                    LwwRecord::live(hlc, ProgressRecord { ty, season, episode, position_s, duration_s, name, poster }),
                );
            }
            SyncOp::PlaylistUpsert { hlc, playlist_id, name, items } => {
                merge_entry(&mut self.playlists, playlist_id, LwwRecord::live(hlc, PlaylistRecord { name, items }));
            }
            SyncOp::PlaylistTombstone { hlc, playlist_id } => {
                merge_entry(&mut self.playlists, playlist_id, LwwRecord::tombstone(hlc));
            }
            SyncOp::AnimeLinkUpsert { hlc, anilist, canonical, mal, kitsu } => {
                merge_entry(
                    &mut self.anime_links,
                    anilist,
                    LwwRecord::live(hlc, AnimeLinkRecord { canonical, mal, kitsu }),
                );
            }
            SyncOp::AnimeLinkTombstone { hlc, anilist } => {
                merge_entry(&mut self.anime_links, anilist, LwwRecord::tombstone(hlc));
            }
            SyncOp::SettingSet { hlc, key, value } => {
                merge_entry(&mut self.settings, key, LwwRecord::live(hlc, canonicalize_json(value)));
            }
            SyncOp::SettingDelete { hlc, key } => {
                merge_entry(&mut self.settings, key, LwwRecord::tombstone(hlc));
            }
        }
    }

    /// Applies an ordered or unordered sequence of [`SyncOp`]s (commutative and idempotent).
    pub fn apply_ops<I>(&mut self, ops: I)
    where
        I: IntoIterator<Item = SyncOp>,
    {
        for op in ops {
            self.apply_op(op);
        }
    }

    /// Merges another materialized [`SyncState`] into `self` cell-by-cell.
    pub fn merge_state(&mut self, other: &SyncState) {
        for (k, v) in &other.library {
            merge_entry(&mut self.library, k.clone(), v.clone());
        }
        for (meta_id, videos) in &other.progress {
            let dst = self.progress.entry(meta_id.clone()).or_default();
            for (video_id, rec) in videos {
                merge_entry(dst, video_id.clone(), rec.clone());
            }
        }
        for (k, v) in &other.playlists {
            merge_entry(&mut self.playlists, k.clone(), v.clone());
        }
        for (&k, v) in &other.anime_links {
            merge_entry(&mut self.anime_links, k, v.clone());
        }
        for (k, v) in &other.settings {
            merge_entry(&mut self.settings, k.clone(), v.clone());
        }
    }

    /// Produces a [`CompactedSnapshot`] at `(epoch, head_seq)`.
    ///
    /// When `prune_tombstones_before_wall_ms` is `Some(cutoff)`, tombstones with
    /// `hlc.wall_ms < cutoff` are garbage-collected from the snapshot. Passing `None` preserves
    /// all tombstones so snapshot hydration is bit-for-bit equivalent to full op-log replay.
    pub fn compact_snapshot(
        &self,
        epoch: u64,
        head_seq: u64,
        prune_tombstones_before_wall_ms: Option<u64>,
    ) -> CompactedSnapshot {
        let mut compacted = self.clone();
        if let Some(cutoff) = prune_tombstones_before_wall_ms {
            compacted.library.retain(|_, r| !r.is_tombstone() || r.hlc.wall_ms >= cutoff);
            compacted.playlists.retain(|_, r| !r.is_tombstone() || r.hlc.wall_ms >= cutoff);
            compacted.anime_links.retain(|_, r| !r.is_tombstone() || r.hlc.wall_ms >= cutoff);
            compacted.settings.retain(|_, r| !r.is_tombstone() || r.hlc.wall_ms >= cutoff);
        }
        let state_hash = compacted.canonical_hash_hex();
        CompactedSnapshot { version: SNAPSHOT_VERSION, epoch, head_seq, state_hash, state: compacted }
    }

    /// Hydrates a [`SyncState`] from a [`CompactedSnapshot`], failing closed on version or
    /// integrity hash mismatch.
    pub fn from_snapshot(snapshot: &CompactedSnapshot) -> Result<Self, SyncCryptoError> {
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(SyncCryptoError::UnsupportedSnapshotVersion(snapshot.version));
        }
        if snapshot.state.canonical_hash_hex() != snapshot.state_hash {
            return Err(SyncCryptoError::SnapshotHashMismatch);
        }
        Ok(snapshot.state.clone())
    }

    /// Canonical UTF-8 JSON bytes with deterministically sorted map keys.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        canonical_serialize(self)
    }

    /// Canonical SHA-256 digest of the full materialized state.
    pub fn canonical_hash(&self) -> [u8; 32] {
        let raw = self.canonical_bytes();
        let d = digest(&SHA256, &raw);
        let mut out = [0u8; 32];
        out.copy_from_slice(d.as_ref());
        out
    }

    /// Hex-encoded canonical SHA-256 digest of the materialized state.
    pub fn canonical_hash_hex(&self) -> String {
        hex::encode(self.canonical_hash())
    }

    /// Iterates live (non-tombstoned) library entries.
    pub fn live_library(&self) -> impl Iterator<Item = (&str, &LibraryRecord)> {
        self.library.iter().filter_map(|(id, rec)| rec.value.as_ref().map(|v| (id.as_str(), v)))
    }

    /// Iterates live (non-tombstoned) settings entries.
    pub fn live_settings(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.settings.iter().filter_map(|(k, rec)| rec.value.as_ref().map(|v| (k.as_str(), v)))
    }

    /// Iterates live (non-tombstoned) playlists.
    pub fn live_playlists(&self) -> impl Iterator<Item = (&str, &PlaylistRecord)> {
        self.playlists.iter().filter_map(|(id, rec)| rec.value.as_ref().map(|v| (id.as_str(), v)))
    }

    /// Iterates live (non-tombstoned) anime links.
    pub fn live_anime_links(&self) -> impl Iterator<Item = (u32, &AnimeLinkRecord)> {
        self.anime_links.iter().filter_map(|(&id, rec)| rec.value.as_ref().map(|v| (id, v)))
    }
}

fn merge_entry<K: Ord, V: Serialize + Clone>(map: &mut BTreeMap<K, LwwRecord<V>>, key: K, incoming: LwwRecord<V>) {
    match map.get_mut(&key) {
        Some(existing) => existing.merge_from(incoming),
        None => {
            map.insert(key, incoming);
        }
    }
}

fn canonicalize_json(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().map(|(k, v)| (k, canonicalize_json(v))).collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut out = serde_json::Map::with_capacity(entries.len());
            for (k, v) in entries {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonicalize_json).collect()),
        other => other,
    }
}

fn canonical_serialize<T: Serialize>(value: &T) -> Vec<u8> {
    let val = serde_json::to_value(value).unwrap_or(Value::Null);
    let canon = canonicalize_json(val);
    serde_json::to_vec(&canon).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// AES-256-GCM Key Material & Authenticated Encrypted Envelopes
// ---------------------------------------------------------------------------

struct KeyLen32;

impl hkdf::KeyType for KeyLen32 {
    fn len(&self) -> usize {
        32
    }
}

/// 256-bit symmetric sync key (derived via PBKDF2-HMAC-SHA256 NFC or generated randomly).
#[derive(Clone, PartialEq, Eq)]
pub struct SyncKey([u8; 32]);

impl std::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SyncKey([REDACTED])")
    }
}

impl SyncKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Generates a fresh 256-bit CSPRNG sync key.
    pub fn random() -> Result<Self, SyncCryptoError> {
        let mut raw = [0u8; 32];
        SystemRandom::new().fill(&mut raw).map_err(|_| SyncCryptoError::RandomFailed)?;
        Ok(Self(raw))
    }

    /// Derives a 256-bit key from a user passphrase using Unicode NFC normalization and
    /// PBKDF2-HMAC-SHA256 (`DEFAULT_ROUNDS` = 600,000), matching `secrets.rs` `s1.` conventions.
    pub fn derive_from_passphrase(passphrase: &str, salt: &[u8; 16]) -> Result<Self, SyncCryptoError> {
        Self::derive_from_passphrase_with_rounds(passphrase, salt, DEFAULT_ROUNDS)
    }

    /// Explicit-round variant of [`Self::derive_from_passphrase`] (for fast unit tests).
    pub fn derive_from_passphrase_with_rounds(
        passphrase: &str,
        salt: &[u8; 16],
        rounds: u32,
    ) -> Result<Self, SyncCryptoError> {
        let iters = NonZeroU32::new(rounds).ok_or(SyncCryptoError::InvalidRounds)?;
        let normalized = if passphrase.is_ascii() {
            std::borrow::Cow::Borrowed(passphrase)
        } else {
            ComposingNormalizer::new_nfc().normalize(passphrase)
        };
        let mut raw = [0u8; 32];
        pbkdf2::derive(PBKDF2_HMAC_SHA256, iters, salt, normalized.as_bytes(), &mut raw);
        Ok(Self(raw))
    }

    /// Derives a domain-separated per-profile subkey via HKDF-SHA256 so each profile gets an
    /// isolated AES-256-GCM key space.
    pub fn derive_profile_subkey(&self, account_id: &str, profile_id: &str) -> Result<Self, SyncCryptoError> {
        let salt = hkdf::Salt::new(HKDF_SHA256, SUBKEY_SALT);
        let prk = salt.extract(&self.0);
        let mut info = Vec::with_capacity(account_id.len() + profile_id.len() + 8);
        push_len_prefixed(&mut info, account_id.as_bytes());
        push_len_prefixed(&mut info, profile_id.as_bytes());
        let info_slices = [info.as_slice()];
        let okm = prk.expand(&info_slices, KeyLen32).map_err(|_| SyncCryptoError::InvalidKey)?;
        let mut out = [0u8; 32];
        okm.fill(&mut out).map_err(|_| SyncCryptoError::InvalidKey)?;
        Ok(Self(out))
    }

    fn aes_key(&self) -> Result<LessSafeKey, SyncCryptoError> {
        let unbound = UnboundKey::new(&AES_256_GCM, &self.0).map_err(|_| SyncCryptoError::InvalidKey)?;
        Ok(LessSafeKey::new(unbound))
    }
}

/// Discriminator for encrypted sync blobs stored in R2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum EnvelopeKind {
    Delta = 1,
    Snapshot = 2,
}

impl EnvelopeKind {
    fn from_byte(b: u8) -> Result<Self, SyncCryptoError> {
        match b {
            1 => Ok(Self::Delta),
            2 => Ok(Self::Snapshot),
            _ => Err(SyncCryptoError::MalformedEnvelope),
        }
    }
}

/// Associated Authenticated Data binding every ciphertext blob to its exact storage slot so
/// the server cannot swap blobs across accounts, profiles, kinds, or sequence numbers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnvelopeAad {
    pub account_id: String,
    pub profile_id: String,
    pub kind: EnvelopeKind,
    pub seq: u64,
}

impl EnvelopeAad {
    pub fn new(account_id: impl Into<String>, profile_id: impl Into<String>, kind: EnvelopeKind, seq: u64) -> Self {
        Self { account_id: account_id.into(), profile_id: profile_id.into(), kind, seq }
    }

    /// Length-prefixed canonical AAD bytes (immune to delimiter injection).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(AAD_DOMAIN.len() + self.account_id.len() + self.profile_id.len() + 17);
        out.extend_from_slice(AAD_DOMAIN);
        push_len_prefixed(&mut out, self.account_id.as_bytes());
        push_len_prefixed(&mut out, self.profile_id.as_bytes());
        out.push(self.kind as u8);
        out.extend_from_slice(&self.seq.to_be_bytes());
        out
    }
}

fn push_len_prefixed(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(bytes);
}

/// Zero-knowledge AES-256-GCM envelope sealer/opener for sync deltas and snapshots.
pub struct EncryptedEnvelope;

impl EncryptedEnvelope {
    /// Encrypts `plaintext` with AES-256-GCM using a fresh 96-bit CSPRNG nonce and AAD bound to
    /// `(account_id, profile_id, kind, seq)`.
    pub fn seal(key: &SyncKey, aad: &EnvelopeAad, plaintext: &[u8]) -> Result<Vec<u8>, SyncCryptoError> {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce_bytes).map_err(|_| SyncCryptoError::RandomFailed)?;
        Self::seal_with_nonce(key, aad, plaintext, nonce_bytes)
    }

    /// Deterministic-nonce sealing helper (for reproducible test vectors; production callers MUST
    /// use [`Self::seal`]).
    pub(crate) fn seal_with_nonce(
        key: &SyncKey,
        aad: &EnvelopeAad,
        plaintext: &[u8],
        nonce_bytes: [u8; NONCE_LEN],
    ) -> Result<Vec<u8>, SyncCryptoError> {
        let aes = key.aes_key()?;
        let aad_bytes = aad.to_bytes();
        let mut in_out = plaintext.to_vec();
        aes.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(aad_bytes.as_slice()),
            &mut in_out,
        )
        .map_err(|_| SyncCryptoError::EncryptionFailed)?;

        let mut blob = Vec::with_capacity(HEADER_LEN + in_out.len());
        blob.extend_from_slice(ENVELOPE_MAGIC);
        blob.push(ENVELOPE_VERSION);
        blob.push(aad.kind as u8);
        blob.extend_from_slice(&nonce_bytes);
        blob.extend_from_slice(&in_out);
        Ok(blob)
    }

    /// Decrypts and authenticates an [`EncryptedEnvelope`] blob, failing closed on any header,
    /// version, kind, AAD, nonce, ciphertext, or tag tamper.
    pub fn open(key: &SyncKey, aad: &EnvelopeAad, blob: &[u8]) -> Result<Vec<u8>, SyncCryptoError> {
        if blob.len() < HEADER_LEN + TAG_LEN || &blob[0..4] != ENVELOPE_MAGIC {
            return Err(SyncCryptoError::MalformedEnvelope);
        }
        let version = blob[4];
        if version != ENVELOPE_VERSION {
            return Err(SyncCryptoError::UnsupportedVersion(version));
        }
        let wire_kind = EnvelopeKind::from_byte(blob[5])?;
        if wire_kind != aad.kind {
            return Err(SyncCryptoError::KindMismatch);
        }
        let mut nonce_bytes = [0u8; NONCE_LEN];
        nonce_bytes.copy_from_slice(&blob[6..HEADER_LEN]);

        let aes = key.aes_key()?;
        let aad_bytes = aad.to_bytes();
        let mut buf = blob[HEADER_LEN..].to_vec();
        let plain_len = aes
            .open_in_place(Nonce::assume_unique_for_key(nonce_bytes), Aad::from(aad_bytes.as_slice()), &mut buf)
            .map_err(|_| SyncCryptoError::DecryptionFailed)?
            .len();
        buf.truncate(plain_len);
        Ok(buf)
    }

    /// Seals a batch of [`SyncOp`] deltas into an opaque R2-ready blob.
    pub fn seal_delta_batch(key: &SyncKey, aad: &EnvelopeAad, ops: &[SyncOp]) -> Result<Vec<u8>, SyncCryptoError> {
        if aad.kind != EnvelopeKind::Delta {
            return Err(SyncCryptoError::KindMismatch);
        }
        let json = serde_json::to_vec(ops).map_err(|e| SyncCryptoError::Serialization(e.to_string()))?;
        Self::seal(key, aad, &json)
    }

    /// Opens and decodes a sealed batch of [`SyncOp`] deltas.
    pub fn open_delta_batch(key: &SyncKey, aad: &EnvelopeAad, blob: &[u8]) -> Result<Vec<SyncOp>, SyncCryptoError> {
        if aad.kind != EnvelopeKind::Delta {
            return Err(SyncCryptoError::KindMismatch);
        }
        let plain = Self::open(key, aad, blob)?;
        serde_json::from_slice(&plain).map_err(|e| SyncCryptoError::Serialization(e.to_string()))
    }

    /// Seals a [`CompactedSnapshot`] into an opaque R2-ready blob.
    pub fn seal_snapshot(
        key: &SyncKey,
        aad: &EnvelopeAad,
        snapshot: &CompactedSnapshot,
    ) -> Result<Vec<u8>, SyncCryptoError> {
        if aad.kind != EnvelopeKind::Snapshot {
            return Err(SyncCryptoError::KindMismatch);
        }
        let json = serde_json::to_vec(snapshot).map_err(|e| SyncCryptoError::Serialization(e.to_string()))?;
        Self::seal(key, aad, &json)
    }

    /// Opens, authenticates, and hash-verifies a sealed [`CompactedSnapshot`].
    pub fn open_snapshot(key: &SyncKey, aad: &EnvelopeAad, blob: &[u8]) -> Result<CompactedSnapshot, SyncCryptoError> {
        if aad.kind != EnvelopeKind::Snapshot {
            return Err(SyncCryptoError::KindMismatch);
        }
        let plain = Self::open(key, aad, blob)?;
        let snapshot: CompactedSnapshot =
            serde_json::from_slice(&plain).map_err(|e| SyncCryptoError::Serialization(e.to_string()))?;
        let _ = SyncState::from_snapshot(&snapshot)?;
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: u64 = 1_765_000_000_000;

    #[test]
    fn hlc_causality_and_deterministic_total_order() {
        let mut a = Hlc::zero("dev-a");
        let mut b = Hlc::zero("dev-b");

        let t1 = a.tick(T0);
        // Wall clock regressing still advances logical counter monotonically.
        let t2 = a.tick(T0 - 5_000);
        assert!(t2 > t1);
        assert_eq!((t2.wall_ms, t2.logical), (T0, 1));

        // Receiving a future HLC jumps wall_ms and bumps logical past remote.
        let t3 = b.receive(&t2, T0 - 10_000);
        assert!(t3 > t2);
        assert_eq!((t3.wall_ms, t3.logical, t3.device_id.as_str()), (T0, 2, "dev-b"));

        // Exact wall_ms & logical tie is broken deterministically by device_id.
        let x = Hlc::new(T0, 0, "dev-a");
        let y = Hlc::new(T0, 0, "dev-b");
        assert!(x < y);

        // Overflow on u16::MAX rolls cleanly into wall_ms + 1.
        let mut max_log = Hlc::new(T0, u16::MAX, "dev-a");
        let rolled = max_log.tick(T0);
        assert_eq!((rolled.wall_ms, rolled.logical), (T0 + 1, 0));
    }

    #[test]
    fn diverging_devices_converge_to_identical_sha256_regardless_of_delivery_order() {
        let mut clk_a = Hlc::zero("apple-tv");
        let mut clk_b = Hlc::zero("desktop-mac");

        let ops_a = vec![
            SyncOp::LibraryUpsert {
                hlc: clk_a.tick(T0 + 10),
                meta_id: "tt0133093".into(),
                ty: "movie".into(),
                name: "Sample Movie Alpha".into(),
                poster: Some("https://images.example/alpha.jpg".into()),
                background: Some("https://images.example/alpha-bg.jpg".into()),
                added_at: T0 + 10,
            },
            SyncOp::LibraryUpsert {
                hlc: clk_a.tick(T0 + 20),
                meta_id: "tt0903747".into(),
                ty: "series".into(),
                name: "Sample Series Beta".into(),
                poster: Some("https://images.example/beta.jpg".into()),
                background: None,
                added_at: T0 + 20,
            },
            SyncOp::ProgressUpsert {
                hlc: clk_a.tick(T0 + 30),
                meta_id: "tt0903747".into(),
                video_id: "tt0903747:1:2".into(),
                ty: "series".into(),
                season: Some(1),
                episode: Some(2),
                position_s: 1420,
                duration_s: 2880,
                name: Some("Sample Series Beta".into()),
                poster: Some("https://images.example/beta.jpg".into()),
            },
            SyncOp::PlaylistUpsert {
                hlc: clk_a.tick(T0 + 40),
                playlist_id: "pl-sci".into(),
                name: "Weekend Queue".into(),
                items: vec![
                    PlaylistRef { id: "tt0133093".into(), ty: "movie".into() },
                    PlaylistRef { id: "tt0903747".into(), ty: "series".into() },
                ],
            },
            SyncOp::AnimeLinkUpsert {
                hlc: clk_a.tick(T0 + 50),
                anilist: 1535,
                canonical: "tt0877057".into(),
                mal: Some(1535),
                kitsu: Some(1376),
            },
            SyncOp::SettingSet { hlc: clk_a.tick(T0 + 60), key: "subtitleLang".into(), value: json!("en") },
            SyncOp::SettingSet { hlc: clk_a.tick(T0 + 61), key: "volume".into(), value: json!(0.8) },
        ];

        // Device B works offline at overlapping wall clocks: deletes tt0133093 later, updates
        // a different setting key (`theme`), and races on `volume` with a newer HLC.
        let ops_b = vec![
            SyncOp::LibraryTombstone { hlc: clk_b.tick(T0 + 100), meta_id: "tt0133093".into() },
            SyncOp::ProgressUpsert {
                hlc: clk_b.tick(T0 + 110),
                meta_id: "tt0903747".into(),
                video_id: "tt0903747:1:2".into(),
                ty: "series".into(),
                season: Some(1),
                episode: Some(2),
                position_s: 2100,
                duration_s: 2880,
                name: Some("Sample Series Beta".into()),
                poster: Some("https://images.example/beta.jpg".into()),
            },
            SyncOp::SettingSet { hlc: clk_b.tick(T0 + 120), key: "theme".into(), value: json!("oled") },
            SyncOp::SettingSet { hlc: clk_b.tick(T0 + 121), key: "volume".into(), value: json!(0.65) },
            SyncOp::AnimeLinkTombstone { hlc: clk_b.tick(T0 + 130), anilist: 1535 },
        ];

        // Order 1: A then B
        let mut state_ab = SyncState::new();
        state_ab.apply_ops(ops_a.clone());
        state_ab.apply_ops(ops_b.clone());

        // Order 2: B then A
        let mut state_ba = SyncState::new();
        state_ba.apply_ops(ops_b.clone());
        state_ba.apply_ops(ops_a.clone());

        // Order 3: Interleaved + reversed + duplicated (idempotency & commutativity)
        let mut interleaved = Vec::new();
        for i in 0..ops_a.len().max(ops_b.len()) {
            if let Some(op) = ops_b.get(i) {
                interleaved.push(op.clone());
            }
            if let Some(op) = ops_a.get(i) {
                interleaved.push(op.clone());
            }
        }
        interleaved.reverse();
        let mut state_interleaved = SyncState::new();
        state_interleaved.apply_ops(interleaved.clone());
        state_interleaved.apply_ops(interleaved); // duplicate replay

        assert_eq!(state_ab, state_ba);
        assert_eq!(state_ab, state_interleaved);
        assert_eq!(state_ab.canonical_hash(), state_ba.canonical_hash());
        assert_eq!(state_ab.canonical_hash_hex(), state_interleaved.canonical_hash_hex());

        // Verify tombstone beat older write (`tt0133093` removed, `tt0903747` preserved with title+poster).
        assert!(state_ab.library.get("tt0133093").unwrap().is_tombstone());
        let beta = state_ab.library.get("tt0903747").unwrap().value.as_ref().unwrap();
        assert_eq!(beta.name, "Sample Series Beta");
        assert_eq!(beta.poster.as_deref(), Some("https://images.example/beta.jpg"));
        assert_eq!(state_ab.live_library().count(), 1);

        // Verify concurrent per-key settings BOTH survived and shared key resolved by HLC.
        let settings: BTreeMap<&str, &Value> = state_ab.live_settings().collect();
        assert_eq!(settings.get("subtitleLang"), Some(&&json!("en")));
        assert_eq!(settings.get("theme"), Some(&&json!("oled")));
        assert_eq!(settings.get("volume"), Some(&&json!(0.65)));

        // Verify newer progress won & anime tombstone beat older link.
        let ep = state_ab.progress["tt0903747"]["tt0903747:1:2"].value.as_ref().unwrap();
        assert_eq!(ep.position_s, 2100);
        assert_eq!(state_ab.live_anime_links().count(), 0);
    }

    #[test]
    fn tombstone_beats_older_write_and_newer_upsert_resurrects() {
        let mut state = SyncState::new();
        let write_old = SyncOp::LibraryUpsert {
            hlc: Hlc::new(T0, 0, "dev-a"),
            meta_id: "tt0000001".into(),
            ty: "movie".into(),
            name: "First Title".into(),
            poster: None,
            background: None,
            added_at: T0,
        };
        let delete_mid = SyncOp::LibraryTombstone { hlc: Hlc::new(T0 + 5, 0, "dev-b"), meta_id: "tt0000001".into() };
        let write_new = SyncOp::LibraryUpsert {
            hlc: Hlc::new(T0 + 10, 0, "dev-a"),
            meta_id: "tt0000001".into(),
            ty: "movie".into(),
            name: "Re-Added Title".into(),
            poster: Some("https://images.example/readded.jpg".into()),
            background: None,
            added_at: T0 + 10,
        };

        // Even if delete arrives first and old write arrives late, tombstone wins.
        state.apply_ops([delete_mid.clone(), write_old]);
        assert!(state.library["tt0000001"].is_tombstone());

        // Newer upsert resurrects it with full display metadata.
        state.apply_op(write_new);
        let live = state.library["tt0000001"].value.as_ref().unwrap();
        assert_eq!(live.name, "Re-Added Title");
        assert_eq!(live.poster.as_deref(), Some("https://images.example/readded.jpg"));
    }

    #[test]
    fn encrypted_envelope_roundtrip_and_tamper_rejection() {
        let salt = [7u8; 16];
        let key_nfc = SyncKey::derive_from_passphrase_with_rounds("caf\u{00e9}-pass", &salt, 1_000).unwrap();
        let key_nfd = SyncKey::derive_from_passphrase_with_rounds("cafe\u{0301}-pass", &salt, 1_000).unwrap();
        assert_eq!(key_nfc, key_nfd);

        let profile_key = key_nfc.derive_profile_subkey("acct-01", "prof-main").unwrap();
        let other_key = key_nfc.derive_profile_subkey("acct-01", "prof-kids").unwrap();
        assert_ne!(profile_key, other_key);

        let aad = EnvelopeAad::new("acct-01", "prof-main", EnvelopeKind::Delta, 42);
        let ops = vec![SyncOp::LibraryUpsert {
            hlc: Hlc::new(T0, 0, "dev-1"),
            meta_id: "tt0133093".into(),
            ty: "movie".into(),
            name: "Sample Movie".into(),
            poster: Some("https://images.example/poster.jpg".into()),
            background: None,
            added_at: T0,
        }];

        let blob1 = EncryptedEnvelope::seal_delta_batch(&profile_key, &aad, &ops).unwrap();
        let blob2 = EncryptedEnvelope::seal_delta_batch(&profile_key, &aad, &ops).unwrap();
        assert_ne!(blob1, blob2, "each seal must use a fresh random nonce");

        // Plaintext metadata must never appear in ciphertext.
        let lossy = String::from_utf8_lossy(&blob1);
        assert!(!lossy.contains("Sample Movie"));
        assert!(!lossy.contains("tt0133093"));

        // Exact AAD + key opens cleanly.
        assert_eq!(EncryptedEnvelope::open_delta_batch(&profile_key, &aad, &blob1).unwrap(), ops);

        // Wrong key fails.
        assert_eq!(
            EncryptedEnvelope::open_delta_batch(&other_key, &aad, &blob1),
            Err(SyncCryptoError::DecryptionFailed)
        );

        // 1-bit tamper anywhere in nonce, ciphertext, or GCM tag fails decryption.
        for bit_idx in [6usize, HEADER_LEN, blob1.len() / 2, blob1.len() - 1] {
            let mut tampered = blob1.clone();
            tampered[bit_idx] ^= 0x01;
            assert!(
                EncryptedEnvelope::open(&profile_key, &aad, &tampered).is_err(),
                "tamper at byte {bit_idx} must fail"
            );
        }

        // Any 1-field mismatch in AAD (account_id, profile_id, kind, seq) fails authentication.
        let bad_aads = [
            EnvelopeAad::new("acct-02", "prof-main", EnvelopeKind::Delta, 42),
            EnvelopeAad::new("acct-01", "prof-other", EnvelopeKind::Delta, 42),
            EnvelopeAad::new("acct-01", "prof-main", EnvelopeKind::Snapshot, 42),
            EnvelopeAad::new("acct-01", "prof-main", EnvelopeKind::Delta, 43),
        ];
        for bad in &bad_aads {
            assert!(EncryptedEnvelope::open(&profile_key, bad, &blob1).is_err());
        }
    }

    #[test]
    fn compacted_snapshot_hydrates_and_converges_with_post_snapshot_deltas() {
        let key = SyncKey::random().unwrap();
        let mut clk = Hlc::zero("dev-a");

        let batch1: Vec<SyncOp> = (0..50)
            .map(|i| SyncOp::LibraryUpsert {
                hlc: clk.tick(T0 + i),
                meta_id: format!("tt{:07}", 100_000 + i),
                ty: if i % 2 == 0 { "movie".into() } else { "series".into() },
                name: format!("Catalog Title {i}"),
                poster: Some(format!("https://images.example/{i}.jpg")),
                background: None,
                added_at: T0 + i,
            })
            .collect();
        let batch2 = vec![
            SyncOp::LibraryTombstone { hlc: clk.tick(T0 + 200), meta_id: "tt0100005".into() },
            SyncOp::SettingSet { hlc: clk.tick(T0 + 201), key: "autoplayNext".into(), value: json!(true) },
        ];

        // Full replay reference state.
        let mut reference = SyncState::new();
        reference.apply_ops(batch1.clone());
        reference.apply_ops(batch2.clone());

        // Compact after batch1, seal snapshot + batch2 delta, hydrate on fresh device.
        let mut pre_compact = SyncState::new();
        pre_compact.apply_ops(batch1);
        let snap = pre_compact.compact_snapshot(1, 10, None);
        let snap_aad = EnvelopeAad::new("acct-1", "prof-1", EnvelopeKind::Snapshot, 1);
        let snap_blob = EncryptedEnvelope::seal_snapshot(&key, &snap_aad, &snap).unwrap();

        let delta_aad = EnvelopeAad::new("acct-1", "prof-1", EnvelopeKind::Delta, 11);
        let delta_blob = EncryptedEnvelope::seal_delta_batch(&key, &delta_aad, &batch2).unwrap();

        // Fresh device opens snapshot + post-snapshot delta -> exact same SHA-256 hash!
        let opened_snap = EncryptedEnvelope::open_snapshot(&key, &snap_aad, &snap_blob).unwrap();
        let mut fresh = SyncState::from_snapshot(&opened_snap).unwrap();
        let opened_delta = EncryptedEnvelope::open_delta_batch(&key, &delta_aad, &delta_blob).unwrap();
        fresh.apply_ops(opened_delta);

        assert_eq!(fresh.canonical_hash(), reference.canonical_hash());
        assert_eq!(fresh.live_library().count(), 49);
        println!(
            "[e2ee_sync metrics] 2-op encrypted delta = {} B; 50-item encrypted snapshot = {} B",
            delta_blob.len(),
            snap_blob.len()
        );
        assert!(delta_blob.len() < 512, "2-op encrypted delta should be tiny, got {} B", delta_blob.len());
        assert!(snap_blob.len() < 16_384, "50-item encrypted snapshot got {} B", snap_blob.len());
    }
}
