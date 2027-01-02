//! Durable session, Secret Chat, and media cache persistence via `cranpose_services::blob_store`.

mod cache_references;
mod consumed_media;
pub(crate) use cache_references::{CacheReferences, MediaIndex};
pub(crate) use consumed_media::ConsumedMedia;
pub(crate) mod downloads;
mod draft_cache;
pub(crate) mod giveaway;
pub(crate) mod outbox;
pub(crate) use draft_cache::{DraftCache, DraftState, DraftSync};
pub(crate) mod recent_searches;

use core::fmt;
use std::collections::{HashMap, HashSet};

use crangram_mtproto::{DcId, Environment};
use crangram_secret::{SecretChat, decode_chats, encode_chats};
use cranpose_services::{MediaCache, application_directories, blob_store};
use zeroize::Zeroize;

use crate::{
    AccountKey,
    error::ClientError,
    model::{
        ChatId, ChatMessage, DeliveryState, MessageAttachment, MessageReaction, SharedBytes,
        TextSpan, TextStyleKind,
    },
};

/// Blob store namespace owning all CranGram persisted records.
pub const STORE_NAMESPACE: &str = "crangram";
pub(crate) const MEDIA_AUTOPLAY: &str = "media_autoplay_v1";
pub(crate) const DOWNLOAD_RULES: &str = "download_rules_v1";
pub(crate) const SCHEDULE_OFFSETS: &str = "schedule_offsets_v1";
pub(crate) const DEVICE_LOCATIONS: &str = "device_locations_v1";
pub(crate) const CONTACT_RECEIPTS: &str = "contacts_imported_v1";

pub(crate) fn account_blob_key(key: AccountKey, prefix: &str) -> String {
    format!("{prefix}_{}", key.storage_suffix())
}

pub(crate) fn scoped_key_for_session(session: &SessionRecord, prefix: &str) -> String {
    session
        .account_key()
        .map_or_else(|| prefix.to_owned(), |key| account_blob_key(key, prefix))
}

fn account_key(session: &SessionRecord, prefix: &str) -> Option<String> {
    session
        .account_key()
        .map(|key| account_blob_key(key, prefix))
}

fn active_account_key() -> Option<AccountKey> {
    load_session()
        .ok()
        .flatten()
        .and_then(|session| session.account_key())
}

fn scoped_key_for_active(prefix: &str) -> String {
    active_account_key().map_or_else(|| prefix.to_owned(), |key| account_blob_key(key, prefix))
}

const APP_LOCK_KEY: &str = "app_lock";
const IDLE_LOCK_KEY: &str = "app_lock_idle";
const APP_LOCK_PIN_PREFIX: &[u8] = b"pin1:";
const APP_LOCK_PIN_SALT_LEN: usize = 16;
const APP_LOCK_PIN_DIGEST_LEN: usize = 32;
const APP_LOCK_PIN_LEN: usize =
    APP_LOCK_PIN_PREFIX.len() + APP_LOCK_PIN_SALT_LEN + APP_LOCK_PIN_DIGEST_LEN;

/// Persisted local app-lock configuration inside the single `APP_LOCK_KEY` blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppLockRecord {
    Off,
    DeviceOnly,
    Pin {
        salt: [u8; APP_LOCK_PIN_SALT_LEN],
        digest: [u8; APP_LOCK_PIN_DIGEST_LEN],
    },
}

pub(crate) fn load_idle_lock() -> Result<crate::IdleLock, ClientError> {
    use crate::IdleLock;
    match blob_store()
        .read(STORE_NAMESPACE, IDLE_LOCK_KEY)?
        .as_deref()
    {
        None | Some(b"off") => Ok(IdleLock::Off),
        Some(b"1m") => Ok(IdleLock::Minute),
        Some(b"5m") => Ok(IdleLock::FiveMinutes),
        Some(b"1h") => Ok(IdleLock::Hour),
        Some(b"5h") => Ok(IdleLock::FiveHours),
        Some(_) => Err(ClientError::InvalidState("invalid idle lock preference")),
    }
}

pub(crate) fn save_idle_lock(choice: crate::IdleLock) -> Result<(), ClientError> {
    use crate::IdleLock;
    write_and_flush(
        IDLE_LOCK_KEY,
        match choice {
            IdleLock::Off => b"off",
            IdleLock::Minute => b"1m",
            IdleLock::FiveMinutes => b"5m",
            IdleLock::Hour => b"1h",
            IdleLock::FiveHours => b"5h",
        },
    )
}

pub(crate) fn load_app_lock_record() -> Result<AppLockRecord, ClientError> {
    match blob_store().read(STORE_NAMESPACE, APP_LOCK_KEY)?.as_deref() {
        None | Some(b"off") => Ok(AppLockRecord::Off),
        Some(b"on") => Ok(AppLockRecord::DeviceOnly),
        Some(bytes)
            if bytes.len() == APP_LOCK_PIN_LEN && bytes.starts_with(APP_LOCK_PIN_PREFIX) =>
        {
            let salt_start = APP_LOCK_PIN_PREFIX.len();
            let digest_start = salt_start + APP_LOCK_PIN_SALT_LEN;
            let mut salt = [0u8; APP_LOCK_PIN_SALT_LEN];
            let mut digest = [0u8; APP_LOCK_PIN_DIGEST_LEN];
            salt.copy_from_slice(&bytes[salt_start..digest_start]);
            digest.copy_from_slice(&bytes[digest_start..]);
            Ok(AppLockRecord::Pin { salt, digest })
        }
        Some(_) => Err(ClientError::InvalidState("invalid app lock preference")),
    }
}

pub(crate) fn save_app_lock_record(record: &AppLockRecord) -> Result<(), ClientError> {
    match record {
        AppLockRecord::Off => write_and_flush(APP_LOCK_KEY, b"off"),
        AppLockRecord::DeviceOnly => write_and_flush(APP_LOCK_KEY, b"on"),
        AppLockRecord::Pin { salt, digest } => {
            let mut out = [0u8; APP_LOCK_PIN_LEN];
            let salt_start = APP_LOCK_PIN_PREFIX.len();
            let digest_start = salt_start + APP_LOCK_PIN_SALT_LEN;
            out[..salt_start].copy_from_slice(APP_LOCK_PIN_PREFIX);
            out[salt_start..digest_start].copy_from_slice(salt);
            out[digest_start..].copy_from_slice(digest);
            let res = write_and_flush(APP_LOCK_KEY, &out);
            out.zeroize();
            res
        }
    }
}

const CACHE_RETENTION_KEY: &str = "cache_retention_v1";
const MEDIA_TIMES_KEY: &str = "cache_timestamps_v1";
const MEDIA_TIMES_MAGIC: [u8; 4] = *b"CGMT";
const MEDIA_TIMES_VERSION: u8 = 1;

type ChatRetention = std::collections::BTreeMap<crate::CacheScope, crate::CacheRetention>;

pub(crate) fn load_cache_retention_for_session(
    session: &SessionRecord,
) -> (crate::CacheRetention, ChatRetention) {
    let key = scoped_key_for_session(session, CACHE_RETENTION_KEY);
    match blob_store().read(STORE_NAMESPACE, &key) {
        Ok(None) => (crate::CacheRetention::default(), ChatRetention::new()),
        Ok(Some(bytes)) => decode_retention(&bytes).unwrap_or_else(|| {
            log::warn!("Skipping automatic eviction after an invalid retention record");
            (crate::CacheRetention::Forever, ChatRetention::new())
        }),
        Err(err) => {
            log::warn!("Could not load cache retention: {err}");
            (crate::CacheRetention::Forever, ChatRetention::new())
        }
    }
}

// A legacy record contains just the default byte. Each subsequent pair identifies
// a category or cloud peer and its interval. A truncated exception must never shorten retention.
fn decode_retention(bytes: &[u8]) -> Option<(crate::CacheRetention, ChatRetention)> {
    let preset = |raw| {
        crate::CacheRetention::ALL
            .into_iter()
            .find(|value| value.to_byte() == raw)
    };
    let mut input = SliceReader::new(bytes);
    let default = preset(input.u8().ok()?)?;
    let mut exceptions = ChatRetention::new();
    while input.remaining() > 0 {
        let scope = match input.u8().ok()? {
            1 => crate::CacheScope::Private,
            2 => crate::CacheScope::Groups,
            3 => crate::CacheScope::Channels,
            4 => crate::CacheScope::Chat(outbox::peer(&mut input).ok()?),
            _ => return None,
        };
        let window = preset(input.u8().ok()?)?;
        if exceptions.insert(scope, window).is_some() {
            return None;
        }
    }
    Some((default, exceptions))
}

pub(crate) fn save_cache_retention_for_session(
    session: &SessionRecord,
    retention: crate::CacheRetention,
    exceptions: &ChatRetention,
) -> Result<(), ClientError> {
    let key = scoped_key_for_session(session, CACHE_RETENTION_KEY);
    let mut bytes = vec![retention.to_byte()];
    for (&scope, &window) in exceptions {
        match scope {
            crate::CacheScope::Private => bytes.push(1),
            crate::CacheScope::Groups => bytes.push(2),
            crate::CacheScope::Channels => bytes.push(3),
            crate::CacheScope::Chat(chat) => {
                bytes.push(4);
                outbox::write_peer(&mut bytes, chat)?;
            }
        }
        bytes.push(window.to_byte());
    }
    write_and_flush(&key, &bytes)
}

// Keep unrecognised cache formats in the total without guessing the owner.
pub(crate) fn media_owner(media: &str) -> Option<ChatId> {
    if let Some(secret) = media.strip_prefix("sec_") {
        let (chat, _) = secret.split_once('_')?;
        return Some(ChatId::Secret(chat.parse().ok()?));
    }
    let rest = ["cloud_thumb_", "cloud_", "photo_", "motion_", "avatar_"]
        .into_iter()
        .find_map(|prefix| media.strip_prefix(prefix))?;
    let key: i64 = rest.split_once('_')?.0.parse().ok()?;
    cloud_chat(key)
}

pub(crate) fn cloud_chat(key: i64) -> Option<ChatId> {
    if key > 0 {
        Some(ChatId::User(key))
    } else if key < -ChatId::CHANNEL_OFFSET {
        Some(ChatId::Channel(key.checked_neg()? - ChatId::CHANNEL_OFFSET))
    } else {
        Some(ChatId::Group(-key))
    }
}

const MEDIA_FOLDER: &str = "media";
const MEDIA_LIMIT_KEY: &str = "file_cache_limit_mib_v1";

/// Device-wide budget for files and media saved by parts, in mebibytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCacheLimit(u64);

impl Default for FileCacheLimit {
    fn default() -> Self {
        // Preserve the original two GiB policy until the user changes it.
        Self(2048)
    }
}

impl FileCacheLimit {
    const MIB: u64 = 1 << 20;

    /// A positive whole number of mebibytes that fits in the byte counter.
    #[must_use]
    pub fn from_mib(value: u64) -> Option<Self> {
        (value != 0 && value <= u64::MAX / Self::MIB).then_some(Self(value))
    }

    pub(crate) fn from_bytes(bytes: u64) -> Option<Self> {
        Self::from_mib(bytes / Self::MIB)
    }

    /// Whole mebibytes shown in the editor.
    #[must_use]
    pub const fn mib(self) -> u64 {
        self.0
    }

    /// Maximum bytes for Cranpose's file cache.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.0 * Self::MIB
    }

    fn load() -> Result<Self, ClientError> {
        let stored = blob_store().read(STORE_NAMESPACE, MEDIA_LIMIT_KEY)?;
        Ok(stored
            .and_then(|bytes| bytes.as_slice().try_into().ok())
            .and_then(|raw| Self::from_mib(u64::from_le_bytes(raw)))
            .unwrap_or_default())
    }

    pub(crate) fn save(self) -> Result<(), ClientError> {
        write_and_flush(MEDIA_LIMIT_KEY, &self.0.to_le_bytes())
    }
}
// Versions before 0.1.18 kept the pieces of streamed files here.
const OLD_STREAM_NAMESPACE: &str = "crangram-stream";

/// Blob key for the primary MTProto session record.
pub const SESSION_KEY: &str = "session";

