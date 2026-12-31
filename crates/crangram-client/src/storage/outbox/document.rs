//! A small account-scoped record pins the already cached file across restarts.
//! Startup and cache maintenance never have to read the file itself.

use std::collections::HashSet;

use super::{
    AccountKey, ChatId, ClientError, Content, DraftTarget, MAX_STORED_BYTES, RichText,
    SessionRecord, SliceReader, header, prefix, remove_and_flush, write_and_flush, write_string,
};
use crate::{
    AttachmentKind, ChatMessage, MessageAttachment,
    storage::{media_blob_key, message_media_cache_key},
};

pub(super) const MARKER: &str = "document_";

pub(crate) struct Document {
    pub(crate) file_id: i64,
    pub(crate) kind: AttachmentKind,
    pub(crate) silent: bool,
    pub(crate) digest: [u8; 32],
}

pub(super) fn key(account: AccountKey, chat: ChatId, id: i64) -> String {
    let blob = media_blob_key(&message_media_cache_key(chat, id));
    format!("{}{MARKER}{blob}", prefix(account))
}

// The download cache is shared. Include owners other than the active account.
pub(in crate::storage) fn pinned<'a>(
    keys: impl IntoIterator<Item = &'a String>,
) -> HashSet<String> {
    keys.into_iter()
        .filter_map(|name| name.strip_prefix(super::PREFIX)?.split_once(MARKER))
        .filter(|(_, blob)| blob.starts_with(crate::storage::MEDIA_KEY_PREFIX))
        .map(|(_, blob)| blob.to_owned())
        .collect()
}

pub(crate) fn save(
    session: &SessionRecord,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
) -> Result<bool, ClientError> {
    let (
        Some(account),
        Some(MessageAttachment::Document {
            file_name,
            mime_type,
            size_bytes,
            ..
        }),
    ) = (session.account_key(), row.attachment.as_ref())
    else {
        return Ok(false);
    };
    let mut bytes = header(target, row)?;
    bytes.push(u8::from(file.silent));
    bytes.extend_from_slice(&file.file_id.to_le_bytes());
    bytes.push(u8::from(file.kind == AttachmentKind::File));
    bytes.extend_from_slice(&file.digest);
    bytes.extend_from_slice(&size_bytes.to_le_bytes());
    for field in [file_name, mime_type, &row.text] {
        if bytes.len().saturating_add(field.len()).saturating_add(4) > MAX_STORED_BYTES {
            return Err(ClientError::InvalidState("pending document exceeds limit"));
        }
        write_string(&mut bytes, field);
    }
    write_and_flush(&key(account, target.chat, row.id), &bytes)?;
    Ok(true)
}

pub(super) fn decode(input: &mut SliceReader<'_>) -> Result<(RichText, Content), ClientError> {
    let silent = input.bool_u8()?;
    let file_id = input.i64()?;
    let kind = if input.bool_u8()? {
        AttachmentKind::File
    } else {
        AttachmentKind::Media
    };
    let digest = input.fixed()?;
    let size_bytes = input.i64()?;
    let file_name = input.string()?;
    let mime_type = input.string()?;
    let text = input.string()?;
    if size_bytes <= 0 || input.remaining() != 0 {
        return Err(ClientError::InvalidState("invalid pending document"));
    }
    let attachment = MessageAttachment::Document {
        file_name,
        mime_type,
        size_bytes,
        downloaded: true,
        downloading: false,
    };
    Ok((
        RichText {
            text,
            entities: Vec::new(),
        },
        Content::Document(
            Document {
                file_id,
                kind,
                silent,
                digest,
            },
            attachment,
        ),
    ))
}

pub(crate) fn remove(session: &SessionRecord, chat: ChatId, id: i64) -> Result<(), ClientError> {
    if let Some(account) = session.account_key() {
        remove_and_flush(&key(account, chat, id))?;
    }
    Ok(())
}
