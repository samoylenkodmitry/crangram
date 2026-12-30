//! Persist only ordinary documents whose complete send options we can reproduce.

use crangram_tl::{
    TlSerialize,
    api::enums::{DocumentAttribute, InputFile, InputMedia},
};

use super::{DraftTarget, SendMedia, TelegramClient};
use crate::{
    AttachmentKind, ChatMessage, MessageAttachment,
    client::transfers,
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
    if media.ttl_seconds.is_some()
        || media.spoiler
        || media.thumb.is_some()
        || media.video_cover.is_some()
        || media.video_timestamp.is_some()
        || media.stickers.is_some()
        || media.nosound_video
        || !matches!(
            media.attributes.as_slice(),
            [DocumentAttribute::Filename(_)]
        )
        || request.send_as.is_some()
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
    document::save(
        session,
        target,
        row,
        &Document {
            file_id,
            kind,
            silent: request.silent,
            digest,
        },
    )
}

pub(super) fn rebuild(
    c: &TelegramClient,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
) -> Result<SendMedia, String> {
    let Some(MessageAttachment::Document {
        file_name,
        mime_type,
        size_bytes,
        ..
    }) = &row.attachment
    else {
        return Err("The pending document is unavailable.".into());
    };
    let key = storage::message_media_cache_key(target.chat, row.id);
    let bytes = storage::load_media(&key)
        .ok()
        .flatten()
        .ok_or("The original file is unavailable. Attach it again.")?;
    if i64::try_from(bytes.len()).ok() != Some(*size_bytes)
        || crangram_crypto::sha256(&bytes) != file.digest
    {
        return Err("The original file has changed. Attach it again.".into());
    }
    let media = transfers::plain_document_media(
        cloud_file(file.file_id, file_name.clone(), &bytes),
        file.kind,
        file_name.clone(),
        mime_type.clone(),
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