/// Blob key for encoded Secret Chat sessions (`CGSC` v1).
pub const SECRETS_KEY: &str = "secrets";

/// Key prefix for persisted decrypted Secret Chat message logs (`CGSM` v1).
pub const SECRET_MSGS_KEY_PREFIX: &str = "secret_msgs_";

/// Blob key for persisted unsent message drafts (`CGDR` v1).
pub const DRAFTS_KEY: &str = "drafts";
const TOPIC_DRAFTS_KEY: &str = "topic_drafts";
const TOPIC_DRAFTS_MAGIC: [u8; 4] = *b"CGTD";
const DRAFT_PREVIEW_PREFS_KEY: &str = "draft_preview_prefs";
const DRAFT_PREVIEW_PREFS_MAGIC: [u8; 4] = *b"CGDP";
const DRAFT_PREVIEW_PREFS_VERSION: u8 = 1;
const SEND_AS_KEY: &str = "send_as_defaults";
const SEND_AS_MAGIC: [u8; 4] = *b"CGSA";
const SEND_AS_VERSION: u8 = 1;

/// Blob key for persisted client UI preferences (`CGPR` v1).
pub const PREFS_KEY: &str = "prefs";

const TRANSLATION_PREFS_KEY: &str = "translation_prefs";
const TRANSLATION_PREFS_MAGIC: [u8; 4] = *b"CGTR";
const TRANSLATION_PREFS_VERSION: u8 = 1;

/// Blob key for the glass that the user tuned, as UTF-8 text. Version 0.1.13 kept numbers with
/// another meaning under `glass`. That record stays where it is.
pub const GLASS_KEY: &str = "glass_optics";
/// Key of the text that names the look of the app.
pub const APPEARANCE_KEY: &str = "appearance";
const DEFAULT_REACTION_KEY: &str = "default_reaction";
const DEFAULT_LAUNCH_FOLDER_KEY: &str = "default_launch_folder";
const FORUM_TOPIC_LAYOUT_KEY: &str = "forum_topic_layout";

/// Key prefix for cached downloaded media blobs.
pub const MEDIA_KEY_PREFIX: &str = "media_";

/// Four-byte header magic identifying encoded [`SessionRecord`] blobs.
pub const SESSION_MAGIC: [u8; 4] = *b"CGSN";

/// Four-byte header magic identifying persisted Secret Chat message blobs.
pub const SECRET_MSGS_MAGIC: [u8; 4] = *b"CGSM";

/// Four-byte header magic identifying persisted draft maps.
pub const DRAFTS_MAGIC: [u8; 4] = *b"CGDR";

/// Four-byte header magic identifying persisted preference blobs.
pub const PREFS_MAGIC: [u8; 4] = *b"CGPR";

/// Current binary format version for [`SessionRecord`].
pub const SESSION_VERSION: u8 = 1;

/// Current binary format version for `CGSM` Secret Chat message logs.
pub const SECRET_MSGS_VERSION: u8 = 1;

/// Current binary format version for `CGDR` drafts.
pub const DRAFTS_VERSION: u8 = 1;

/// Current binary format version for `CGPR` preferences.
pub const PREFS_VERSION: u8 = 1;

const AUTH_KEY_LEN: usize = 256;
const MAX_API_HASH_LEN: usize = 256;
const MAX_STORED_ITEMS: usize = 100_000;
const MAX_STORED_BYTES: usize = 16 * 1024 * 1024;

/// Persisted decrypted Secret Chat message paired with its optional absolute expiry timestamp.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredSecretMessage {
    /// Decrypted message view model (media bytes live under `media_sec_<chat_id>_<msg_id>`).
    pub message: ChatMessage,
    /// Absolute Unix expiry timestamp in milliseconds once the TTL countdown has started.
    pub expires_at_ms: Option<u64>,
}

/// Returns compile-time Telegram API credentials embedded via `CRANGRAM_API_ID`
/// and `CRANGRAM_API_HASH` (used by release binaries), if both are valid.
#[must_use]
pub fn bundled_api_credentials() -> Option<(i32, &'static str)> {
    let raw_id = option_env!("CRANGRAM_API_ID")?.trim();
    let raw_hash = option_env!("CRANGRAM_API_HASH")?.trim();
    let api_id = raw_id.parse::<i32>().ok()?;
    if api_id <= 0 || raw_hash.len() < 16 {
        return None;
    }
    Some((api_id, raw_hash))
}

/// Persisted MTProto session credentials, home DC, clock offset, and updates cursor.
///
/// Sensitive fields (`api_hash` and `auth_key`) are zeroized on drop and redacted from `Debug`.
#[derive(Clone)]
pub struct SessionRecord {
    /// Developer application ID from `my.telegram.org`.
    pub api_id: i32,
    /// Developer application hash (zeroized on drop).
    pub api_hash: String,
    /// Production or test Telegram environment.
    pub env: Environment,
    /// User's home data center ID.
    pub home_dc: DcId,
    /// Established 2048-bit MTProto authorization key (zeroized on drop).
    pub auth_key: Option<[u8; AUTH_KEY_LEN]>,
    /// Last accepted MTProto server salt.
    pub server_salt: i64,
    /// Seconds added to local Unix time to match server time.
    pub time_offset_secs: f64,
    /// Authorized Telegram user ID, once signed in.
    pub user_id: Option<i64>,
    /// Updates cursor `pts`.
    pub pts: i32,
    /// Secret-chat / encrypted updates cursor `qts`.
    pub qts: i32,
    /// Updates sequence cursor `seq`.
    pub seq: i32,
    /// Last updates Unix timestamp `date`.
    pub date: i32,
}

impl Default for SessionRecord {
    fn default() -> Self {
        Self {
            api_id: 0,
            api_hash: String::new(),
            env: Environment::Production,
            home_dc: DcId(2),
            auth_key: None,
            server_salt: 0,
            time_offset_secs: 0.0,
            user_id: None,
            pts: 0,
            qts: 0,
            seq: 0,
            date: 0,
        }
    }
}

impl fmt::Debug for SessionRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionRecord")
            .field("api_id", &self.api_id)
            .field("has_api_hash", &!self.api_hash.is_empty())
            .field("env", &self.env)
            .field("home_dc", &self.home_dc)
            .field("has_auth_key", &self.auth_key.is_some())
            .field("user_id", &self.user_id)
            .field("pts", &self.pts)
            .field("qts", &self.qts)
            .field("seq", &self.seq)
            .field("date", &self.date)
            .finish()
    }
}

impl Drop for SessionRecord {
    fn drop(&mut self) {
        self.api_hash.zeroize();
        if let Some(ref mut key) = self.auth_key {
            key.zeroize();
        }
    }
}

impl SessionRecord {
    /// Populates missing API credentials from compile-time release defaults when available.
    pub fn apply_bundled_api_credentials(&mut self) {
        if !self.has_api_credentials()
            && let Some((api_id, api_hash)) = bundled_api_credentials()
        {
            self.api_id = api_id;
            api_hash.clone_into(&mut self.api_hash);
        }
    }

    /// Encodes this record into the versioned `CGSN` v1 binary format.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let hash_bytes = self.api_hash.as_bytes();
        let hash_len = hash_bytes.len().min(MAX_API_HASH_LEN);
        let mut out = Vec::with_capacity(64 + hash_len + AUTH_KEY_LEN);
        out.extend_from_slice(&SESSION_MAGIC);
        out.push(SESSION_VERSION);
        out.extend_from_slice(&self.api_id.to_le_bytes());
        #[expect(
            clippy::cast_possible_truncation,
            reason = "hash_len is capped at MAX_API_HASH_LEN (256)"
        )]
        out.extend_from_slice(&(hash_len as u16).to_le_bytes());
        out.extend_from_slice(&hash_bytes[..hash_len]);
        out.push(match self.env {
            Environment::Production => 0,
            Environment::Test => 1,
        });
        out.extend_from_slice(&self.home_dc.as_i16().to_le_bytes());
        match self.auth_key {
            Some(ref key) => {
                out.push(1);
                out.extend_from_slice(key);
            }
            None => out.push(0),
        }
        out.extend_from_slice(&self.server_salt.to_le_bytes());
        out.extend_from_slice(&self.time_offset_secs.to_le_bytes());
        match self.user_id {
            Some(uid) => {
                out.push(1);
                out.extend_from_slice(&uid.to_le_bytes());
            }
            None => out.push(0),
        }
        out.extend_from_slice(&self.pts.to_le_bytes());
        out.extend_from_slice(&self.qts.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.date.to_le_bytes());
        out
    }

    /// Decodes a [`SessionRecord`] from a versioned `CGSN` v1 buffer.
    pub fn decode(bytes: &[u8]) -> Result<Self, ClientError> {
        let mut r = SliceReader::new(bytes);
        if r.fixed::<4>()? != SESSION_MAGIC {
            return Err(ClientError::InvalidState("invalid session magic"));
        }
        if r.u8()? != SESSION_VERSION {
            return Err(ClientError::InvalidState("unsupported session version"));
        }
        let api_id = r.i32()?;
        let hash_len = usize::from(r.u16()?);
        if hash_len > MAX_API_HASH_LEN {
            return Err(ClientError::InvalidState("api_hash exceeds maximum length"));
        }
        let hash_slice = r.slice(hash_len)?;
        let api_hash = core::str::from_utf8(hash_slice)
            .map(str::to_owned)
            .map_err(|_| ClientError::InvalidState("api_hash is not valid UTF-8"))?;
        let env = match r.u8()? {
            0 => Environment::Production,
            1 => Environment::Test,
            _ => return Err(ClientError::InvalidState("invalid session environment")),
        };
        let home_dc = DcId::new(r.i16()?)
            .ok_or(ClientError::InvalidState("invalid home DC ID in session"))?;
        let auth_key = match r.u8()? {
            0 => None,
            1 => Some(r.fixed::<AUTH_KEY_LEN>()?),
            _ => return Err(ClientError::InvalidState("invalid auth_key flag")),
        };
        let server_salt = r.i64()?;
        let time_offset_secs = f64::from_le_bytes(r.fixed::<8>()?);
        let user_id = match r.u8()? {
            0 => None,
            1 => Some(r.i64()?),
            _ => return Err(ClientError::InvalidState("invalid user_id flag")),
        };
        let pts = r.i32()?;
        let qts = r.i32()?;
        let seq = r.i32()?;
        let date = r.i32()?;
        if r.remaining() != 0 {
            return Err(ClientError::InvalidState("trailing bytes in session"));
        }
        Ok(Self {
            api_id,
            api_hash,
            env,
            home_dc,
            auth_key,
            server_salt,
            time_offset_secs,
            user_id,
            pts,
            qts,
            seq,
            date,
        })
    }

    /// Clears authorization credentials while keeping developer API credentials intact.
    pub fn clear_auth(&mut self) {
        if let Some(ref mut key) = self.auth_key {
            key.zeroize();
        }
        self.auth_key = None;
        self.server_salt = 0;
        self.time_offset_secs = 0.0;
        self.user_id = None;
        self.pts = 0;
        self.qts = 0;
        self.seq = 0;
        self.date = 0;
    }

    /// Returns `true` when non-empty Telegram API credentials have been configured.
    #[must_use]
    pub const fn has_api_credentials(&self) -> bool {
        self.api_id > 0 && !self.api_hash.is_empty()
    }

    /// Returns this session's unique [`AccountKey`] once both `user_id` and `auth_key` exist.
    #[must_use]
    pub const fn account_key(&self) -> Option<AccountKey> {
        match (self.user_id, self.auth_key.as_ref()) {
            (Some(user_id), Some(_)) => Some(AccountKey::new(self.env, user_id)),
            _ => None,
        }
    }
}

/// Loads the persisted [`SessionRecord`], returning `Ok(None)` when absent.
pub fn load_session() -> Result<Option<SessionRecord>, ClientError> {
    load_session_at_key(SESSION_KEY)
}

/// Persists `record` atomically in the platform blob store and zeroizes the temporary buffer.
pub fn save_session(record: &SessionRecord) -> Result<(), ClientError> {
    save_session_at_key(SESSION_KEY, record)
}

