//! Unified Polarity accounts, multi-profile management, encrypted settings sync, and compact
//! Supabase codecs shared across iOS/iPadOS, tvOS, Desktop, and Android.

pub mod avatars;
pub mod e2ee_sync;
pub mod progress_codec;
pub mod secrets;
pub mod settings_doc;
pub mod supabase;
pub mod sync;
pub mod title_display;
pub mod tv_sign_in;

pub use avatars::{avatar_def, next_avatar, normalize_avatar, AvatarDef, AvatarGroup, AVATARS};
pub use e2ee_sync::{
    AnimeLinkRecord, CompactedSnapshot, EncryptedEnvelope, EnvelopeAad, EnvelopeKind, Hlc, LibraryRecord, LwwRecord,
    PlaylistRecord, ProgressRecord, SyncCryptoError, SyncKey, SyncOp, SyncState,
};
pub use progress_codec::{
    decode_entries, decode_playlist_items, encode_entries, encode_playlist_items, from_pg_hex, newest_at, syncable_id,
    to_pg_hex, PlaylistRef, ProgressEntry, RemotePlaylist,
};
pub use secrets::{hash_pin, is_pin, needs_rehash, open, seal, verify_pin, Secrets, DEFAULT_ROUNDS};
pub use settings_doc::{
    changed_from, first_doc, from_wire, from_wire_with_rounds, is_synced_setting, merge_docs, opened_doc, read_secrets,
    same_doc, sealing, stable_json, to_wire, to_wire_with_rounds, with_defaults, with_unknown, Doc, Lock, LockPending,
    SealingDecision, DEVICE_ONLY, SECRET_KEYS,
};
pub use supabase::{
    AccountUser, AuthSession, FriendEntry, FriendRelationState, FriendRequestResult, FriendSettings, Profile,
    ProfileLock, ProfileLockPatch, PulledPlaylists, PulledSpace, PushSpaceResult, RemoteSettings, SupabaseClient,
    SupabaseConfig,
};
pub use sync::{AccountCache, ProfilePrivate, SavedSettingsState, SecretsSyncState, SetupSourceSummary, SyncSummary};
pub use title_display::{built_pictures, BuiltPictures};
pub use tv_sign_in::{format_tv_code, is_tv_code, normalize_tv_code, TvClaim, TvSignInRequest};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    #[error("Account server is not configured in this build.")]
    NotConfigured,
    #[error("{0}")]
    InvalidEmail(String),
    #[error("{0}")]
    InvalidCode(String),
    #[error("{0}")]
    CaptchaNeeded(String),
    #[error("{0}")]
    RateLimited(String),
    #[error("{0}")]
    EmailTaken(String),
    #[error("{0}")]
    ProfileLimit(String),
    #[error("{0}")]
    LibraryLimit(String),
    #[error("{0}")]
    ProgressLimit(String),
    #[error("{0}")]
    AnimeLinksLimit(String),
    #[error("{0}")]
    PlaylistLimit(String),
    #[error("{0}")]
    SettingsTooLarge(String),
    #[error("{0}")]
    NotSetUp(String),
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Unknown(String),
}

impl AccountError {
    pub fn is_limit(&self) -> bool {
        matches!(
            self,
            Self::LibraryLimit(_) | Self::ProgressLimit(_) | Self::AnimeLinksLimit(_) | Self::PlaylistLimit(_)
        )
    }
}
