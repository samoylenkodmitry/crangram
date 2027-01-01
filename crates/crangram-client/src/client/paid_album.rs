//! Resolve files against the current protected post, including a post in a discussion.
use super::{TelegramClient, downloads};
use crate::{
    MediaStream, MessageAttachment, PaidFile, PaidItem, PaidPhoto, PaidPhotoState, SharedBytes,
    media::{CacheLookup, DownloadTarget, PartsFor},
};

fn protected_files(message: &crate::ChatMessage) -> Option<&crate::PaidAlbum> {
    if !message.protected {
        return None;
    }
    match message.attachment.as_ref()? {
        MessageAttachment::PaidAlbum(album)
        | MessageAttachment::IllustratedInvoice {
            delivery: Some(crate::InvoiceDelivery::Received(album)),
            ..
        } => Some(album),
        _ => None,
    }
}

fn target(c: &TelegramClient, key: PaidItem) -> Option<(&DownloadTarget, &crate::PaidAlbumItem)> {
    let row = downloads::cloud_message(c, key.chat, key.message_id)?;
    let album = protected_files(row)?;
    Some((album.target(key)?, album.pages().get(key.index)?))
}

pub(super) fn video_key(
    c: &TelegramClient,
    chat: crate::ChatId,
    message_id: i64,
    doc_id: i64,
) -> Option<PaidItem> {
    let row = downloads::cloud_message(c, chat, message_id)?;
    let album = protected_files(row)?;
    album
        .pages()
        .iter()
        .find(|item| item.key.file == PaidFile::Video(doc_id))
        .map(|item| item.key)
}

// Refresh this stream only. The message-wide download slot belongs to ordinary files.
pub(super) fn renewed(
    c: &TelegramClient,
    key: PaidItem,
    post: &crate::ChatMessage,
) -> Option<DownloadTarget> {
    let (_, current) = target(c, key)?;
    let album = protected_files(post)?;
    if current.video != album.pages().get(key.index)?.video {
        return None;
    }
    album.target(key).cloned()
}

fn transfer_key(key: PaidItem) -> String {
    format!(
        "paid_{}_{}_{}_{:?}",
        key.chat.stable_key(),
        key.message_id,
        key.index,
        key.file
    )
}

pub(super) fn cancel(c: &mut TelegramClient) {
    if let Some(request) = c.paid_photo.take() {
        c.media.cancel_download(&transfer_key(request.key()));
        request.finish(PaidPhotoState::Unavailable);
    }
}

pub(super) fn close(c: &mut TelegramClient, request: &PaidPhoto) {
    if c.paid_photo.as_ref() == Some(request) {
        cancel(c);
    }
}

pub(super) fn open(c: &mut TelegramClient, request: PaidPhoto) {
    let key = request.key();
    if c.paid_photo.as_ref() == Some(&request) {
        return;
    }
    if !matches!(key.file, PaidFile::Photo(_)) || !c.link.is_ready() {
        request.finish(PaidPhotoState::Unavailable);
        return;
    }
    let Some((source, _)) = target(c, key) else {
        request.finish(PaidPhotoState::Unavailable);
        return;
    };
    let source = source.clone();
    cancel(c);
    c.paid_photo = Some(request);
    c.media
        .enqueue_download_with_cache(transfer_key(key), source, CacheLookup::MemoryOnly);
}

pub(super) fn loaded(c: &mut TelegramClient, cache_key: &str, bytes: &mut Vec<u8>) -> bool {
    let Some(request) = c.paid_photo.as_ref() else {
        return false;
    };
    if cache_key != transfer_key(request.key()) {
        return false;
    }
    let state = if bytes.is_empty() || target(c, request.key()).is_none() {
        PaidPhotoState::Unavailable
    } else {
        PaidPhotoState::Ready(SharedBytes::from(std::mem::take(bytes)))
    };
    if let Some(page) = c.paid_photo.take() {
        page.finish(state);
    }
    true
}

pub(super) fn failed(c: &mut TelegramClient, source: &DownloadTarget) -> bool {
    if let Some(request) = &c.paid_photo
        && let DownloadTarget::CloudPhoto {
            chat,
            message_id,
            photo_id,
            ..
        } = *source
        && request.key().chat == chat
        && request.key().message_id == message_id
        && request.key().file == PaidFile::Photo(photo_id)
    {
        cancel(c);
        return true;
    }
    false
}

pub(super) fn play(c: &mut TelegramClient, key: PaidItem, stream: &MediaStream) {
    let Some(source) = target(c, key)
        .filter(|(_, page)| {
            stream.is_of(key.chat, key.message_id)
                && page
                    .video
                    .as_ref()
                    .is_some_and(|video| video.size == stream.size())
        })
        .map(|(source, _)| source.clone())
    else {
        stream.fail("The album video is no longer available.");
        return;
    };
    match downloads::open_target(
        c.media_cache.as_ref(),
        &mut c.media,
        &source,
        stream.size(),
        PartsFor::Playback,
    ) {
        Ok((media, _)) => stream.play_parts(media),
        Err(reason) => stream.fail(reason),
    }
}
