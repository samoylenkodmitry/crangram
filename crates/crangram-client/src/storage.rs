//! Durable session, Secret Chat, and media cache persistence via `cranpose_services::blob_store`.

use core::fmt;

use crangram_mtproto::{DcId, Environment};
use crangram_secret::{SecretChat, decode_chats, encode_chats};
use cranpose_services::blob_store;
use zeroize::Zeroize;

use crate::error::ClientError;

/// Blob store namespace owning all CranGram persisted records.
pub const STORE_NAMESPACE: &str = "crangram";

/// Blob key for the primary MTProto session record.
pub const SESSION_KEY: &str = "session";

/// Blob key for encoded Secret Chat sessions (`CGSC` v1).
pub const SECRETS_KEY: &str = "secrets";

/// Key prefix for cached downloaded media blobs.
pub const MEDIA_KEY_PREFIX: &str = "media_";

/// Four-byte header magic identifying encoded [`SessionRecord`] blobs.
pub const SESSION_MAGIC: [u8; 4] = *b"CGSN";

/// Current binary format version for [`SessionRecord`].
pub const SESSION_VERSION: u8 = 1;

const AUTH_KEY_LEN: usize = 256;
const MAX_API_HASH_LEN: usize = 256;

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
}

/// Loads the persisted [`SessionRecord`], returning `Ok(None)` when absent.
pub fn load_session() -> Result<Option<SessionRecord>, ClientError> {
    let Some(mut bytes) = blob_store().read(STORE_NAMESPACE, SESSION_KEY)? else {
        return Ok(None);
    };
    let decoded = SessionRecord::decode(&bytes);
    bytes.zeroize();
    decoded.map(Some)
}

/// Persists `record` atomically in the platform blob store and zeroizes the temporary buffer.
pub fn save_session(record: &SessionRecord) -> Result<(), ClientError> {
    let mut encoded = record.encode();
    let res = blob_store().write(STORE_NAMESPACE, SESSION_KEY, &encoded);
    encoded.zeroize();
    res?;
    Ok(())
}

/// Removes the stored session record.
pub fn clear_session() -> Result<(), ClientError> {
    blob_store().remove(STORE_NAMESPACE, SESSION_KEY)?;
    Ok(())
}

/// Loads persisted Secret Chats (`CGSC` v1), returning an empty list when absent.
pub fn load_secrets() -> Result<Vec<SecretChat>, ClientError> {
    let Some(mut bytes) = blob_store().read(STORE_NAMESPACE, SECRETS_KEY)? else {
        return Ok(Vec::new());
    };
    let decoded = decode_chats(&bytes);
    bytes.zeroize();
    Ok(decoded?)
}

/// Persists all Secret Chats atomically and zeroizes the temporary serialized buffer.
pub fn save_secrets(chats: &[SecretChat]) -> Result<(), ClientError> {
    let mut encoded = encode_chats(chats);
    let res = blob_store().write(STORE_NAMESPACE, SECRETS_KEY, &encoded);
    encoded.zeroize();
    res?;
    Ok(())
}

/// Removes all persisted Secret Chat sessions.
pub fn clear_secrets() -> Result<(), ClientError> {
    blob_store().remove(STORE_NAMESPACE, SECRETS_KEY)?;
    Ok(())
}

/// Reads a cached media blob stored under `media_<key>`.
pub fn load_media(key: &str) -> Result<Option<Vec<u8>>, ClientError> {
    let blob_key = media_blob_key(key);
    Ok(blob_store().read(STORE_NAMESPACE, &blob_key)?)
}

/// Stores downloaded media bytes under `media_<key>`.
pub fn save_media(key: &str, bytes: &[u8]) -> Result<(), ClientError> {
    let blob_key = media_blob_key(key);
    blob_store().write(STORE_NAMESPACE, &blob_key, bytes)?;
    Ok(())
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

/// Removes every cached `media_*` blob without touching session or Secret Chat records.
pub fn clear_media_cache() -> Result<(), ClientError> {
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    for key in keys {
        if key.starts_with(MEDIA_KEY_PREFIX) {
            store.remove(STORE_NAMESPACE, &key)?;
        }
    }
    Ok(())
}

fn media_blob_key(raw: &str) -> String {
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
}
