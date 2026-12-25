//! Versioned binary persistence codec (`CGSC` v1) for Secret Chat sessions.

use crangram_crypto::{AuthKey, secret_key_fingerprint};
use zeroize::{Zeroize, Zeroizing};

use crate::{
    chat::{ChatRecord, SecretChat, SecretChatId, SecretChatRole, SecretChatState},
    error::SecretError,
    rekey::RekeyState,
};

/// Four-byte header magic identifying encoded Secret Chat snapshots.
pub const STORE_MAGIC: [u8; 4] = *b"CGSC";

/// Current binary format version for [`encode_chats`] and [`decode_chats`].
pub const STORE_VERSION: u8 = 1;

const KEY_LEN: usize = 256;
const MAX_VAR_BYTES_LEN: usize = 4096;
const MIN_CHAT_RECORD_BYTES: usize = 4 + 8 + 8 + 1 + 1 + (4 * 7) + 1 + 4 + 4 + 1 + 1 + 1 + 1 + 1;

/// Encodes a slice of Secret Chats into the versioned `CGSC` binary format.
///
/// The returned buffer contains sensitive session keys and must be stored in
/// encrypted or app-private durable storage (for example `cranpose_services::blob_store`).
#[must_use]
pub fn encode_chats(chats: &[SecretChat]) -> Vec<u8> {
    let mut out = Vec::with_capacity(9 + chats.len() * 640);
    out.extend_from_slice(&STORE_MAGIC);
    out.push(STORE_VERSION);
    let count = u32::try_from(chats.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&count.to_le_bytes());
    for chat in &chats[..count as usize] {
        encode_one(&mut out, chat);
    }
    out
}

/// Decodes Secret Chats from a versioned `CGSC` binary buffer produced by [`encode_chats`].
pub fn decode_chats(bytes: &[u8]) -> Result<Vec<SecretChat>, SecretError> {
    let mut reader = Reader::new(bytes);
    let magic = reader.read_fixed::<4>()?;
    if magic != STORE_MAGIC {
        return Err(SecretError::SerializationError("invalid store magic"));
    }
    let version = reader.read_u8()?;
    if version != STORE_VERSION {
        return Err(SecretError::SerializationError("unsupported store version"));
    }
    let count = reader.read_u32()? as usize;
    if count > reader.remaining() / MIN_CHAT_RECORD_BYTES {
        return Err(SecretError::SerializationError("truncated chat list"));
    }
    let mut chats = Vec::with_capacity(count);
    for _ in 0..count {
        chats.push(decode_one(&mut reader)?);
    }
    if reader.remaining() != 0 {
        return Err(SecretError::SerializationError("trailing bytes in store"));
    }
    Ok(chats)
}

fn encode_one(out: &mut Vec<u8>, chat: &SecretChat) {
    let r = chat.as_record_fields();
    out.extend_from_slice(&r.id.0.to_le_bytes());
    out.extend_from_slice(&r.access_hash.to_le_bytes());
    out.extend_from_slice(&r.peer_user_id.to_le_bytes());
    out.push(match r.role {
        SecretChatRole::Originator => 0,
        SecretChatRole::Participant => 1,
    });
    out.push(match r.state {
        SecretChatState::WaitingDhConfig => 0,
        SecretChatState::Requested => 1,
        SecretChatState::WaitingAccept => 2,
        SecretChatState::Active => 3,
        SecretChatState::Discarded => 4,
    });
    out.extend_from_slice(&r.layer.to_le_bytes());
    out.extend_from_slice(&r.peer_layer.to_le_bytes());
    out.extend_from_slice(&r.in_count.to_le_bytes());
    out.extend_from_slice(&r.out_count.to_le_bytes());
    out.extend_from_slice(&r.ttl_seconds.to_le_bytes());
    out.extend_from_slice(&r.messages_since_rekey.to_le_bytes());
    out.extend_from_slice(&r.key_created_at.to_le_bytes());
    out.push(u8::from(r.awaiting_local_commit));
    out.extend_from_slice(&r.dh_g.to_le_bytes());
    write_bytes(out, r.dh_p);
    write_opt_bytes(out, r.g_a);
    write_opt_fixed(out, r.private_a);
    write_opt_fixed(out, r.auth_key.map(AuthKey::as_bytes));
    write_opt_fixed(out, r.previous_key.map(AuthKey::as_bytes));
    match r.rekey {
        RekeyState::Idle => out.push(0),
        RekeyState::Requested {
            exchange_id,
            private_a,
            g_a,
        } => {
            out.push(1);
            out.extend_from_slice(&exchange_id.to_le_bytes());
            out.extend_from_slice(private_a);
            write_bytes(out, g_a);
        }
        RekeyState::Accepted {
            exchange_id,
            new_key,
            fingerprint,
        } => {
            out.push(2);
            out.extend_from_slice(&exchange_id.to_le_bytes());
            out.extend_from_slice(new_key.as_bytes());
            out.extend_from_slice(&fingerprint.to_le_bytes());
        }
    }
}