/// Removes the stored session record.
pub fn clear_session() -> Result<(), ClientError> {
    remove_and_flush(SESSION_KEY)
}

/// Loads the persisted [`SessionRecord`] for one specific multi-account entry (`A05`).
pub fn load_account_session(key: AccountKey) -> Result<Option<SessionRecord>, ClientError> {
    load_session_at_key(&account_blob_key(key, SESSION_KEY))
}

/// Persists one account's [`SessionRecord`] under its isolated key (`A05`).
pub fn save_account_session(key: AccountKey, record: &SessionRecord) -> Result<(), ClientError> {
    save_session_at_key(&account_blob_key(key, SESSION_KEY), record)
}

/// Removes one account's stored [`SessionRecord`] without touching other accounts (`A05`).
pub fn clear_account_session(key: AccountKey) -> Result<(), ClientError> {
    remove_and_flush(&account_blob_key(key, SESSION_KEY))
}

fn load_session_at_key(key: &str) -> Result<Option<SessionRecord>, ClientError> {
    let Some(mut bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(None);
    };
    let decoded = SessionRecord::decode(&bytes);
    bytes.zeroize();
    decoded.map(Some)
}

fn save_session_at_key(key: &str, record: &SessionRecord) -> Result<(), ClientError> {
    let mut encoded = record.encode();
    let res = write_and_flush(key, &encoded);
    encoded.zeroize();
    res
}

/// Migrates legacy single-account unscoped blobs into `key`'s isolated store once (`A05`).
pub fn migrate_legacy_account_blobs(key: AccountKey) -> Result<(), ClientError> {
    const LEGACY_KEYS: &[&str] = &[
        DRAFTS_KEY,
        TOPIC_DRAFTS_KEY,
        DRAFT_PREVIEW_PREFS_KEY,
        SECRETS_KEY,
        SEND_AS_KEY,
        TRANSLATION_PREFS_KEY,
        DEFAULT_REACTION_KEY,
        "data_usage_v1",
        CACHE_RETENTION_KEY,
        MEDIA_TIMES_KEY,
        "contacts_sync_opt_in",
    ];
    let store = blob_store();
    let mut changed = false;
    for &legacy in LEGACY_KEYS {
        if let Some(mut bytes) = store.read(STORE_NAMESPACE, legacy)? {
            let scoped = account_blob_key(key, legacy);
            if store.read(STORE_NAMESPACE, &scoped)?.is_none() {
                store.write(STORE_NAMESPACE, &scoped, &bytes)?;
            }
            bytes.zeroize();
            store.remove(STORE_NAMESPACE, legacy)?;
            changed = true;
        }
    }
    let suffix = key.storage_suffix();
    for existing in store.list_keys(STORE_NAMESPACE)? {
        let Some(tail) = existing.strip_prefix(SECRET_MSGS_KEY_PREFIX) else {
            continue;
        };
        if tail.parse::<i32>().is_err() {
            continue;
        }
        if let Some(mut bytes) = store.read(STORE_NAMESPACE, &existing)? {
            let scoped = format!("{SECRET_MSGS_KEY_PREFIX}{suffix}_{tail}");
            if store.read(STORE_NAMESPACE, &scoped)?.is_none() {
                store.write(STORE_NAMESPACE, &scoped, &bytes)?;
            }
            bytes.zeroize();
            store.remove(STORE_NAMESPACE, &existing)?;
            changed = true;
        }
    }
    if changed {
        store.flush()?;
    }
    Ok(())
}

/// Controls whether per-user audio queue storage should also be wiped when clearing an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioQueueCleanup {
    /// Remove the persisted audio queue for this user ID.
    Remove,
    /// Keep the persisted audio queue because another environment still uses the same user ID.
    KeepShared,
}

/// Clears every local persisted store owned by `key` without affecting other accounts (`A05`).
pub fn clear_account_blobs(
    key: AccountKey,
    audio_queue: AudioQueueCleanup,
) -> Result<(), ClientError> {
    const SCOPED_PREFIXES: &[&str] = &[
        SESSION_KEY,
        DRAFTS_KEY,
        TOPIC_DRAFTS_KEY,
        DRAFT_PREVIEW_PREFS_KEY,
        SECRETS_KEY,
        SEND_AS_KEY,
        TRANSLATION_PREFS_KEY,
        DEFAULT_REACTION_KEY,
        "downloads_v1",
        "recent_v1",
        DOWNLOAD_RULES,
        MEDIA_AUTOPLAY,
        "data_usage_v1",
        CACHE_RETENTION_KEY,
        MEDIA_TIMES_KEY,
        "contacts_sync_opt_in",
        CONTACT_RECEIPTS,
        DEVICE_LOCATIONS,
        SCHEDULE_OFFSETS,
        consumed_media::PREFIX,
    ];
    let secret_ids: Vec<i32> = load_secrets_at_key(&account_blob_key(key, SECRETS_KEY))
        .unwrap_or_default()
        .into_iter()
        .map(|chat| chat.id().0)
        .collect();
    let store = blob_store();
    let mut removed = false;
    for &prefix in SCOPED_PREFIXES {
        let scoped = account_blob_key(key, prefix);
        store.remove(STORE_NAMESPACE, &scoped)?;
        removed = true;
    }
    let outbox_prefix = outbox::prefix(key);
    let giveaway_prefix = giveaway::prefix(key);
    let keys = store.list_keys(STORE_NAMESPACE)?;
    let own_files = outbox::document::pinned(keys.iter().filter(|k| k.starts_with(&outbox_prefix)));
    let other_files =
        outbox::document::pinned(keys.iter().filter(|k| !k.starts_with(&outbox_prefix)));
    let secret_msg_prefix = format!("{SECRET_MSGS_KEY_PREFIX}{}_", key.storage_suffix());
    for blob_key in keys {
        let matches_secret_msgs = blob_key.starts_with(&secret_msg_prefix);
        let matches_secret_media = secret_ids
            .iter()
            .any(|chat_id| blob_key.starts_with(&format!("{MEDIA_KEY_PREFIX}sec_{chat_id}_")));
        let private_upload = own_files.contains(&blob_key) && !other_files.contains(&blob_key);
        if matches_secret_msgs
            || matches_secret_media
            || private_upload
            || blob_key.starts_with(&outbox_prefix)
            || blob_key.starts_with(&giveaway_prefix)
        {
            store.remove(STORE_NAMESPACE, &blob_key)?;
            removed = true;
        }
    }
    if removed {
        store.flush()?;
    }
    crate::audio_queue::remove_account_queue(key);
    if audio_queue == AudioQueueCleanup::Remove {
        crate::audio_queue::clear_audio_queue_storage(key.user_id);
    }
    Ok(())
}

/// Loads persisted Secret Chats (`CGSC` v1), returning an empty list when absent.
pub fn load_secrets() -> Result<Vec<SecretChat>, ClientError> {
    load_secrets_at_key(&scoped_key_for_active(SECRETS_KEY))
}

pub(crate) fn load_secrets_for_session(
    session: &SessionRecord,
) -> Result<Vec<SecretChat>, ClientError> {
    load_secrets_at_key(&scoped_key_for_session(session, SECRETS_KEY))
}

fn load_secrets_at_key(key: &str) -> Result<Vec<SecretChat>, ClientError> {
    let Some(mut bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(Vec::new());
    };
    let decoded = decode_chats(&bytes);
    bytes.zeroize();
    Ok(decoded?)
}

/// Persists all Secret Chats atomically and zeroizes the temporary serialized buffer.
pub fn save_secrets(chats: &[SecretChat]) -> Result<(), ClientError> {
    save_secrets_at_key(&scoped_key_for_active(SECRETS_KEY), chats)
}

pub(crate) fn save_secrets_for_session(
    session: &SessionRecord,
    chats: &[SecretChat],
) -> Result<(), ClientError> {
    save_secrets_at_key(&scoped_key_for_session(session, SECRETS_KEY), chats)
}

fn save_secrets_at_key(key: &str, chats: &[SecretChat]) -> Result<(), ClientError> {
    let mut encoded = encode_chats(chats);
    let res = write_and_flush(key, &encoded);
    encoded.zeroize();
    res
}

/// Removes all persisted Secret Chat sessions for the active account.
pub fn clear_secrets() -> Result<(), ClientError> {
    remove_and_flush(&scoped_key_for_active(SECRETS_KEY))
}

/// Loads persisted decrypted messages for one Secret Chat (`CGSM` v1).
pub fn load_secret_messages(chat_id: i32) -> Result<Vec<StoredSecretMessage>, ClientError> {
    load_secret_messages_at_key(active_account_key(), chat_id)
}

pub(crate) fn load_secret_messages_for_session(
    session: &SessionRecord,
    chat_id: i32,
) -> Result<Vec<StoredSecretMessage>, ClientError> {
    load_secret_messages_at_key(session.account_key(), chat_id)
}

fn load_secret_messages_at_key(
    account: Option<AccountKey>,
    chat_id: i32,
) -> Result<Vec<StoredSecretMessage>, ClientError> {
    let key = secret_msgs_key_for(account, chat_id);
    let Some(mut bytes) = blob_store().read(STORE_NAMESPACE, &key)? else {
        return Ok(Vec::new());
    };
    let decoded = decode_secret_messages(&bytes);
    bytes.zeroize();
    let mut items = decoded?;
    for item in &mut items {
        let media_key = format!("sec_{chat_id}_{}", item.message.id);
        if let Some(ref mut attachment) = item.message.attachment {
            match attachment {
                MessageAttachment::Photo {
                    bytes: slot, still, ..
                }
                | MessageAttachment::LivePhoto {
                    bytes: slot, still, ..
                } => {
                    if let Ok(Some(cached)) = load_media(&media_key) {
                        *slot = Some(SharedBytes::from(cached));
                        *still = crate::PhotoStill::Original;
                    }
                }
                MessageAttachment::VoiceNote { ogg_bytes, .. } => {
                    if let Ok(Some(cached)) = load_media(&media_key) {
                        *ogg_bytes = Some(SharedBytes::from(cached));
                    }
                }
                MessageAttachment::Document {
                    downloaded,
                    downloading,
                    ..
                } => {
                    if matches!(load_media(&media_key), Ok(Some(_))) {
                        *downloaded = true;
                        *downloading = false;
                    }
                }
                MessageAttachment::Video {
                    downloaded,
                    downloading,
                    ..
                }
                | MessageAttachment::Audio {
                    downloaded,
                    downloading,
                    ..
                } => {
                    if matches!(load_media(&media_key), Ok(Some(_))) {
                        *downloaded = true;
                        *downloading = false;
                    }
                }
                MessageAttachment::Sticker { .. }
                | MessageAttachment::WebPage { .. }
                | MessageAttachment::Poll { .. }
                | MessageAttachment::Checklist { .. }
                | MessageAttachment::Contact { .. }
                | MessageAttachment::GeoPoint { .. }
                | MessageAttachment::Venue { .. }
                | MessageAttachment::GeoLive { .. }
                | MessageAttachment::Restricted
                | MessageAttachment::Unsupported
                | MessageAttachment::SuggestedProfilePhoto { .. }
                | MessageAttachment::NoForwardsRequest { .. }
                | MessageAttachment::PaidAlbum(_)
                | MessageAttachment::PaidPreview { .. }
                | MessageAttachment::Giveaway { .. }
                | MessageAttachment::IllustratedInvoice { .. }
                | MessageAttachment::InfoCard { .. }
                | MessageAttachment::EphemeralMedia(_)
                | MessageAttachment::Dice { .. } => {}
            }
        }
    }
    Ok(items)
}

/// Persists decrypted messages for one Secret Chat (`CGSM` v1) and flushes durable storage.
pub fn save_secret_messages(
    chat_id: i32,
    messages: &[StoredSecretMessage],
) -> Result<(), ClientError> {
    save_secret_messages_at_key(active_account_key(), chat_id, messages)
}

pub(crate) fn save_secret_messages_for_session(
    session: &SessionRecord,
    chat_id: i32,
    messages: &[StoredSecretMessage],
) -> Result<(), ClientError> {
    save_secret_messages_at_key(session.account_key(), chat_id, messages)
}

