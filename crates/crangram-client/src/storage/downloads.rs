//! The queue stores message identity and display metadata. Telegram supplies the current
//! file reference on demand. A save destination belongs to a single process.

use std::{collections::HashSet, sync::Arc};

use super::{
    ChatId, ClientError, MAX_STORED_ITEMS, STORE_NAMESPACE, SessionRecord, SliceReader,
    account_key, blob_store, remove_and_flush, write_and_flush, write_string,
};

const PREFIX: &str = "downloads_v1";

pub(crate) struct Entry {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) document_id: i64,
    pub(crate) size: u64,
    pub(crate) name: Arc<str>,
}

pub(crate) fn save(
    session: &SessionRecord,
    queue: impl Iterator<Item = Entry>,
) -> Result<(), ClientError> {
    let Some(key) = account_key(session, PREFIX) else {
        return Ok(());
    };
    let mut bytes = Vec::new();
    for (index, entry) in queue.enumerate() {
        if index >= MAX_STORED_ITEMS {
            return Err(ClientError::InvalidState("too many downloads"));
        }
        let (kind, peer) = match entry.chat {
            ChatId::User(id) => (1, id),
            ChatId::Group(id) => (2, id),
            ChatId::Channel(id) => (3, id),
            ChatId::Secret(_) => continue,
        };
        bytes.push(kind);
        bytes.extend_from_slice(&peer.to_le_bytes());
        bytes.extend_from_slice(&entry.message_id.to_le_bytes());
        bytes.extend_from_slice(&entry.document_id.to_le_bytes());
        bytes.extend_from_slice(&entry.size.to_le_bytes());
        write_string(&mut bytes, &entry.name);
    }
    if bytes.is_empty() {
        remove_and_flush(&key)
    } else {
        write_and_flush(&key, &bytes)
    }
}

pub(crate) fn load(session: &SessionRecord) -> Result<Vec<Entry>, ClientError> {
    let Some(key) = account_key(session, PREFIX) else {
        return Ok(Vec::new());
    };
    load_at_key(&key)
}

pub(crate) fn load_for_account(account: crate::AccountKey) -> Result<Vec<Entry>, ClientError> {
    load_at_key(&super::account_blob_key(account, PREFIX))
}

fn load_at_key(key: &str) -> Result<Vec<Entry>, ClientError> {
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, key)? else {
        return Ok(Vec::new());
    };
    let mut reader = SliceReader::new(&bytes);
    let mut seen = HashSet::new();
    let mut queue = Vec::new();
    while reader.remaining() > 0 {
        let kind = reader.u8()?;
        let peer = reader.i64()?;
        let chat = match kind {
            1 => ChatId::User(peer),
            2 => ChatId::Group(peer),
            3 => ChatId::Channel(peer),
            _ => return Err(ClientError::InvalidState("invalid download peer")),
        };
        let message_id = reader.i64()?;
        let document_id = reader.i64()?;
        let size = reader.u64()?;
        if peer <= 0
            || peer >= ChatId::CHANNEL_OFFSET
            || !(1..=i64::from(i32::MAX)).contains(&message_id)
            || size == 0
            || size > i64::MAX as u64
            || queue.len() >= MAX_STORED_ITEMS
            || !seen.insert((chat, message_id))
        {
            return Err(ClientError::InvalidState("invalid download"));
        }
        queue.push(Entry {
            chat,
            message_id,
            document_id,
            size,
            name: reader.string()?.into(),
        });
    }
    Ok(queue)
}