fn decode_one(reader: &mut Reader<'_>) -> Result<SecretChat, SecretError> {
    let id = SecretChatId(reader.read_i32()?);
    let access_hash = reader.read_i64()?;
    let peer_user_id = reader.read_i64()?;
    let role = match reader.read_u8()? {
        0 => SecretChatRole::Originator,
        1 => SecretChatRole::Participant,
        _ => return Err(SecretError::SerializationError("invalid chat role")),
    };
    let state = match reader.read_u8()? {
        0 => SecretChatState::WaitingDhConfig,
        1 => SecretChatState::Requested,
        2 => SecretChatState::WaitingAccept,
        3 => SecretChatState::Active,
        4 => SecretChatState::Discarded,
        _ => return Err(SecretError::SerializationError("invalid chat state")),
    };
    let layer = reader.read_i32()?;
    let peer_layer = reader.read_i32()?;
    let in_count = reader.read_i32()?;
    let out_count = reader.read_i32()?;
    let ttl_seconds = reader.read_i32()?;
    if in_count < 0 || out_count < 0 || ttl_seconds < 0 {
        return Err(SecretError::SerializationError("negative counter or TTL"));
    }
    let messages_since_rekey = reader.read_u32()?;
    let key_created_at = reader.read_i32()?;
    let awaiting_local_commit = match reader.read_u8()? {
        0 => false,
        1 => true,
        _ => return Err(SecretError::SerializationError("invalid boolean byte")),
    };
    let dh_g = reader.read_u32()?;
    let dh_p = reader.read_var_bytes()?;
    let g_a = reader.read_opt_var_bytes()?;
    let private_a = reader.read_opt_key()?;
    let auth_key = reader.read_opt_key()?.map(|raw| AuthKey::from_bytes(*raw));
    let previous_key = reader.read_opt_key()?.map(|raw| AuthKey::from_bytes(*raw));
    let rekey = decode_rekey(reader)?;

    if awaiting_local_commit && !matches!(rekey, RekeyState::Accepted { .. }) {
        return Err(SecretError::SerializationError(
            "pending commit missing accepted rekey state",
        ));
    }

    if matches!(state, SecretChatState::Active) && auth_key.is_none() {
        return Err(SecretError::SerializationError(
            "active chat missing auth key",
        ));
    }
    if matches!(state, SecretChatState::Discarded) && (auth_key.is_some() || previous_key.is_some())
    {
        return Err(SecretError::SerializationError(
            "discarded chat contains key",
        ));
    }

    Ok(SecretChat::from_record(ChatRecord {
        id,
        access_hash,
        peer_user_id,
        role,
        state,
        layer,
        peer_layer,
        in_count,
        out_count,
        ttl_seconds,
        messages_since_rekey,
        key_created_at,
        awaiting_local_commit,
        dh_g,
        dh_p,
        g_a,
        private_a,
        auth_key,
        previous_key,
        rekey,
    }))
}

fn decode_rekey(reader: &mut Reader<'_>) -> Result<RekeyState, SecretError> {
    match reader.read_u8()? {
        0 => Ok(RekeyState::Idle),
        1 => {
            let exchange_id = reader.read_i64()?;
            let private_a = reader.read_fixed::<KEY_LEN>()?;
            let g_a = reader.read_var_bytes()?;
            Ok(RekeyState::Requested {
                exchange_id,
                private_a,
                g_a,
            })
        }
        2 => {
            let exchange_id = reader.read_i64()?;
            let mut raw = reader.read_fixed::<KEY_LEN>()?;
            let stored_fp = reader.read_i64()?;
            let actual_fp = secret_key_fingerprint(&raw);
            if actual_fp != stored_fp {
                raw.zeroize();
                return Err(SecretError::KeyFingerprintMismatch);
            }
            let new_key = AuthKey::from_bytes(raw);
            raw.zeroize();
            Ok(RekeyState::Accepted {
                exchange_id,
                new_key,
                fingerprint: actual_fp,
            })
        }
        _ => Err(SecretError::SerializationError("invalid rekey state")),
    }
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

fn write_opt_bytes(out: &mut Vec<u8>, opt: Option<&[u8]>) {
    match opt {
        Some(bytes) => {
            out.push(1);
            write_bytes(out, bytes);
        }
        None => out.push(0),
    }
}

fn write_opt_fixed(out: &mut Vec<u8>, opt: Option<&[u8; KEY_LEN]>) {
    match opt {
        Some(bytes) => {
            out.push(1);
            out.extend_from_slice(bytes);
        }
        None => out.push(0),
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    const fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], SecretError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(SecretError::SerializationError("unexpected EOF"))?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or(SecretError::SerializationError("unexpected EOF"))?;
        self.pos = end;
        Ok(slice)
    }

    fn read_fixed<const N: usize>(&mut self) -> Result<[u8; N], SecretError> {
        self.read_slice(N)?
            .try_into()
            .map_err(|_| SecretError::SerializationError("unexpected EOF"))
    }

    fn read_u8(&mut self) -> Result<u8, SecretError> {
        Ok(self.read_fixed::<1>()?[0])
    }

    fn read_i32(&mut self) -> Result<i32, SecretError> {
        Ok(i32::from_le_bytes(self.read_fixed::<4>()?))
    }

    fn read_u32(&mut self) -> Result<u32, SecretError> {
        Ok(u32::from_le_bytes(self.read_fixed::<4>()?))
    }

    fn read_i64(&mut self) -> Result<i64, SecretError> {
        Ok(i64::from_le_bytes(self.read_fixed::<8>()?))
    }

    fn read_var_bytes(&mut self) -> Result<Vec<u8>, SecretError> {
        let len = self.read_u32()? as usize;
        if len > MAX_VAR_BYTES_LEN {
            return Err(SecretError::SerializationError("byte field exceeds limit"));
        }
        Ok(self.read_slice(len)?.to_vec())
    }

    fn read_opt_var_bytes(&mut self) -> Result<Option<Vec<u8>>, SecretError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.read_var_bytes()?)),
            _ => Err(SecretError::SerializationError("invalid option tag")),
        }
    }

    fn read_opt_key(&mut self) -> Result<Option<Zeroizing<[u8; KEY_LEN]>>, SecretError> {
        match self.read_u8()? {
            0 => Ok(None),
            1 => Ok(Some(Zeroizing::new(self.read_fixed::<KEY_LEN>()?))),
            _ => Err(SecretError::SerializationError("invalid option tag")),
        }
    }
}