fn save_secret_messages_at_key(
    account: Option<AccountKey>,
    chat_id: i32,
    messages: &[StoredSecretMessage],
) -> Result<(), ClientError> {
    let key = secret_msgs_key_for(account, chat_id);
    let mut encoded = encode_secret_messages(messages);
    let res = write_and_flush(&key, &encoded);
    encoded.zeroize();
    res
}

/// Removes persisted decrypted messages for one Secret Chat.
pub fn clear_secret_messages(chat_id: i32) -> Result<(), ClientError> {
    remove_and_flush(&secret_msgs_key_for(active_account_key(), chat_id))
}

pub(crate) fn clear_secret_messages_for_session(
    session: &SessionRecord,
    chat_id: i32,
) -> Result<(), ClientError> {
    remove_and_flush(&secret_msgs_key_for(session.account_key(), chat_id))
}

/// Removes every persisted `secret_msgs_*` record belonging to the active account.
pub fn clear_all_secret_messages() -> Result<(), ClientError> {
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    let active = active_account_key();
    let scoped_prefix = active.map(|k| format!("{SECRET_MSGS_KEY_PREFIX}{}_", k.storage_suffix()));
    let mut removed = false;
    for key in keys {
        let should_remove = match &scoped_prefix {
            Some(prefix) => key.starts_with(prefix),
            None => key
                .strip_prefix(SECRET_MSGS_KEY_PREFIX)
                .is_some_and(|tail| tail.parse::<i32>().is_ok()),
        };
        if should_remove {
            store.remove(STORE_NAMESPACE, &key)?;
            removed = true;
        }
    }
    if removed {
        store.flush()?;
    }
    Ok(())
}

/// Loads persisted chat drafts in the original CGDR format.
pub fn load_drafts() -> Result<HashMap<i64, String>, ClientError> {
    load_drafts_at_key(&scoped_key_for_active(DRAFTS_KEY)).map(|cache| cache.texts)
}

pub(crate) fn load_drafts_for_session(
    session: &SessionRecord,
) -> Result<DraftCache<i64>, ClientError> {
    load_drafts_at_key(&scoped_key_for_session(session, DRAFTS_KEY))
}

fn load_drafts_at_key(key: &str) -> Result<DraftCache<i64>, ClientError> {
    #[expect(
        clippy::redundant_closure_for_method_calls,
        reason = "SliceReader::i64 alone fixes the buffer lifetime before the blob is read"
    )]
    load_draft_map(
        key,
        DRAFTS_MAGIC,
        |r| r.i64(),
        |&key| {
            Some(crate::client::DraftTarget {
                chat: cloud_chat(key)?,
                topic_id: None,
            })
        },
    )
}

/// Persists chat drafts without touching forum topics.
pub fn save_drafts(drafts: &HashMap<i64, String>) -> Result<(), ClientError> {
    save_drafts_at_key(&scoped_key_for_active(DRAFTS_KEY), drafts, &HashMap::new())
}

pub(crate) fn save_drafts_for_session(
    session: &SessionRecord,
    drafts: &DraftCache<i64>,
) -> Result<(), ClientError> {
    save_drafts_at_key(
        &scoped_key_for_session(session, DRAFTS_KEY),
        &drafts.texts,
        &drafts.states,
    )
}

fn save_drafts_at_key(
    key: &str,
    drafts: &HashMap<i64, String>,
    sync: &HashMap<i64, DraftState>,
) -> Result<(), ClientError> {
    save_draft_map(key, DRAFTS_MAGIC, drafts, sync, |out, chat| {
        out.extend_from_slice(&chat.to_le_bytes());
    })
}

/// Drafts indexed by the stable chat key and the topic root message ID.
pub type TopicDrafts = HashMap<(i64, i32), String>;

/// Loads forum drafts independently of chat drafts.
pub fn load_topic_drafts() -> Result<TopicDrafts, ClientError> {
    load_topic_drafts_at_key(&scoped_key_for_active(TOPIC_DRAFTS_KEY)).map(|cache| cache.texts)
}

pub(crate) fn load_topic_drafts_for_session(
    session: &SessionRecord,
) -> Result<DraftCache<(i64, i32)>, ClientError> {
    load_topic_drafts_at_key(&scoped_key_for_session(session, TOPIC_DRAFTS_KEY))
}

fn load_topic_drafts_at_key(key: &str) -> Result<DraftCache<(i64, i32)>, ClientError> {
    load_draft_map(
        key,
        TOPIC_DRAFTS_MAGIC,
        |r| Ok((r.i64()?, r.i32()?)),
        |&(key, topic)| {
            Some(crate::client::DraftTarget {
                chat: cloud_chat(key)?,
                topic_id: Some(topic),
            })
        },
    )
}

/// Persists the exact text of unsent forum messages.
pub fn save_topic_drafts(drafts: &TopicDrafts) -> Result<(), ClientError> {
    save_topic_drafts_at_key(
        &scoped_key_for_active(TOPIC_DRAFTS_KEY),
        drafts,
        &HashMap::new(),
    )
}

pub(crate) fn save_topic_drafts_for_session(
    session: &SessionRecord,
    drafts: &DraftCache<(i64, i32)>,
) -> Result<(), ClientError> {
    save_topic_drafts_at_key(
        &scoped_key_for_session(session, TOPIC_DRAFTS_KEY),
        &drafts.texts,
        &drafts.states,
    )
}

fn save_topic_drafts_at_key(
    key: &str,
    drafts: &TopicDrafts,
    sync: &HashMap<(i64, i32), DraftState>,
) -> Result<(), ClientError> {
    save_draft_map(
        key,
        TOPIC_DRAFTS_MAGIC,
        drafts,
        sync,
        |out, (chat, topic)| {
            out.extend_from_slice(&chat.to_le_bytes());
            out.extend_from_slice(&topic.to_le_bytes());
        },
    )
}

/// Removes persisted chat and forum drafts on logout.
pub fn clear_drafts() -> Result<(), ClientError> {
    let chats = remove_and_flush(&scoped_key_for_active(DRAFTS_KEY));
    let topics = remove_and_flush(&scoped_key_for_active(TOPIC_DRAFTS_KEY));
    let prefs = remove_and_flush(&scoped_key_for_active(DRAFT_PREVIEW_PREFS_KEY));
    chats.and(topics).and(prefs)
}

/// Persisted link-preview preferences keyed by `(stable_chat_key, optional_topic_id)` (`M04`).
pub type DraftPreviewPrefs = HashMap<(i64, Option<i32>), crate::DraftPreviewPreference>;

pub(crate) fn load_draft_preview_prefs_for_session(
    session: &SessionRecord,
) -> Result<DraftPreviewPrefs, ClientError> {
    let key = scoped_key_for_session(session, DRAFT_PREVIEW_PREFS_KEY);
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, &key)? else {
        return Ok(HashMap::new());
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != DRAFT_PREVIEW_PREFS_MAGIC || r.u8()? != DRAFT_PREVIEW_PREFS_VERSION {
        return Err(ClientError::InvalidState(
            "invalid draft preview prefs record",
        ));
    }
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("draft preview prefs count overflow"))?;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft preview prefs"));
    }
    let mut out = HashMap::with_capacity(count);
    for _ in 0..count {
        let chat_key = r.i64()?;
        let topic_id = if r.bool_u8()? { Some(r.i32()?) } else { None };
        let pref = crate::DraftPreviewPreference::from_byte(r.u8()?);
        if pref != crate::DraftPreviewPreference::Automatic {
            out.insert((chat_key, topic_id), pref);
        }
    }
    Ok(out)
}

pub(crate) fn save_draft_preview_prefs_for_session(
    session: &SessionRecord,
    prefs: &DraftPreviewPrefs,
) -> Result<(), ClientError> {
    let key = scoped_key_for_session(session, DRAFT_PREVIEW_PREFS_KEY);
    let non_default: Vec<(&(i64, Option<i32>), &crate::DraftPreviewPreference)> = prefs
        .iter()
        .filter(|(_, pref)| **pref != crate::DraftPreviewPreference::Automatic)
        .collect();
    if non_default.is_empty() {
        return remove_and_flush(&key);
    }
    if non_default.len() > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many draft preview prefs"));
    }
    let count = u32::try_from(non_default.len())
        .map_err(|_| ClientError::InvalidState("draft preview prefs count overflow"))?;
    let mut out = Vec::with_capacity(9 + non_default.len() * 14);
    out.extend_from_slice(&DRAFT_PREVIEW_PREFS_MAGIC);
    out.push(DRAFT_PREVIEW_PREFS_VERSION);
    out.extend_from_slice(&count.to_le_bytes());
    for (&(chat_key, topic_id), &pref) in non_default {
        out.extend_from_slice(&chat_key.to_le_bytes());
        match topic_id {
            Some(tid) => {
                out.push(1);
                out.extend_from_slice(&tid.to_le_bytes());
            }
            None => out.push(0),
        }
        out.push(pref.to_byte());
    }
    write_and_flush(&key, &out)
}

/// Loads the persisted dark theme override (`CGPR` v1).
pub fn load_theme_override() -> Result<Option<bool>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, PREFS_KEY)? else {
        return Ok(None);
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != PREFS_MAGIC || r.u8()? != PREFS_VERSION {
        return Err(ClientError::InvalidState("invalid prefs record"));
    }
    let value = match r.u8()? {
        0 => None,
        1 => Some(false),
        2 => Some(true),
        _ => return Err(ClientError::InvalidState("invalid theme override flag")),
    };
    Ok(value)
}

/// Loads the text of the glass settings, or `None` when the user never changed them.
pub fn load_glass_tuning() -> Result<Option<String>, ClientError> {
    load_text(GLASS_KEY)
}

/// Persists the text of the glass settings and flushes durable storage.
pub fn save_glass_tuning(text: &str) -> Result<(), ClientError> {
    write_and_flush(GLASS_KEY, text.as_bytes())
}

/// Loads the text that names the look of the app, or `None` when the user never chose one.
pub fn load_appearance() -> Result<Option<String>, ClientError> {
    load_text(APPEARANCE_KEY)
}

/// Persists the text that names the look of the app and flushes durable storage.
pub fn save_appearance(text: &str) -> Result<(), ClientError> {
    write_and_flush(APPEARANCE_KEY, text.as_bytes())
}

/// Loads the persisted default quick reaction, or `None` when not saved yet.
pub fn load_default_reaction() -> Result<Option<crate::ReactionKind>, ClientError> {
    load_default_reaction_at_key(&scoped_key_for_active(DEFAULT_REACTION_KEY))
}

pub(crate) fn load_default_reaction_for_session(
    session: &SessionRecord,
) -> Result<Option<crate::ReactionKind>, ClientError> {
    load_default_reaction_at_key(&scoped_key_for_session(session, DEFAULT_REACTION_KEY))
}

fn load_default_reaction_at_key(key: &str) -> Result<Option<crate::ReactionKind>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(None);
    };
    let mut r = SliceReader::new(&bytes);
    match r.u8()? {
        0 => Ok(Some(crate::ReactionKind::Emoji(r.string()?))),
        1 => Ok(Some(crate::ReactionKind::CustomEmoji(r.i64()?))),
        _ => Err(ClientError::InvalidState("invalid default reaction tag")),
    }
}

/// Persists the account's default quick reaction and flushes durable storage.
pub fn save_default_reaction(reaction: &crate::ReactionKind) -> Result<(), ClientError> {
    save_default_reaction_at_key(&scoped_key_for_active(DEFAULT_REACTION_KEY), reaction)
}

pub(crate) fn save_default_reaction_for_session(
    session: &SessionRecord,
    reaction: &crate::ReactionKind,
) -> Result<(), ClientError> {
    save_default_reaction_at_key(
        &scoped_key_for_session(session, DEFAULT_REACTION_KEY),
        reaction,
    )
}

fn save_default_reaction_at_key(
    key: &str,
    reaction: &crate::ReactionKind,
) -> Result<(), ClientError> {
    let mut out = Vec::with_capacity(16);
    match reaction {
        crate::ReactionKind::Emoji(emoji) => {
            out.push(0);
            write_string(&mut out, emoji);
        }
        crate::ReactionKind::CustomEmoji(id) => {
            out.push(1);
            out.extend_from_slice(&id.to_le_bytes());
        }
    }
    write_and_flush(key, &out)
}

