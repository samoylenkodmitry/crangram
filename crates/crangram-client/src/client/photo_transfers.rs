//! A cloud photo can have an inline preview, a full still and a separate motion clip.
//! The still and clip must not replace each other's Telegram file references.
use super::{TelegramClient, data_usage, discussion, downloads};
use crate::{
    ChatId, ChatMessage, DirtySlices, MediaUsageKind, MessageAttachment, PhotoStill, SharedBytes,
    media::DownloadTarget,
    storage::{load_media, media_blob_key},
    updates::ExtractedMessage,
};

fn photo(message: &mut ChatMessage) -> Option<(&mut PhotoStill, &mut Option<SharedBytes>)> {
    match message.attachment.as_mut()? {
        MessageAttachment::Photo { still, bytes, .. }
        | MessageAttachment::LivePhoto { still, bytes, .. } => Some((still, bytes)),
        _ => None,
    }
}

pub(super) fn automatic(
    c: &mut TelegramClient,
    extracted: &mut ExtractedMessage,
) -> Option<DownloadTarget> {
    let target = extracted.auto_download.take()?;
    let DownloadTarget::CloudPhoto {
        chat,
        message_id,
        photo_id,
        size,
        ..
    } = target
    else {
        return Some(target);
    };
    let Some((state, image)) = photo(&mut extracted.message) else {
        return Some(target);
    };
    let key = (chat.stable_key(), message_id);
    c.pending_photos.remove(&key);
    if size.is_some_and(|length| data_usage::allows_transfer(c, MediaUsageKind::Photos, length)) {
        return Some(target);
    }
    if let Some(cache_key) = target.photo_cache_key() {
        // Never let a missing or purged cache entry fall through to a network request.
        if c.cached_media_keys.contains(&media_blob_key(&cache_key))
            && let Ok(Some(bytes)) = load_media(&cache_key)
            && !bytes.is_empty()
            && size.is_none_or(|length| u64::try_from(bytes.len()) == Ok(length))
        {
            *state = PhotoStill::Original;
            *image = Some(SharedBytes::from(bytes));
            return None;
        }
        if c.media.downloading(&cache_key) {
            return None;
        }
    }
    *state = PhotoStill::Deferred { photo_id, size };
    c.pending_photos.insert(key, target);
    None
}

fn change(c: &mut TelegramClient, chat: ChatId, id: i64, next: PhotoStill) -> DirtySlices {
    let mut dirty = DirtySlices::NONE;
    let update = |message: &mut ChatMessage| {
        if let Some((still, _)) = photo(message)
            && *still != PhotoStill::Original
        {
            *still = next;
        }
    };
    if let Some(row) = c
        .messages
        .get_mut(&chat.stable_key())
        .and_then(|rows| rows.iter_mut().find(|row| row.id == id))
    {
        update(row);
        if c.active_chat == Some(chat) {
            dirty.insert(DirtySlices::MESSAGES);
        }
    }
    if discussion::for_message_mut(c, chat, id, update) {
        dirty.insert(DirtySlices::DISCUSSION);
    }
    dirty
}

pub(super) fn request(c: &mut TelegramClient, chat: ChatId, id: i64, photo_id: i64) {
    let key = (chat.stable_key(), id);
    if !matches!(c.pending_photos.get(&key), Some(DownloadTarget::CloudPhoto{photo_id: current, ..}) if *current == photo_id)
    {
        return;
    }
    let Some(row) = downloads::cloud_message(c, chat, id) else {
        return;
    };
    if !matches!(&row.attachment,
        Some(MessageAttachment::Photo {still:PhotoStill::Deferred {photo_id: current,..}, ..}
            | MessageAttachment::LivePhoto {still:PhotoStill::Deferred {photo_id: current,..}, ..})
            if *current == photo_id)
    {
        return;
    }
    if let Some(target) = c.pending_photos.remove(&key)
        && let Some(cache_key) = target.photo_cache_key()
    {
        c.media.enqueue_download(cache_key, target);
        let dirty = change(c, chat, id, PhotoStill::Downloading);
        c.mark_dirty_slices(dirty);
    }
}

// The transfer layer has already checked the current Telegram media ID.
pub(super) fn failed(c: &mut TelegramClient, target: DownloadTarget) -> DirtySlices {
    let DownloadTarget::CloudPhoto {
        chat,
        message_id,
        photo_id,
        size,
        ..
    } = target
    else {
        return DirtySlices::NONE;
    };
    if !matches!(
        downloads::cloud_message(c, chat, message_id).and_then(|row| row.attachment.as_ref()),
        Some(
            MessageAttachment::Photo {
                still: PhotoStill::Downloading,
                ..
            } | MessageAttachment::LivePhoto {
                still: PhotoStill::Downloading,
                ..
            }
        )
    ) {
        return DirtySlices::NONE;
    }
    c.pending_photos
        .insert((chat.stable_key(), message_id), target);
    change(c, chat, message_id, PhotoStill::Deferred { photo_id, size })
}
