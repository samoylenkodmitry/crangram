//! User-authored edits kept separately from both the chat draft and new sends.
use std::{collections::HashMap, sync::Arc};

use super::{
    ChatId, ClientError, LinkPreview, MAX_STORED_BYTES, MAX_STORED_ITEMS, STORE_NAMESPACE,
    SessionRecord, SliceReader, blob_store, peer, prefix, read_preview, remove_and_flush,
    write_and_flush, write_peer, write_preview, write_string,
};

pub(crate) struct Edit {
    pub(crate) date: i32,
    pub(crate) original: [u8; 32],
    pub(crate) submitted: [u8; 32],
    pub(crate) text: Arc<str>,
    pub(crate) preview: LinkPreview,
}

pub(crate) type Edits = HashMap<(ChatId, i64), Edit>;

/// A new attachment or layout can conflict even when the text is identical.
pub(crate) fn original(
    row: &crate::ChatMessage,
    media: Option<crate::client::MediaObjectId>,
) -> [u8; 32] {
    use crate::client::MediaObjectId;
    let body = super::fingerprint(&row.text, &row.entities);
    if row.attachment.is_none() {
        return body;
    }
    let mut bytes = body.to_vec();
    match (&row.attachment, media) {
        (Some(crate::MessageAttachment::WebPage { url, layout, .. }), _) => {
            write_preview(
                &mut bytes,
                &LinkPreview::Selected {
                    url: url.clone(),
                    layout: *layout,
                },
            );
        }
        (_, Some(MediaObjectId::Photo(id))) => {
            bytes.extend_from_slice(b"photo");
            bytes.extend_from_slice(&id.to_le_bytes());
        }
        (_, Some(MediaObjectId::Document(id))) => {
            bytes.extend_from_slice(b"document");
            bytes.extend_from_slice(&id.to_le_bytes());
        }
        _ => return body,
    }
    crangram_crypto::sha256(&bytes)
}

fn key(session: &SessionRecord) -> Option<String> {
    session
        .account_key()
        .map(|account| format!("{}edits", prefix(account)))
}

fn invalid() -> ClientError {
    ClientError::InvalidState("invalid interrupted edit record")
}

pub(crate) fn load(session: &SessionRecord) -> Result<Edits, ClientError> {
    let mut edits = Edits::new();
    let Some(name) = key(session) else {
        return Ok(edits);
    };
    let Some(bytes) = blob_store().read(STORE_NAMESPACE, &name)? else {
        return Ok(edits);
    };
    if bytes.len() > MAX_STORED_BYTES {
        return Err(invalid());
    }
    let mut input = SliceReader::new(&bytes);
    while input.remaining() > 0 {
        let chat = peer(&mut input)?;
        let id = i64::from(input.i32()?);
        if id <= 0 || edits.len() >= MAX_STORED_ITEMS {
            return Err(invalid());
        }
        let edit = Edit {
            date: input.i32()?,
            original: input.fixed()?,
            submitted: input.fixed()?,
            text: input.string()?.into(),
            preview: {
                let tag = input.u8()?;
                read_preview(&mut input, tag)?
            },
        };
        if edit.text.trim().is_empty() || edits.insert((chat, id), edit).is_some() {
            return Err(invalid());
        }
    }
    Ok(edits)
}

pub(crate) fn save(session: &SessionRecord, edits: &Edits) -> Result<(), ClientError> {
    let Some(name) = key(session) else {
        return Ok(());
    };
    if edits.is_empty() {
        return remove_and_flush(&name);
    }
    if edits.len() > MAX_STORED_ITEMS {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    for (&(chat, id), edit) in edits {
        write_peer(&mut bytes, chat)?;
        bytes.extend_from_slice(&i32::try_from(id).map_err(|_| invalid())?.to_le_bytes());
        bytes.extend_from_slice(&edit.date.to_le_bytes());
        bytes.extend_from_slice(&edit.original);
        bytes.extend_from_slice(&edit.submitted);
        write_string(&mut bytes, &edit.text);
        write_preview(&mut bytes, &edit.preview);
        if bytes.len() > MAX_STORED_BYTES {
            return Err(invalid());
        }
    }
    write_and_flush(&name, &bytes)
}