/// Removes the persisted default quick reaction on logout.
pub fn clear_default_reaction() -> Result<(), ClientError> {
    remove_and_flush(&scoped_key_for_active(DEFAULT_REACTION_KEY))
}

/// Loads the persisted default launch folder ID for the active account (`L232`).
pub fn load_default_launch_folder() -> Result<Option<i32>, ClientError> {
    load_default_launch_folder_at_key(&scoped_key_for_active(DEFAULT_LAUNCH_FOLDER_KEY))
}

pub(crate) fn load_default_launch_folder_for_session(
    session: &SessionRecord,
) -> Result<Option<i32>, ClientError> {
    load_default_launch_folder_at_key(&scoped_key_for_session(session, DEFAULT_LAUNCH_FOLDER_KEY))
}

fn load_default_launch_folder_at_key(key: &str) -> Result<Option<i32>, ClientError> {
    let Some(raw) = load_text(key)? else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<i32>()
        .map(Some)
        .map_err(|_| ClientError::InvalidState("invalid default launch folder setting"))
}

/// Persists or clears the default launch folder ID for the active account (`L232`).
pub fn save_default_launch_folder(folder_id: Option<i32>) -> Result<(), ClientError> {
    save_default_launch_folder_at_key(&scoped_key_for_active(DEFAULT_LAUNCH_FOLDER_KEY), folder_id)
}

pub(crate) fn save_default_launch_folder_for_session(
    session: &SessionRecord,
    folder_id: Option<i32>,
) -> Result<(), ClientError> {
    save_default_launch_folder_at_key(
        &scoped_key_for_session(session, DEFAULT_LAUNCH_FOLDER_KEY),
        folder_id,
    )
}

fn save_default_launch_folder_at_key(key: &str, folder_id: Option<i32>) -> Result<(), ClientError> {
    match folder_id {
        Some(id) if id >= 0 => write_and_flush(key, id.to_string().as_bytes()),
        _ => remove_and_flush(key),
    }
}

/// Loads the persisted forum topic tab layout preference (`L775`).
pub fn load_forum_topic_layout() -> Result<crate::ForumTopicLayout, ClientError> {
    Ok(load_text(FORUM_TOPIC_LAYOUT_KEY)?
        .as_deref()
        .and_then(crate::ForumTopicLayout::from_key)
        .unwrap_or_default())
}

/// Persists the forum topic tab layout preference (`L775`).
pub fn save_forum_topic_layout(layout: crate::ForumTopicLayout) -> Result<(), ClientError> {
    write_and_flush(FORUM_TOPIC_LAYOUT_KEY, layout.as_key().as_bytes())
}

fn load_text(key: &str) -> Result<Option<String>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(None);
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| ClientError::InvalidState("a saved setting is not text"))
}

/// Persists the dark theme override (`CGPR` v1) and flushes durable storage.
pub fn save_theme_override(value: Option<bool>) -> Result<(), ClientError> {
    let flag = match value {
        None => 0u8,
        Some(false) => 1u8,
        Some(true) => 2u8,
    };
    let mut out = Vec::with_capacity(6);
    out.extend_from_slice(&PREFS_MAGIC);
    out.push(PREFS_VERSION);
    out.push(flag);
    write_and_flush(PREFS_KEY, &out)
}

/// Loads persisted default posting identities per chat (`CGSA` v1).
pub fn load_send_as_defaults() -> Result<HashMap<i64, ChatId>, ClientError> {
    load_send_as_defaults_at_key(&scoped_key_for_active(SEND_AS_KEY))
}

pub(crate) fn load_send_as_defaults_for_session(
    session: &SessionRecord,
) -> Result<HashMap<i64, ChatId>, ClientError> {
    load_send_as_defaults_at_key(&scoped_key_for_session(session, SEND_AS_KEY))
}

fn load_send_as_defaults_at_key(key: &str) -> Result<HashMap<i64, ChatId>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(HashMap::new());
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != SEND_AS_MAGIC || r.u8()? != SEND_AS_VERSION {
        return Err(ClientError::InvalidState("invalid send_as defaults record"));
    }
    let count = r.u32()? as usize;
    let mut out = HashMap::with_capacity(count.min(256));
    for _ in 0..count {
        let chat_key = r.i64()?;
        let kind = r.u8()?;
        let peer_id = r.i64()?;
        let peer = match kind {
            1 => ChatId::User(peer_id),
            2 => ChatId::Group(peer_id),
            3 => ChatId::Channel(peer_id),
            _ => continue,
        };
        out.insert(chat_key, peer);
    }
    Ok(out)
}

/// Persists default posting identities per chat (`CGSA` v1) and flushes durable storage.
pub fn save_send_as_defaults(defaults: &HashMap<i64, ChatId>) -> Result<(), ClientError> {
    save_send_as_defaults_at_key(&scoped_key_for_active(SEND_AS_KEY), defaults)
}

pub(crate) fn save_send_as_defaults_for_session(
    session: &SessionRecord,
    defaults: &HashMap<i64, ChatId>,
) -> Result<(), ClientError> {
    save_send_as_defaults_at_key(&scoped_key_for_session(session, SEND_AS_KEY), defaults)
}

fn save_send_as_defaults_at_key(
    key: &str,
    defaults: &HashMap<i64, ChatId>,
) -> Result<(), ClientError> {
    let entries: Vec<(i64, u8, i64)> = defaults
        .iter()
        .filter_map(|(&chat_key, &peer)| {
            let (kind, id) = match peer {
                ChatId::User(id) => (1u8, id),
                ChatId::Group(id) => (2u8, id),
                ChatId::Channel(id) => (3u8, id),
                ChatId::Secret(_) => return None,
            };
            Some((chat_key, kind, id))
        })
        .collect();
    let mut out = Vec::with_capacity(9 + entries.len() * 17);
    out.extend_from_slice(&SEND_AS_MAGIC);
    out.push(SEND_AS_VERSION);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (chat_key, kind, id) in entries {
        out.extend_from_slice(&chat_key.to_le_bytes());
        out.push(kind);
        out.extend_from_slice(&id.to_le_bytes());
    }
    write_and_flush(key, &out)
}

/// Clears persisted default posting identities on logout.
pub fn clear_send_as_defaults() -> Result<(), ClientError> {
    remove_and_flush(&scoped_key_for_active(SEND_AS_KEY))
}

/// Loads persisted translation language and exclusion preferences (`CGTR` v1).
pub fn load_translation_prefs() -> Result<Option<crate::TranslationPreferences>, ClientError> {
    load_translation_prefs_at_key(&scoped_key_for_active(TRANSLATION_PREFS_KEY))
}

pub(crate) fn load_translation_prefs_for_session(
    session: &SessionRecord,
) -> Result<Option<crate::TranslationPreferences>, ClientError> {
    load_translation_prefs_at_key(&scoped_key_for_session(session, TRANSLATION_PREFS_KEY))
}

fn load_translation_prefs_at_key(
    key: &str,
) -> Result<Option<crate::TranslationPreferences>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(None);
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != TRANSLATION_PREFS_MAGIC || r.u8()? != TRANSLATION_PREFS_VERSION {
        return Err(ClientError::InvalidState(
            "invalid translation prefs record",
        ));
    }
    let show_translate_button = r.u8()? != 0;
    let raw_target = r.string()?;
    let target_lang =
        crate::normalize_language_code(&raw_target).unwrap_or_else(|| "en".to_owned());
    let count = usize::from(r.u8()?);
    let mut excluded_langs = Vec::with_capacity(count.min(32));
    for _ in 0..count.min(32) {
        let code = r.string()?;
        if let Some(norm) = crate::normalize_language_code(&code)
            && !excluded_langs.iter().any(|l| l == &norm)
        {
            excluded_langs.push(norm);
        }
    }
    Ok(Some(crate::TranslationPreferences {
        target_lang,
        excluded_langs,
        show_translate_button,
    }))
}

/// Persists translation language and exclusion preferences (`CGTR` v1) and flushes storage.
pub fn save_translation_prefs(prefs: &crate::TranslationPreferences) -> Result<(), ClientError> {
    save_translation_prefs_at_key(&scoped_key_for_active(TRANSLATION_PREFS_KEY), prefs)
}

pub(crate) fn save_translation_prefs_for_session(
    session: &SessionRecord,
    prefs: &crate::TranslationPreferences,
) -> Result<(), ClientError> {
    save_translation_prefs_at_key(
        &scoped_key_for_session(session, TRANSLATION_PREFS_KEY),
        prefs,
    )
}

fn save_translation_prefs_at_key(
    key: &str,
    prefs: &crate::TranslationPreferences,
) -> Result<(), ClientError> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&TRANSLATION_PREFS_MAGIC);
    out.push(TRANSLATION_PREFS_VERSION);
    out.push(u8::from(prefs.show_translate_button));
    write_string(&mut out, &prefs.target_lang);
    let count = prefs.excluded_langs.len().min(32);
    out.push(count as u8);
    for lang in prefs.excluded_langs.iter().take(count) {
        write_string(&mut out, lang);
    }
    write_and_flush(key, &out)
}

/// Flushes pending writes to durable storage.
pub fn flush_store() -> Result<(), ClientError> {
    blob_store().flush()?;
    Ok(())
}

/// Returns the canonical media cache key for a message's primary media payload.
#[must_use]
pub fn message_media_cache_key(chat: ChatId, message_id: i64) -> String {
    match chat {
        ChatId::Secret(chat_id) => format!("sec_{chat_id}_{message_id}"),
        other => cloud_media_cache_key(other.stable_key(), message_id),
    }
}

pub(crate) fn cloud_media_cache_key(chat_key: i64, message_id: i64) -> String {
    format!("cloud_{chat_key}_{message_id}")
}

pub(crate) fn cloud_thumb_cache_key(chat_key: i64, message_id: i64) -> String {
    format!("cloud_thumb_{chat_key}_{message_id}")
}

/// Loads cached media bytes for `(chat, message_id)` if already downloaded locally.
#[must_use]
pub fn load_cached_message_media(chat: ChatId, message_id: i64) -> Option<SharedBytes> {
    let key = message_media_cache_key(chat, message_id);
    load_media(&key)
        .ok()
        .flatten()
        .filter(|bytes| !bytes.is_empty())
        .map(SharedBytes::from)
}

/// Sniffs a canonical audio/video MIME type from container magic bytes with filename fallback.
#[must_use]
pub fn sniff_media_mime(bytes: &[u8], file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if let Some(media_type) = container_mime(bytes, &lower) {
        return media_type;
    }
    if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else if lower.ends_with(".mkv") {
        "video/x-matroska"
    } else if lower.ends_with(".mp3") {
        "audio/mpeg"
    } else if lower.ends_with(".m4a") || lower.ends_with(".aac") {
        "audio/mp4"
    } else if lower.ends_with(".ogg") || lower.ends_with(".oga") || lower.ends_with(".opus") {
        OGG_MIME
    } else if lower.ends_with(".flac") {
        "audio/flac"
    } else if lower.ends_with(".wav") {
        "audio/wav"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else {
        "video/mp4"
    }
}

fn container_mime(bytes: &[u8], lower: &str) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(brand, b"M4A " | b"M4B " | b"M4P ") || lower.ends_with(".m4a") {
            return Some("audio/mp4");
        }
        if brand == b"qt  " || lower.ends_with(".mov") {
            return Some("video/quicktime");
        }
        return Some("video/mp4");
    }
    if bytes.len() >= 4 && bytes[0..4] == [0x1a, 0x45, 0xdf, 0xa3] {
        return Some("video/webm");
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"OggS" {
        return Some(OGG_MIME);
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"fLaC" {
        return Some("audio/flac");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if (bytes.len() >= 3 && &bytes[0..3] == b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0)
    {
        return Some("audio/mpeg");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF89a" || &bytes[0..6] == b"GIF87a") {
        return Some("image/gif");
    }
    None
}

/// Chooses the same decoder for an inline animation and its expanded viewer.
/// An unknown signature retains the declared type so a damaged GIF stays in the image decoder.
#[must_use]
pub fn animation_mime<'a>(bytes: &[u8], declared: &'a str) -> &'a str {
    container_mime(bytes, "").unwrap_or(declared)
}

