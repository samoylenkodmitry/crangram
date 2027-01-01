//! Keep an upload only when the original request can be rebuilt exactly.

use crangram_tl::{
    TlSerialize,
    api::enums::{InputFile, InputMedia},
};

use super::{DraftTarget, SendMedia, TelegramClient};
use crate::{
    AttachmentKind, ChatMessage, MessageAttachment,
    client::{downloads, transfers},
    media::cloud_file,
    storage::{
        self,
        outbox::document::{self, Document},
    },
};

pub(super) fn save(
    session: &storage::SessionRecord,
    target: DraftTarget,
    rows: &[ChatMessage],
    request: &SendMedia,
    digest: [u8; 32],
) -> Result<bool, crate::ClientError> {
    let InputMedia::UploadedDocument(media) = &request.media else {
        return Ok(false);
    };
    if request.send_as.is_some()
        || request.noforwards
        || request.invert_media
        || request.effect.is_some()
    {
        return Ok(false);
    }
    let Some(row) = rows
        .iter()
        .find(|row| row.id == request.random_id && row.outgoing)
    else {
        return Ok(false);
    };
    if row.protected
        || row.ttl_seconds > 0
        || request.reply_to.as_ref().map(TlSerialize::to_bytes)
            != target
                .reply_header(row.reply_to_id)
                .as_ref()
                .map(TlSerialize::to_bytes)
    {
        return Ok(false);
    }
    let file_id = match &media.file {
        InputFile::InputFile(file) => file.id,
        InputFile::Big(file) => file.id,
        _ => return Ok(false),
    };
    let kind = if media.force_file {
        AttachmentKind::File
    } else {
        AttachmentKind::Media
    };
    let Some((name, mime, _)) = row
        .attachment
        .as_ref()
        .and_then(MessageAttachment::local_upload)
    else {
        return Ok(false);
    };
    if transfers::plain_document_media(media.file.clone(), kind, name.to_owned(), mime.to_owned())
        != request.media
    {
        return Ok(false);
    }
    document::save(
        session,
        target,
        row,
        &Document {
            stage: document::Stage::Submitted,
            file_id,
            kind,
            silent: request.silent,
            digest,
        },
    )
}

pub(in crate::client) enum DocumentProblem {
    Missing,
    Changed,
    Unreadable,
}

impl DocumentProblem {
    pub(in crate::client) fn report(self, c: &mut TelegramClient, chat: crate::ChatId, id: i64) {
        let mut paused = false;
        // A temporary storage error should leave Retry available.
        if !matches!(self, Self::Unreadable)
            && let Some(row) = c
                .messages
                .get_mut(&chat.stable_key())
                .and_then(|rows| rows.iter_mut().find(|row| row.id == id && row.outgoing))
            && let Some(downloaded) = row
                .attachment
                .as_mut()
                .and_then(MessageAttachment::local_upload_downloaded_mut)
        {
            paused = row.delivery == crate::DeliveryState::UploadPaused;
            *downloaded = false;
            // Keep the receipt record, but never restore a rejected cache entry as available.
            storage::discard_upload(&mut c.cached_media_keys, chat, id);
        }
        c.status_banner = Some(
            match self {
                Self::Missing if paused => "The original file is unavailable. Attach it again.",
                Self::Changed if paused => "The original file has changed. Attach it again.",
                Self::Missing => "The original file is unavailable. Telegram may still deliver it.",
                Self::Changed => "The original file has changed. Telegram may still deliver it.",
                Self::Unreadable => "CranGram could not read the file. Try again.",
            }
            .into(),
        );
        c.mark_dirty_slices(crate::DirtySlices::BANNER.union(crate::DirtySlices::MESSAGES));
    }
}

// Read once at the point of use. Export and retry must consume the same bytes they checked.
pub(in crate::client) fn pending_document(
    c: &TelegramClient,
    chat: crate::ChatId,
    id: i64,
) -> Result<Option<Vec<u8>>, DocumentProblem> {
    let Some(pending) = c
        .pending_random_ids
        .get(&id)
        .filter(|pending| pending.chat == chat)
    else {
        return Ok(None);
    };
    let Some((_, _, size_bytes)) = downloads::media_message(c, chat, id)
        .and_then(|row| row.attachment.as_ref())
        .and_then(MessageAttachment::local_upload)
    else {
        return Ok(None);
    };
    let digest = pending.upload_digest().ok_or(DocumentProblem::Missing)?;
    let key = storage::message_media_cache_key(chat, id);
    let bytes = storage::load_media(&key)
        .map_err(|_| DocumentProblem::Unreadable)?
        .ok_or(DocumentProblem::Missing)?;
    if usize::try_from(size_bytes).ok() != Some(bytes.len())
        || crangram_crypto::sha256(&bytes) != *digest
    {
        return Err(DocumentProblem::Changed);
    }
    Ok(Some(bytes))
}

pub(super) fn rebuild(
    c: &TelegramClient,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
    bytes: &[u8],
) -> Result<SendMedia, String> {
    let Some((file_name, mime_type, _)) = row
        .attachment
        .as_ref()
        .and_then(MessageAttachment::local_upload)
    else {
        return Err("The pending document is unavailable.".into());
    };
    let media = transfers::plain_document_media(
        cloud_file(file.file_id, file_name.to_owned(), bytes),
        file.kind,
        file_name.to_owned(),
        mime_type.to_owned(),
    );
    let mut request = transfers::upload_request(
        c,
        target.chat,
        media,
        &row.text,
        row.id,
        target.reply_header(row.reply_to_id),
    )
    .ok_or("Open this chat again to refresh its details.")?;
    if request.send_as.is_some() {
        return Err("Select the original sender to retry this document.".into());
    }
    request.silent = file.silent;
    Ok(request)
}