/// Telegram's MPEG-4 animations can use the video range cache. Image GIFs
/// need their complete byte stream for the image decoder.
#[must_use]
pub fn gif_supports_ranges(mime: &str, bytes: i64) -> bool {
    bytes > 0 && mime.eq_ignore_ascii_case("video/mp4")
}

/// The type of an audio file that plays as a voice note.
pub const OGG_MIME: &str = "audio/ogg";

/// The type of a video or an audio file for its player. The sender chooses the type in the
/// message, so some files have none that a player knows.
#[must_use]
pub fn playable_mime(mime_type: &str, file_name: &str) -> String {
    let given = mime_type.to_ascii_lowercase();
    if given == "image/gif" || given.starts_with("video/") || given.starts_with("audio/") {
        given
    } else {
        sniff_media_mime(&[], file_name).to_owned()
    }
}

/// Opens the files that play or load by parts. They stay in the cache folder of the application.
pub(crate) fn open_media_cache(
    retained: impl IntoIterator<Item = String>,
) -> Result<MediaCache, ClientError> {
    remove_old_stream_pieces()?;
    let folder = application_directories()
        .map_err(|error| ClientError::MediaFolder(error.to_string()))?
        .cache
        .join(MEDIA_FOLDER);
    MediaCache::open_retaining(folder, FileCacheLimit::load()?.bytes(), retained)
        .map_err(|error| ClientError::MediaFolder(error.to_string()))
}

fn remove_old_stream_pieces() -> Result<(), ClientError> {
    let store = blob_store();
    for key in store.list_keys(OLD_STREAM_NAMESPACE)? {
        store.remove(OLD_STREAM_NAMESPACE, &key)?;
    }
    Ok(())
}

/// Reads a cached media blob stored under `media_<key>` and refreshes its last-used timestamp
/// for the active account so recently viewed media is never evicted by cache retention.
pub fn load_media(key: &str) -> Result<Option<Vec<u8>>, ClientError> {
    let blob_key = media_blob_key(key);
    let data = blob_store().read(STORE_NAMESPACE, &blob_key)?;
    if data.is_some() {
        touch_media_blob_timestamp(&blob_key, cranpose_services::unix_time_ms() / 1000);
    }
    Ok(data)
}

/// Stores downloaded media bytes under `media_<key>`. The call does not wait for the disk.
pub fn save_media(key: &str, bytes: &[u8]) -> Result<(), ClientError> {
    let blob_key = media_blob_key(key);
    blob_store().write_cached(STORE_NAMESPACE, &blob_key, bytes)?;
    record_media_blob_timestamp(&blob_key, cranpose_services::unix_time_ms() / 1000);
    Ok(())
}

/// Records the last-used Unix timestamp (in seconds) for a cached media key in the active account.
pub fn record_media_timestamp(key: &str, unix_secs: u64) {
    let blob_key = media_blob_key(key);
    record_media_blob_timestamp(&blob_key, unix_secs);
}

/// Evicts cached `media_*` blobs owned by the active session that are older than `max_age_secs`
/// relative to `now_secs`, always preserving `keep` and any blob referenced by other signed-in
/// accounts. Returns the number of physically removed blobs.
pub fn prune_media_cache_older_than(
    now_secs: u64,
    max_age_secs: u64,
    keep: &HashSet<String>,
) -> Result<usize, ClientError> {
    let session = load_session().ok().flatten().unwrap_or_default();
    prune_media_cache_for_session(&session, now_secs, |_, age| age > max_age_secs, keep)
}

pub(crate) fn prune_media_cache_for_session(
    session: &SessionRecord,
    now_secs: u64,
    mut expired: impl FnMut(&str, u64) -> bool,
    keep: &HashSet<String>,
) -> Result<usize, ClientError> {
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    let mut protected = CacheReferences::load(session.account_key(), &keys)?;
    let existing_keys: HashSet<String> = keys
        .into_iter()
        .filter(|key| key.starts_with(MEDIA_KEY_PREFIX))
        .collect();

    for &other in &protected.accounts {
        for secret_chat in load_secrets_at_key(&account_blob_key(other, SECRETS_KEY))? {
            let prefix = format!("{MEDIA_KEY_PREFIX}sec_{}_", secret_chat.id().0);
            protected.blobs.extend(
                existing_keys
                    .iter()
                    .filter(|key| key.starts_with(&prefix))
                    .cloned(),
            );
        }
    }

    let active_times_key = scoped_key_for_session(session, MEDIA_TIMES_KEY);
    let mut times = read_media_times_at_key(&active_times_key)?;
    let mut pruned = 0usize;
    let mut index_changed = false;

    // On a single-account install, adopt untracked legacy media blobs at `now_secs` so they
    // can age out cleanly on future runs without ever being surprise-deleted on upgrade.
    if protected.accounts.is_empty() {
        for key in &existing_keys {
            if !times.contains_key(key) {
                times.insert(key.clone(), now_secs);
                index_changed = true;
            }
        }
    }

    let tracked_keys: Vec<String> = times.keys().cloned().collect();
    for key in tracked_keys {
        if !existing_keys.contains(&key) {
            times.remove(&key);
            index_changed = true;
            continue;
        }
        if keep.contains(&key) || protected.unsent.contains(&key) {
            continue;
        }
        let Some(&last_used) = times.get(&key) else {
            continue;
        };
        let Some(media) = key.strip_prefix(MEDIA_KEY_PREFIX) else {
            continue;
        };
        if expired(media, now_secs.saturating_sub(last_used)) {
            times.remove(&key);
            index_changed = true;
            if !protected.blobs.contains(&key) {
                store.remove(STORE_NAMESPACE, &key)?;
                pruned = pruned.saturating_add(1);
            }
        }
    }

    if index_changed {
        save_media_times_at_key(&active_times_key, &times);
    }
    if pruned > 0 {
        store.flush()?;
    }
    Ok(pruned)
}

fn active_media_times_key() -> String {
    scoped_key_for_active(MEDIA_TIMES_KEY)
}

fn touch_media_blob_timestamp(blob_key: &str, unix_secs: u64) {
    let times_key = active_media_times_key();
    let Ok(mut times) = read_media_times_at_key(&times_key) else {
        return;
    };
    if times
        .get(blob_key)
        .copied()
        .is_some_and(|prev| prev >= unix_secs)
    {
        return;
    }
    times.insert(blob_key.to_owned(), unix_secs);
    save_media_times_at_key(&times_key, &times);
}

fn record_media_blob_timestamp(blob_key: &str, unix_secs: u64) {
    let times_key = active_media_times_key();
    let Ok(mut times) = read_media_times_at_key(&times_key) else {
        return;
    };
    times.insert(blob_key.to_owned(), unix_secs);
    save_media_times_at_key(&times_key, &times);
}

fn remove_media_blob_timestamp(blob_key: &str) {
    let times_key = active_media_times_key();
    let Ok(mut times) = read_media_times_at_key(&times_key) else {
        return;
    };
    if times.remove(blob_key).is_some() {
        save_media_times_at_key(&times_key, &times);
    }
}

fn read_media_times_at_key(times_key: &str) -> Result<HashMap<String, u64>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, times_key)? else {
        return Ok(HashMap::new());
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != MEDIA_TIMES_MAGIC || r.u8()? != MEDIA_TIMES_VERSION {
        return Err(ClientError::InvalidState("unknown media index"));
    }
    let count = r.u32()? as usize;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many media timestamps"));
    }
    let mut map = HashMap::with_capacity(count.min(256));
    for _ in 0..count {
        let key = r.string()?;
        map.insert(key, r.u64()?);
    }
    Ok(map)
}

fn save_media_times_at_key(times_key: &str, times: &HashMap<String, u64>) {
    let count = times.len().min(MAX_STORED_ITEMS);
    let mut out = Vec::with_capacity(9 + count * 32);
    out.extend_from_slice(&MEDIA_TIMES_MAGIC);
    out.push(MEDIA_TIMES_VERSION);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "count is capped at MAX_STORED_ITEMS"
    )]
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for (key, &ts) in times.iter().take(count) {
        write_string(&mut out, key);
        out.extend_from_slice(&ts.to_le_bytes());
    }
    let _ = blob_store().write_cached(STORE_NAMESPACE, times_key, &out);
}

/// Removes one cached media blob stored under `media_<key>`, if present.
pub fn remove_media(key: &str) {
    let blob_key = media_blob_key(key);
    if let Err(error) = blob_store().remove(STORE_NAMESPACE, &blob_key) {
        log::warn!("failed to remove cached media blob {blob_key}: {error}");
    }
    remove_media_blob_timestamp(&blob_key);
}

// A sent file must stay available through the server ID used by playback and export.
pub(crate) fn confirm_upload(
    keys: &mut HashSet<String>,
    chat: ChatId,
    local: i64,
    server: i64,
    digest: Option<&[u8; 32]>,
) -> Option<Vec<u8>> {
    if local == server {
        return None;
    }
    let original = media_blob_key(&message_media_cache_key(chat, local));
    if digest.is_none() && !keys.contains(&original) {
        return None;
    }
    let confirmed = media_blob_key(&message_media_cache_key(chat, server));
    let store = blob_store();
    match store.read(STORE_NAMESPACE, &original) {
        Ok(Some(bytes)) => {
            if digest.is_some_and(|expected| crangram_crypto::sha256(&bytes) != *expected) {
                discard_upload(keys, chat, local);
                return None;
            }
            if let Err(error) = store.write_cached(STORE_NAMESPACE, &confirmed, &bytes) {
                log::warn!("failed to cache the confirmed upload: {error}");
                return None;
            }
            record_media_blob_timestamp(&confirmed, cranpose_services::unix_time_ms() / 1000);
            keys.insert(confirmed);
            discard_upload(keys, chat, local);
            return Some(bytes);
        }
        Ok(None) => {
            keys.remove(&original);
        }
        Err(error) => log::warn!("failed to read the local upload: {error}"),
    }
    None
}

pub(crate) fn discard_upload(keys: &mut HashSet<String>, chat: ChatId, local: i64) {
    let key = media_blob_key(&message_media_cache_key(chat, local));
    if let Err(error) = blob_store().remove(STORE_NAMESPACE, &key) {
        log::warn!("failed to discard the local upload: {error}");
        return;
    }
    remove_media_blob_timestamp(&key);
    keys.remove(&key);
}

/// Returns the set of sanitized `media_*` blob keys currently present in `blob_store`.
#[must_use]
pub fn list_media_keys() -> HashSet<String> {
    blob_store().list_keys(STORE_NAMESPACE).map_or_else(
        |_| HashSet::new(),
        |keys| {
            keys.into_iter()
                .filter(|key| key.starts_with(MEDIA_KEY_PREFIX))
                .collect()
        },
    )
}

/// Counts cached `media_*` blobs currently persisted in the store.
#[must_use]
pub fn cached_blob_count() -> usize {
    blob_store().list_keys(STORE_NAMESPACE).map_or(0, |keys| {
        keys.iter()
            .filter(|key| key.starts_with(MEDIA_KEY_PREFIX))
            .count()
    })
}

/// Removes downloaded media while preserving files referenced by pending sends.
pub fn clear_media_cache() -> Result<(), ClientError> {
    clear_media_cache_except(HashSet::new()).map(drop)
}

pub(crate) fn clear_media_cache_except(
    mut keep: HashSet<String>,
) -> Result<HashSet<String>, ClientError> {
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    keep.extend(outbox::document::pinned(&keys));
    let mut remaining = HashSet::new();
    let mut removed = false;
    for key in keys
        .into_iter()
        .filter(|key| key.starts_with(MEDIA_KEY_PREFIX))
    {
        if keep.contains(&key) {
            remaining.insert(key);
        } else {
            store.remove(STORE_NAMESPACE, &key)?;
            removed = true;
        }
    }
    if removed {
        let mut times_keys = vec![active_media_times_key()];
        if let Ok(Some(reg)) = crate::load_accounts_registry() {
            for entry in reg.accounts {
                let scoped = account_blob_key(entry.key, MEDIA_TIMES_KEY);
                if !times_keys.contains(&scoped) {
                    times_keys.push(scoped);
                }
            }
        }
        for times_key in times_keys {
            let Ok(mut times) = read_media_times_at_key(&times_key) else {
                continue;
            };
            let before = times.len();
            times.retain(|key, _| remaining.contains(key));
            if times.len() != before {
                save_media_times_at_key(&times_key, &times);
            }
        }
        store.flush()?;
    }
    Ok(remaining)
}

/// Returns the sanitized `media_*` storage key for `raw`.
#[must_use]
pub fn media_blob_key(raw: &str) -> String {
    let mut out = String::with_capacity(MEDIA_KEY_PREFIX.len() + raw.len());
    out.push_str(MEDIA_KEY_PREFIX);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

fn secret_msgs_key_for(account: Option<AccountKey>, chat_id: i32) -> String {
    account.map_or_else(
        || format!("{SECRET_MSGS_KEY_PREFIX}{chat_id}"),
        |key| format!("{SECRET_MSGS_KEY_PREFIX}{}_{chat_id}", key.storage_suffix()),
    )
}

pub(crate) fn write_and_flush(key: &str, bytes: &[u8]) -> Result<(), ClientError> {
    let store = blob_store();
    store.write(STORE_NAMESPACE, key, bytes)?;
    store.flush()?;
    Ok(())
}

pub(crate) fn remove_and_flush(key: &str) -> Result<(), ClientError> {
    let store = blob_store();
    store.remove(STORE_NAMESPACE, key)?;
    store.flush()?;
    Ok(())
}

fn save_draft_map<K>(
    key: &str,
    magic: [u8; 4],
    drafts: &HashMap<K, String>,
    sync: &HashMap<K, DraftState>,
    write_key: impl Fn(&mut Vec<u8>, &K),
) -> Result<(), ClientError> {
    if drafts.is_empty() && sync.is_empty() {
        return remove_and_flush(key);
    }
    if drafts.len() > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many drafts"));
    }
    let count = u32::try_from(drafts.len())
        .map_err(|_| ClientError::InvalidState("draft count overflow"))?;
    let mut out = Vec::with_capacity(9 + drafts.len() * 24);
    out.extend_from_slice(&magic);
    out.push(DRAFTS_VERSION);
    out.extend_from_slice(&count.to_le_bytes());
    for (target, text) in drafts {
        if text.len() > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("draft text exceeds limit"));
        }
        write_key(&mut out, target);
        write_string(&mut out, text);
    }
    draft_cache::write_sync(&mut out, sync, write_key)?;
    write_and_flush(key, &out)
}

fn load_draft_map<K: Eq + core::hash::Hash>(
    key: &str,
    magic: [u8; 4],
    read_key: impl Fn(&mut SliceReader<'_>) -> Result<K, ClientError>,
    target: impl Fn(&K) -> Option<crate::client::DraftTarget>,
) -> Result<DraftCache<K>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(DraftCache {
            texts: HashMap::new(),
            states: HashMap::new(),
        });
    };
    let mut r = SliceReader::new(&bytes);
    if r.fixed::<4>()? != magic || r.u8()? != DRAFTS_VERSION {
        return Err(ClientError::InvalidState("invalid drafts record"));
    }
    let count =
        usize::try_from(r.u32()?).map_err(|_| ClientError::InvalidState("draft count overflow"))?;
    if count > MAX_STORED_ITEMS {
        return Err(ClientError::InvalidState("too many drafts"));
    }
    let mut map = HashMap::with_capacity(count);
    for _ in 0..count {
        let target = read_key(&mut r)?;
        let text = r.string()?;
        if !text.is_empty() {
            map.insert(target, text);
        }
    }
    Ok(DraftCache {
        texts: map,
        states: draft_cache::read_sync(&mut r, read_key, target).unwrap_or_else(|error| {
            log::warn!("invalid draft metadata, preserving local text: {error}");
            HashMap::new()
        }),
    })
}

fn encode_secret_messages(items: &[StoredSecretMessage]) -> Vec<u8> {
    let count = items.len().min(MAX_STORED_ITEMS);
    let mut out = Vec::with_capacity(9 + count * 96);
    out.extend_from_slice(&SECRET_MSGS_MAGIC);
    out.push(SECRET_MSGS_VERSION);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "capped at MAX_STORED_ITEMS"
    )]
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for item in items.iter().take(count) {
        encode_stored_secret_msg(&mut out, item);
    }
    out
}

fn encode_stored_secret_msg(out: &mut Vec<u8>, item: &StoredSecretMessage) {
    let m = &item.message;
    out.extend_from_slice(&m.id.to_le_bytes());
    write_string(out, &m.sender_name);
    out.push(u8::from(m.outgoing));
    write_string(out, &m.text);
    write_entities(out, &m.entities);
    out.extend_from_slice(&m.date.to_le_bytes());
    write_string(out, &m.time_label);
    out.push(u8::from(m.edited));
    out.push(u8::from(m.pinned));
    write_opt_string(out, m.forwarded_from.as_deref());
    write_opt_i64(out, m.reply_to_id);
    write_opt_string(out, m.reply_preview.as_deref());
    out.push(match m.delivery {
        DeliveryState::Pending => 0,
        DeliveryState::Sent => 1,
        DeliveryState::Read => 2,
        DeliveryState::Failed => 3,
        DeliveryState::Unconfirmed => 4,
        DeliveryState::UploadPaused => 5,
    });
    write_reactions(out, &m.reactions);
    write_attachment(out, m.attachment.as_ref());
    out.extend_from_slice(&m.ttl_seconds.to_le_bytes());
    match m.ttl_remaining_secs {
        Some(secs) => {
            out.push(1);
            out.extend_from_slice(&secs.to_le_bytes());
        }
        None => out.push(0),
    }
    out.push(u8::from(m.is_service));
    match item.expires_at_ms {
        Some(ms) => {
            out.push(1);
            out.extend_from_slice(&ms.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn decode_secret_messages(bytes: &[u8]) -> Result<Vec<StoredSecretMessage>, ClientError> {
    let mut r = SliceReader::new(bytes);
    if r.fixed::<4>()? != SECRET_MSGS_MAGIC || r.u8()? != SECRET_MSGS_VERSION {
        return Err(ClientError::InvalidState("invalid secret messages record"));
    }
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("secret message count overflow"))?
        .min(MAX_STORED_ITEMS);
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(decode_stored_secret_msg(&mut r)?);
    }
    Ok(items)
}

fn decode_stored_secret_msg(r: &mut SliceReader<'_>) -> Result<StoredSecretMessage, ClientError> {
    let id = r.i64()?;
    let sender_name = r.string()?;
    let outgoing = r.bool_u8()?;
    let text = r.string()?;
    let entities = read_entities(r)?;
    let date = r.i32()?;
    let time_label = r.string()?;
    let edited = r.bool_u8()?;
    let pinned = r.bool_u8()?;
    let forwarded_from = r.opt_string()?;
    let reply_to_id = r.opt_i64()?;
    let reply_preview = r.opt_string()?;
    let delivery = match r.u8()? {
        0 => DeliveryState::Pending,
        1 => DeliveryState::Sent,
        2 => DeliveryState::Read,
        3 => DeliveryState::Failed,
        4 => DeliveryState::Unconfirmed,
        5 => DeliveryState::UploadPaused,
        _ => return Err(ClientError::InvalidState("invalid delivery state")),
    };
    let reactions = read_reactions(r)?;
    let attachment = read_attachment(r)?;
    let ttl_seconds = r.i32()?;
    let ttl_remaining_secs = match r.u8()? {
        0 => None,
        1 => Some(r.u32()?),
        _ => return Err(ClientError::InvalidState("invalid ttl flag")),
    };
    let is_service = r.bool_u8()?;
    let expires_at_ms = match r.u8()? {
        0 => None,
        1 => Some(r.u64()?),
        _ => return Err(ClientError::InvalidState("invalid expiry flag")),
    };
    Ok(StoredSecretMessage {
        message: ChatMessage {
            protected: true,
            comments: None,
            id,
            sender_id: None,
            sender_name,
            outgoing,
            text,
            entities,
            date,
            time_label,
            edited,
            pinned,
            forwarded_from,
            forwarded_from_chat: None,
            reply_to_id,
            reply_preview: reply_preview.map(Into::into),
            delivery,
            reactions,
            attachment,
            ttl_seconds,
            ttl_remaining_secs,
            is_service,
            views: None,
            post_author: None,
            grouped_id: None,
            fact_check: None,
        },
        expires_at_ms,
    })
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(MAX_STORED_BYTES);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "capped at MAX_STORED_BYTES"
    )]
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.extend_from_slice(&bytes[..len]);
}

fn write_opt_string(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(val) => {
            out.push(1);
            write_string(out, val);
        }
        None => out.push(0),
    }
}

fn write_opt_i64(out: &mut Vec<u8>, val: Option<i64>) {
    match val {
        Some(v) => {
            out.push(1);
            out.extend_from_slice(&v.to_le_bytes());
        }
        None => out.push(0),
    }
}

fn write_entities(out: &mut Vec<u8>, entities: &[TextSpan]) {
    let count = entities.len().min(MAX_STORED_ITEMS);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "capped at MAX_STORED_ITEMS"
    )]
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for span in entities.iter().take(count) {
        out.extend_from_slice(&(span.start as u32).to_le_bytes());
        out.extend_from_slice(&(span.end as u32).to_le_bytes());
        match &span.kind {
            TextStyleKind::Bold => out.push(0),
            TextStyleKind::Italic => out.push(1),
            TextStyleKind::Underline => out.push(2),
            TextStyleKind::Strike => out.push(3),
            TextStyleKind::Code => out.push(4),
            TextStyleKind::Pre { language } => {
                out.push(5);
                write_string(out, language);
            }
            TextStyleKind::Spoiler => out.push(6),
            TextStyleKind::Link(url) => {
                out.push(7);
                write_string(out, url);
            }
            TextStyleKind::Mention => out.push(8),
            TextStyleKind::MentionName(uid) => {
                out.push(13);
                out.extend_from_slice(&uid.to_le_bytes());
            }
            TextStyleKind::Hashtag => out.push(9),
            TextStyleKind::Blockquote => out.push(10),
            TextStyleKind::ExpandableBlockquote => out.push(11),
            TextStyleKind::Cashtag => out.push(12),
            TextStyleKind::FormattedDate { date, format } => {
                out.push(14);
                out.extend_from_slice(&date.to_le_bytes());
                out.push(format.to_mask());
            }
            TextStyleKind::CustomEmoji { document_id } => {
                out.push(15);
                out.extend_from_slice(&document_id.to_le_bytes());
            }
        }
    }
}

fn read_entities(r: &mut SliceReader<'_>) -> Result<Vec<TextSpan>, ClientError> {
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("entity count overflow"))?
        .min(MAX_STORED_ITEMS);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let start = r.u32()? as usize;
        let end = r.u32()? as usize;
        let kind = match r.u8()? {
            0 => TextStyleKind::Bold,
            1 => TextStyleKind::Italic,
            2 => TextStyleKind::Underline,
            3 => TextStyleKind::Strike,
            4 => TextStyleKind::Code,
            5 => TextStyleKind::Pre {
                language: r.string()?,
            },
            6 => TextStyleKind::Spoiler,
            7 => TextStyleKind::Link(r.string()?),
            8 => TextStyleKind::Mention,
            9 => TextStyleKind::Hashtag,
            10 => TextStyleKind::Blockquote,
            11 => TextStyleKind::ExpandableBlockquote,
            12 => TextStyleKind::Cashtag,
            13 => TextStyleKind::MentionName(r.i64()?),
            14 => TextStyleKind::FormattedDate {
                date: r.i32()?,
                format: crate::model::FormattedDateFormat::from_mask(r.u8()?),
            },
            15 => TextStyleKind::CustomEmoji {
                document_id: r.i64()?,
            },
            _ => return Err(ClientError::InvalidState("invalid text style kind")),
        };
        out.push(TextSpan { start, end, kind });
    }
    Ok(out)
}

fn write_reactions(out: &mut Vec<u8>, reactions: &[MessageReaction]) {
    // Only emoji reactions can belong to the secret chat log.
    let reactions = reactions
        .iter()
        .filter(|rx| !rx.is_paid())
        .take(MAX_STORED_ITEMS);
    let count = reactions.clone().count();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "capped at MAX_STORED_ITEMS"
    )]
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for rx in reactions {
        write_string(out, &rx.emoji);
        out.extend_from_slice(&rx.count.to_le_bytes());
        out.push(u8::from(rx.chosen));
        match rx.custom_emoji_id() {
            Some(id) => {
                out.push(1);
                out.extend_from_slice(&id.to_le_bytes());
            }
            None => out.push(0),
        }
    }
}

fn read_reactions(r: &mut SliceReader<'_>) -> Result<Vec<MessageReaction>, ClientError> {
    let count = usize::try_from(r.u32()?)
        .map_err(|_| ClientError::InvalidState("reaction count overflow"))?
        .min(MAX_STORED_ITEMS);
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let emoji = r.string()?;
        let count = r.u32()?;
        let chosen = r.bool_u8()?;
        let custom_emoji_id = if r.bool_u8()? { Some(r.i64()?) } else { None };
        out.push(MessageReaction {
            emoji,
            source: crate::ReactionSource::emoji(custom_emoji_id),
            count,
            chosen,
        });
    }
    Ok(out)
}

fn write_attachment(out: &mut Vec<u8>, attachment: Option<&MessageAttachment>) {
    match attachment {
        None => out.push(0),
        Some(MessageAttachment::Photo {
            width,
            height,
            caption,
            ..
        }) => {
            out.push(1);
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            write_string(out, caption);
        }
        Some(MessageAttachment::VoiceNote {
            duration_secs,
            waveform,
            ..
        }) => {
            out.push(2);
            out.extend_from_slice(&duration_secs.to_le_bytes());
            let wf_len = waveform.len().min(256);
            #[expect(clippy::cast_possible_truncation, reason = "capped at 256")]
            out.extend_from_slice(&(wf_len as u16).to_le_bytes());
            for &bar in waveform.iter().take(wf_len) {
                out.extend_from_slice(&bar.to_le_bytes());
            }
        }
        Some(MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            downloaded,
            ..
        }) => {
            out.push(3);
            write_string(out, file_name);
            write_string(out, mime_type);
            out.extend_from_slice(&size_bytes.to_le_bytes());
            out.push(u8::from(*downloaded));
        }
        Some(MessageAttachment::Sticker { alt, animated, .. }) => {
            out.push(4);
            write_string(out, alt);
            out.push(u8::from(*animated));
        }
        Some(MessageAttachment::GeoPoint { lat, lon }) => {
            out.push(5);
            out.extend_from_slice(&lat.to_le_bytes());
            out.extend_from_slice(&lon.to_le_bytes());
        }
        Some(MessageAttachment::EphemeralMedia(summary)) => {
            out.push(6);
            let kind_tag = match summary.kind {
                crate::EphemeralMediaKind::Photo => 0u8,
                crate::EphemeralMediaKind::VoiceNote => 1u8,
                crate::EphemeralMediaKind::Video { is_round: false } => 2u8,
                crate::EphemeralMediaKind::Video { is_round: true } => 3u8,
            };
            out.push(kind_tag);
            out.extend_from_slice(&summary.mode.to_ttl_seconds().unwrap_or(0).to_le_bytes());
            let lifecycle_tag = match summary.lifecycle {
                crate::EphemeralMediaLifecycle::Expired => 1u8,
                crate::EphemeralMediaLifecycle::Unopened
                | crate::EphemeralMediaLifecycle::Loading
                | crate::EphemeralMediaLifecycle::Active => 0u8,
            };
            out.push(lifecycle_tag);
            out.extend_from_slice(&summary.duration_secs.to_le_bytes());
            let wf_len = summary.waveform.len().min(256);
            #[expect(clippy::cast_possible_truncation, reason = "capped at 256")]
            out.extend_from_slice(&(wf_len as u16).to_le_bytes());
            for &bar in summary.waveform.iter().take(wf_len) {
                out.extend_from_slice(&bar.to_le_bytes());
            }
            write_string(out, &summary.mime_type);
            out.push(u8::from(summary.opened_by_recipient));
            write_string(out, &summary.caption);
        }
        Some(MessageAttachment::Dice { emoticon, value }) => {
            out.push(7);
            write_string(out, emoticon);
            out.extend_from_slice(&value.to_le_bytes());
        }
        Some(MessageAttachment::LivePhoto {
            width,
            height,
            duration_secs,
            mode,
            video_mime_type,
            caption,
            ..
        }) => {
            out.push(8);
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&duration_secs.to_le_bytes());
            let mode_tag = match mode {
                crate::LivePhotoMode::Still => 0u8,
                crate::LivePhotoMode::Motion => 1u8,
                crate::LivePhotoMode::Loop => 2u8,
            };
            out.push(mode_tag);
            write_string(out, video_mime_type);
            write_string(out, caption);
        }
        Some(
            MessageAttachment::Video { .. }
            | MessageAttachment::Audio { .. }
            | MessageAttachment::WebPage { .. }
            | MessageAttachment::Poll { .. }
            | MessageAttachment::Checklist { .. }
            | MessageAttachment::Contact { .. }
            | MessageAttachment::Venue { .. }
            | MessageAttachment::GeoLive { .. }
            | MessageAttachment::Restricted
            | MessageAttachment::Unsupported
            | MessageAttachment::SuggestedProfilePhoto { .. }
            | MessageAttachment::NoForwardsRequest { .. }
            | MessageAttachment::PaidAlbum(_)
            | MessageAttachment::PaidPreview { .. }
            | MessageAttachment::Giveaway { .. }
            | MessageAttachment::IllustratedInvoice { .. }
            | MessageAttachment::InfoCard { .. },
        ) => out.push(0),
    }
}

fn read_attachment(r: &mut SliceReader<'_>) -> Result<Option<MessageAttachment>, ClientError> {
    match r.u8()? {
        0 => Ok(None),
        1 => Ok(Some(MessageAttachment::Photo {
            bytes: None,
            width: r.i32()?,
            height: r.i32()?,
            caption: r.string()?,
            still: crate::PhotoStill::Preview,
            spoiler: false,
        })),
        2 => {
            let duration_secs = r.i32()?;
            let wf_len = usize::from(r.u16()?).min(256);
            let mut waveform = Vec::with_capacity(wf_len);
            for _ in 0..wf_len {
                waveform.push(f32::from_le_bytes(r.fixed::<4>()?));
            }
            Ok(Some(MessageAttachment::VoiceNote {
                duration_secs,
                waveform,
                playing: false,
                progress: 0.0,
                ogg_bytes: None,
            }))
        }
        3 => Ok(Some(MessageAttachment::Document {
            file_name: r.string()?,
            mime_type: r.string()?,
            size_bytes: r.i64()?,
            downloaded: r.bool_u8()?,
            downloading: false,
        })),
        4 => Ok(Some(MessageAttachment::Sticker {
            alt: r.string()?,
            animated: r.bool_u8()?,
            bytes: None,
        })),
        5 => Ok(Some(MessageAttachment::GeoPoint {
            lat: f64::from_le_bytes(r.fixed::<8>()?),
            lon: f64::from_le_bytes(r.fixed::<8>()?),
        })),
        6 => {
            let kind = match r.u8()? {
                0 => crate::EphemeralMediaKind::Photo,
                1 => crate::EphemeralMediaKind::VoiceNote,
                2 => crate::EphemeralMediaKind::Video { is_round: false },
                3 => crate::EphemeralMediaKind::Video { is_round: true },
                _ => return Err(ClientError::InvalidState("invalid ephemeral media kind")),
            };
            let ttl = r.i32()?;
            let mode = crate::EphemeralMediaMode::from_ttl_seconds(ttl)
                .unwrap_or(crate::EphemeralMediaMode::ViewOnce);
            let lifecycle = match r.u8()? {
                0 => crate::EphemeralMediaLifecycle::Unopened,
                1 => crate::EphemeralMediaLifecycle::Expired,
                _ => return Err(ClientError::InvalidState("invalid ephemeral lifecycle")),
            };
            let duration_secs = r.i32()?;
            let wf_len = usize::from(r.u16()?).min(256);
            let mut waveform = Vec::with_capacity(wf_len);
            for _ in 0..wf_len {
                waveform.push(f32::from_le_bytes(r.fixed::<4>()?));
            }
            let mime_type = r.string()?;
            let opened_by_recipient = r.bool_u8()?;
            let caption = r.string()?;
            Ok(Some(MessageAttachment::EphemeralMedia(
                crate::EphemeralMediaSummary {
                    kind,
                    mode,
                    lifecycle,
                    duration_secs,
                    waveform,
                    mime_type,
                    opened_by_recipient,
                    caption,
                },
            )))
        }
        7 => Ok(Some(MessageAttachment::Dice {
            emoticon: r.string()?,
            value: r.i32()?,
        })),
        8 => {
            let width = r.i32()?;
            let height = r.i32()?;
            let duration_secs = r.i32()?;
            let mode = match r.u8()? {
                0 => crate::LivePhotoMode::Still,
                2 => crate::LivePhotoMode::Loop,
                _ => crate::LivePhotoMode::Motion,
            };
            let video_mime_type = r.string()?;
            let caption = r.string()?;
            Ok(Some(MessageAttachment::LivePhoto {
                still: crate::model::LivePhotoStill::Preview,
                bytes: None,
                width,
                height,
                video_bytes: None,
                video_mime_type,
                duration_secs,
                mode,
                caption,
                downloading: false,
                spoiler: false,
            }))
        }
        _ => Err(ClientError::InvalidState("invalid attachment tag")),
    }
}

struct SliceReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn slice(&mut self, len: usize) -> Result<&'a [u8], ClientError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(ClientError::InvalidState("truncated session record"))?;
        let out = self
            .buf
            .get(self.pos..end)
            .ok_or(ClientError::InvalidState("truncated session record"))?;
        self.pos = end;
        Ok(out)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], ClientError> {
        self.slice(N)?
            .try_into()
            .map_err(|_| ClientError::InvalidState("truncated session record"))
    }

    fn u8(&mut self) -> Result<u8, ClientError> {
        Ok(self.fixed::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, ClientError> {
        Ok(u16::from_le_bytes(self.fixed::<2>()?))
    }

    fn i16(&mut self) -> Result<i16, ClientError> {
        Ok(i16::from_le_bytes(self.fixed::<2>()?))
    }

    fn i32(&mut self) -> Result<i32, ClientError> {
        Ok(i32::from_le_bytes(self.fixed::<4>()?))
    }

    fn i64(&mut self) -> Result<i64, ClientError> {
        Ok(i64::from_le_bytes(self.fixed::<8>()?))
    }

    fn u32(&mut self) -> Result<u32, ClientError> {
        Ok(u32::from_le_bytes(self.fixed::<4>()?))
    }

    fn u64(&mut self) -> Result<u64, ClientError> {
        Ok(u64::from_le_bytes(self.fixed::<8>()?))
    }

    fn bool_u8(&mut self) -> Result<bool, ClientError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ClientError::InvalidState("invalid boolean flag in record")),
        }
    }

    fn string(&mut self) -> Result<String, ClientError> {
        let len = usize::try_from(self.u32()?)
            .map_err(|_| ClientError::InvalidState("string length overflow"))?;
        if len > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("stored string exceeds limit"));
        }
        let slice = self.slice(len)?;
        core::str::from_utf8(slice)
            .map(str::to_owned)
            .map_err(|_| ClientError::InvalidState("stored string is not valid UTF-8"))
    }

    fn opt_string(&mut self) -> Result<Option<String>, ClientError> {
        if self.bool_u8()? {
            Ok(Some(self.string()?))
        } else {
            Ok(None)
        }
    }

    fn opt_i64(&mut self) -> Result<Option<i64>, ClientError> {
        if self.bool_u8()? {
            Ok(Some(self.i64()?))
        } else {
            Ok(None)
        }
    }
}
