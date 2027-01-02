//! Files of messages that arrive by parts, for a player or for the disk.

pub(super) mod restore;

use std::{collections::HashSet, sync::Arc};

use cranpose_services::{MediaCache, MediaDownload, ProgressiveMedia};

use super::{TelegramClient, discussion, media_export::SaveRequest};
use crate::{
    media::{DOWNLOAD_PART_BYTES, DownloadTarget, MediaQueue},
    model::{
        ChatId, ChatMessage, DeliveryState, DirtySlices, DownloadAction, DownloadBatch,
        DownloadStatus, ExportContent, FileProgress, MessageAttachment,
    },
    storage::{self, OGG_MIME, media_blob_key, playable_mime},
    stream_queue::PartsFor,
    updates::chat_protected,
};

const SAVE_UNAVAILABLE: &str = "This file can no longer be saved";

enum Transfer {
    Loading(MediaDownload),
    Interrupted,
    Checking(i64),
    Paused,
    Failed,
}

/// A file that loads to the disk until it is whole or until somebody stops it.
pub(crate) struct FileDownload {
    chat: ChatId,
    message_id: i64,
    document: DocumentId,
    name: Arc<str>,
    restorable: bool,
    size: u64,
    transfer: Transfer,
    percent: u8,
    // The Save dialog gets the file under this name as soon as the file is whole.
    export_as: Option<SaveRequest>,
}

/// What a message shows about its file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileState {
    Remote,
    Loading,
    Here,
}

impl FileDownload {
    fn status(&self) -> DownloadStatus {
        match self.transfer {
            Transfer::Loading(_) => DownloadStatus::Loading,
            Transfer::Paused => DownloadStatus::Paused,
            Transfer::Interrupted => DownloadStatus::Interrupted,
            Transfer::Checking(_) => DownloadStatus::Checking,
            Transfer::Failed => DownloadStatus::Failed,
        }
    }

    pub(super) fn progress(&self) -> FileProgress {
        FileProgress {
            document_id: self.document.0,
            status: self.status(),
            name: Arc::clone(&self.name),
            chat: self.chat,
            message_id: self.message_id,
            percent: self.percent,
        }
    }

    fn is_of(&self, chat: ChatId, message_id: i64) -> bool {
        self.chat == chat && self.message_id == message_id
    }

    fn still_attached(&self, c: &TelegramClient) -> bool {
        c.pending_doc_downloads
            .get(&(self.chat.stable_key(), self.message_id))
            .and_then(DocumentId::of)
            == Some(self.document)
            && file_size(c, self.chat, self.message_id) == Some(self.size)
            && cloud_message(c, self.chat, self.message_id)
                .and_then(|message| message.attachment.as_ref())
                .is_some_and(loads_by_parts)
    }

    // Returns whether the number changed.
    fn count(&mut self) -> bool {
        let Transfer::Loading(download) = &self.transfer else {
            return false;
        };
        let media = download.media();
        let percent = percent(media.loaded_bytes(), media.size());
        std::mem::replace(&mut self.percent, percent) != percent
    }
}

fn percent(loaded: u64, size: u64) -> u8 {
    let ratio = u128::from(loaded.min(size)) * 100 / u128::from(size.max(1));
    u8::try_from(ratio).unwrap_or(100)
}

/// Whether the file of a message can stay on the disk from its first byte to its last one.
///
/// Inline MP4 animations share the video player's part cache. Voice notes need their whole file.
pub(super) fn loads_by_parts(attachment: &MessageAttachment) -> bool {
    match attachment {
        MessageAttachment::Document { .. } => true,
        MessageAttachment::Video {
            is_gif,
            size_bytes,
            mime_type,
            ..
        } => !is_gif || storage::gif_supports_ranges(mime_type, *size_bytes),
        MessageAttachment::Audio {
            mime_type, title, ..
        } => playable_mime(mime_type, title) != OGG_MIME,
        _ => false,
    }
}

/// Previous versions kept animations under the message key. Keep that path for existing blobs.
pub(super) fn uses_parts(c: &TelegramClient, chat: ChatId, message: &ChatMessage) -> bool {
    let Some(attachment) = message.attachment.as_ref() else {
        return false;
    };
    c.media_cache.is_some()
        && !chat.is_secret()
        && loads_by_parts(attachment)
        && !(matches!(attachment, MessageAttachment::Video { is_gif: true, .. })
            && c.cached_media_keys
                .contains(&media_blob_key(&storage::message_media_cache_key(
                    chat, message.id,
                ))))
}

pub(super) fn uses_document_cache(c: &TelegramClient, chat: ChatId, message_id: i64) -> bool {
    c.pending_doc_downloads
        .contains_key(&(chat.stable_key(), message_id))
        && cloud_message(c, chat, message_id).is_some_and(|message| uses_parts(c, chat, message))
}

/// Opens the file of a message, whose missing parts then come for `reader`.
pub(super) fn open(
    c: &mut TelegramClient,
    (chat, message_id): (ChatId, i64),
    size: u64,
    reader: PartsFor,
) -> Result<(ProgressiveMedia, DocumentId), &'static str> {
    let target = c
        .pending_doc_downloads
        .get(&(chat.stable_key(), message_id))
        .ok_or("the message has no file")?;
    open_target(c.media_cache.as_ref(), &mut c.media, target, size, reader)
}

pub(super) fn open_target(
    cache: Option<&MediaCache>,
    queue: &mut MediaQueue,
    target: &DownloadTarget,
    size: u64,
    reader: PartsFor,
) -> Result<(ProgressiveMedia, DocumentId), &'static str> {
    let document = DocumentId::of(target).ok_or("the file has to load whole")?;
    let cache = cache.ok_or("this device has no folder for media files")?;
    let media = cache.open_media(&document.uri(), size, DOWNLOAD_PART_BYTES as u64);
    if !media.is_whole() {
        queue.bring_parts(&media, target.clone(), reader);
    }
    Ok((media, document))
}

// Do not call open_target here. An eviction between rendering and opening must
// leave a thumbnail, never enqueue parts or start a quality lookup on Telegram.
pub(super) fn cached_preview(
    c: &TelegramClient,
    stream: &crate::MediaStream,
) -> Option<ProgressiveMedia> {
    let (chat, id) = (stream.chat(), stream.message_id());
    if !c.data_usage.state.autoplay.videos || chat.is_secret() || stream.selection().is_some() {
        return None;
    }
    let MessageAttachment::Video {
        downloaded: true,
        is_gif: false,
        is_round: false,
        spoiler: false,
        size_bytes,
        ..
    } = exportable(c, chat, id)?
    else {
        return None;
    };
    let size = u64::try_from(*size_bytes).ok()?;
    if size == 0 || stream.size() != size {
        return None;
    }
    let target = c.pending_doc_downloads.get(&(chat.stable_key(), id))?;
    let uri = DocumentId::of(target)?.uri();
    let cache = c.media_cache.as_ref()?;
    if !cache.contains(&uri) {
        return None;
    }
    let media = cache.open_media(&uri, size, DOWNLOAD_PART_BYTES as u64);
    media.is_whole().then_some(media)
}

/// Loads missing parts and retains the original authorization for an optional save.
pub(super) fn start(
    c: &mut TelegramClient,
    (chat, message_id): (ChatId, i64),
    export_as: Option<SaveRequest>,
) -> Result<(), &'static str> {
    let size = file_size(c, chat, message_id).ok_or("the message has no file")?;
    let (media, document) = open(c, (chat, message_id), size, PartsFor::Download)?;
    if !track(c, (chat, message_id), document, &media, export_as, None) {
        return Ok(());
    }
    if !media.is_whole() {
        mark(c, chat, message_id, FileState::Loading);
    }
    c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    tick(c);
    Ok(())
}

// The message can be new to both the timeline and the discussion. Only explicit transfers persist.
fn track(
    c: &mut TelegramClient,
    (chat, message_id): (ChatId, i64),
    document: DocumentId,
    media: &ProgressiveMedia,
    export_as: Option<SaveRequest>,
    incoming: Option<&ChatMessage>,
) -> bool {
    // An edit can reuse a message ID while its previous download is in flight.
    c.file_downloads
        .retain(|file| !file.is_of(chat, message_id) || file.document == document);
    let running = c
        .file_downloads
        .iter_mut()
        .find(|file| file.is_of(chat, message_id));
    if let Some(running) = running {
        if export_as.is_some() {
            running.export_as = export_as;
        }
        if matches!(running.transfer, Transfer::Loading(_)) {
            return false;
        }
        running.transfer = Transfer::Loading(media.download());
    } else {
        let attachment = incoming
            .or_else(|| cloud_message(c, chat, message_id))
            .and_then(|m| m.attachment.as_ref());
        let name = match attachment {
            Some(
                MessageAttachment::Document { file_name, .. }
                | MessageAttachment::Video { file_name, .. }
                | MessageAttachment::Audio {
                    title: file_name, ..
                },
            ) if !file_name.is_empty() => Arc::from(file_name.as_str()),
            _ => Arc::from("File"),
        };
        c.file_downloads.push(FileDownload {
            chat,
            message_id,
            document,
            size: media.size(),
            name,
            restorable: incoming.is_none() && restore::eligible(c, chat, message_id),
            transfer: Transfer::Loading(media.download()),
            percent: 0,
            export_as,
        });
        if incoming.is_none() && !media.is_whole() {
            restore::save(c);
        }
    }
    true
}

/// Redirect an existing automatic animation download into the same parts used by playback.
/// A history refresh must not resume a paused transfer.
pub(super) fn preload_animation(
    c: &mut TelegramClient,
    target: &DownloadTarget,
    chat: ChatId,
    message: &ChatMessage,
) -> bool {
    let Some(attachment @ MessageAttachment::Video { is_gif: true, .. }) =
        message.attachment.as_ref()
    else {
        return false;
    };
    let (Some(document), Some(size)) = (DocumentId::of(target), attachment_size(attachment)) else {
        return false;
    };
    if !uses_parts(c, chat, message) {
        return false;
    }
    if c.file_downloads
        .iter()
        .any(|file| file.is_of(chat, message.id) && file.document == document)
    {
        return true;
    }
    let Ok((media, _)) = open_target(
        c.media_cache.as_ref(),
        &mut c.media,
        target,
        size,
        PartsFor::Download,
    ) else {
        return false;
    };
    if !media.is_whole() && track(c, (chat, message.id), document, &media, None, Some(message)) {
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    }
    true
}

/// Stops the download of a file. The parts that are here stay for the next one.
pub(super) fn pause(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let attached = cloud_message(c, chat, message_id).is_some();
    if let Some(file) = c
        .file_downloads
        .iter_mut()
        .find(|file| file.is_of(chat, message_id))
        && matches!(file.transfer, Transfer::Loading(_) | Transfer::Checking(_))
    {
        file.transfer = if attached {
            Transfer::Paused
        } else {
            Transfer::Interrupted
        };
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
        mark(c, chat, message_id, FileState::Remote);
    }
}

pub(super) fn manage_batch(c: &mut TelegramClient, files: &[FileProgress], batch: DownloadBatch) {
    let action = match batch {
        DownloadBatch::Pause => DownloadAction::Pause,
        DownloadBatch::Resume => DownloadAction::Resume,
    };
    for file in files.iter().filter(|file| batch.includes(file.status)) {
        manage(
            c,
            file.chat,
            file.message_id,
            file.document_id,
            action,
            Some(file.status),
        );
    }
}

pub(super) fn manage(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    document_id: i64,
    action: DownloadAction,
    expected: Option<DownloadStatus>,
) {
    let Some(at) = c
        .file_downloads
        .iter()
        .position(|file| file.is_of(chat, message_id) && file.document == DocumentId(document_id))
    else {
        return;
    };
    let file = &c.file_downloads[at];
    if expected.is_some_and(|status| status != file.status()) {
        return;
    }
    if action == DownloadAction::MoveToTop {
        if at > 0 {
            c.file_downloads[..=at].rotate_right(1);
            restore::save(c);
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
        }
        if let Some(target) = c
            .pending_doc_downloads
            .get(&(chat.stable_key(), message_id))
            .cloned()
        {
            c.media.prioritize_parts(&target);
        }
        return;
    }
    if action != DownloadAction::Cancel {
        match (&file.transfer, action) {
            (Transfer::Interrupted, DownloadAction::Resume) => return restore::request(c, at),
            (Transfer::Checking(_), DownloadAction::Resume) => return,
            (_, DownloadAction::Pause) => return pause(c, chat, message_id),
            (Transfer::Loading(_), DownloadAction::Resume) => return,
            _ => {}
        }
    }
    let current = file.still_attached(c);
    if !current || action == DownloadAction::Cancel {
        c.file_downloads.remove(at);
        restore::save(c);
        if current {
            mark(c, chat, message_id, FileState::Remote);
        }
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    } else if let Err(reason) = start(c, (chat, message_id), None) {
        c.status_banner = Some(format!("The file did not load: {reason}"));
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

/// Looks at the files that load and ends the ones that are whole or that failed.
pub(super) fn tick(c: &mut TelegramClient) {
    let messages_changed = c
        .dirty_rebuild
        .intersects(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    let before = c.file_downloads.len();
    let mut at = 0;
    while let Some(file) = c.file_downloads.get_mut(at) {
        if file.count() {
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
            continue;
        }
        let Transfer::Loading(download) = &file.transfer else {
            let detached = matches!(file.transfer, Transfer::Interrupted | Transfer::Checking(_));
            let (chat, message_id) = (file.chat, file.message_id);
            if messages_changed
                && (!detached || cloud_message(c, chat, message_id).is_some())
                && !c.file_downloads[at].still_attached(c)
            {
                c.file_downloads.remove(at);
                c.mark_dirty_slices(DirtySlices::DOWNLOADS);
            } else {
                at += 1;
            }
            continue;
        };
        let media = download.media();
        if media.is_whole() {
            // The Save dialog takes one file after another.
            if file.export_as.is_some() && c.pending_export.is_some() {
                at += 1;
                continue;
            }
            let file = c.file_downloads.remove(at);
            finish(c, file);
        } else if let Some(reason) = media.failure() {
            let banner = format!("The file did not load: {reason}");
            let chat = file.chat;
            let message_id = file.message_id;
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
            if c.file_downloads[at].still_attached(c) {
                c.file_downloads[at].transfer = Transfer::Failed;
            } else if cloud_message(c, chat, message_id).is_none()
                && c.file_downloads[at].export_as.is_none()
            {
                c.file_downloads[at].transfer = Transfer::Interrupted;
            } else {
                c.file_downloads.remove(at);
                continue;
            }
            at += 1;
            c.status_banner = Some(banner);
            c.mark_dirty_slices(DirtySlices::BANNER);
            mark(c, chat, message_id, FileState::Remote);
        } else {
            at += 1;
        }
    }
    if c.file_downloads.len() != before {
        restore::save(c);
    }
}

fn finish(c: &mut TelegramClient, file: FileDownload) {
    let Transfer::Loading(download) = &file.transfer else {
        return;
    };
    let current = file.still_attached(c);
    if current {
        mark(c, file.chat, file.message_id, FileState::Here);
    }
    if let Some(request) = file.export_as {
        if current && request.allowed(c) && exportable(c, file.chat, file.message_id).is_some() {
            super::media_export::queue(
                c,
                request,
                ExportContent::File(download.media().clone()),
                Some((file.chat, file.message_id)),
            );
            c.status_banner = None;
        } else {
            c.status_banner = Some(SAVE_UNAVAILABLE.to_owned());
        }
        c.mark_dirty_slices(DirtySlices::EXPORT.union(DirtySlices::BANNER));
    }
    c.mark_dirty_slices(DirtySlices::DOWNLOADS);
}

/// Drops active or saved file downloads for a message whose attachment changed on edit.
pub(super) fn on_media_replaced(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    next_doc_id: Option<i64>,
) {
    let keep_doc = next_doc_id.map(DocumentId);
    let before = c.file_downloads.len();
    let mut cancelled_save = false;
    c.file_downloads.retain(|file| {
        let replaced = file.is_of(chat, message_id) && Some(file.document) != keep_doc;
        cancelled_save |= replaced && file.export_as.is_some();
        !replaced
    });
    // A cancelled download never reaches finish() to dismiss its pending save notice.
    if cancelled_save {
        c.status_banner = Some(SAVE_UNAVAILABLE.to_owned());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
    if c.file_downloads.len() != before {
        restore::save(c);
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    }
}

/// Tells a message that just came whether its file is here or on its way.
pub(super) fn mark_known(
    c: &TelegramClient,
    target: &DownloadTarget,
    chat: ChatId,
    message: &mut ChatMessage,
) {
    let (Some(cache), Some(document)) = (&c.media_cache, DocumentId::of(target)) else {
        return;
    };
    if !message.attachment.as_ref().is_some_and(loads_by_parts) {
        return;
    }
    if cache.contains(&document.uri()) {
        set_state(message, FileState::Here);
    } else if c.file_downloads.iter().any(|file| {
        matches!(file.transfer, Transfer::Loading(_))
            && file.is_of(chat, message.id)
            && file.document == document
    }) {
        set_state(message, FileState::Loading);
    }
}

/// Shows the state of the file in the message, in its chat and in the open comments.
pub(super) fn mark(c: &mut TelegramClient, chat: ChatId, message_id: i64, state: FileState) {
    let row = c
        .messages
        .get_mut(&chat.stable_key())
        .and_then(|rows| rows.iter_mut().find(|message| message.id == message_id));
    if let Some(message) = row {
        set_state(message, state);
        if c.active_chat == Some(chat) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
    }
    let set = |message: &mut ChatMessage| set_state(message, state);
    if discussion::for_message_mut(c, chat, message_id, set) {
        c.mark_dirty_slices(DirtySlices::DISCUSSION);
    }
}

fn unsent(message: &ChatMessage) -> bool {
    message.outgoing
        && message.attachment.is_some()
        && matches!(
            message.delivery,
            DeliveryState::Pending
                | DeliveryState::UploadPaused
                | DeliveryState::Unconfirmed
                | DeliveryState::Failed
        )
}

// The local copy is the only source until Telegram confirms delivery.
pub(super) fn unsent_files(c: &TelegramClient) -> HashSet<String> {
    let mut keep = HashSet::new();
    for (&id, pending) in &c.pending_random_ids {
        keep.insert(media_blob_key(&storage::message_media_cache_key(
            pending.chat,
            id,
        )));
    }
    for (&chat, rows) in &c.messages {
        for message in rows.iter().filter(|row| unsent(row)) {
            keep.insert(media_blob_key(&storage::cloud_media_cache_key(
                chat, message.id,
            )));
        }
    }
    for (&chat, rows) in &c.secret_messages {
        for message in rows.iter().filter(|row| unsent(row)) {
            keep.insert(media_blob_key(&storage::message_media_cache_key(
                ChatId::Secret(chat),
                message.id,
            )));
        }
    }
    keep
}

pub(super) fn queued_documents(c: &TelegramClient) -> HashSet<DocumentId> {
    c.file_downloads.iter().map(|file| file.document).collect()
}

pub(super) fn queued_files(c: &TelegramClient) -> HashSet<String> {
    let mut keep: HashSet<_> = c.media.queued_keys().map(media_blob_key).collect();
    keep.extend(c.file_downloads.iter().map(|file| {
        media_blob_key(&storage::message_media_cache_key(
            file.chat,
            file.message_id,
        ))
    }));
    keep
}

pub(super) fn retained_files(c: &TelegramClient) -> HashSet<String> {
    let mut keep = unsent_files(c);
    keep.extend(queued_files(c));
    keep
}

/// Clears downloaded files while preserving outgoing attachments that cannot be fetched again.
pub(super) fn clear(c: &mut TelegramClient) -> Result<(), crate::error::ClientError> {
    c.cached_media_keys = storage::clear_media_cache_except(unsent_files(c))?;
    super::data_usage::cache_cleared(c);
    c.file_downloads
        .retain(|file| matches!(file.transfer, Transfer::Loading(_)));
    restore::save(c);
    c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    if let Some(cache) = &c.media_cache {
        cache.clear_unretained();
    }
    let comments = c.discussion.iter_mut().flat_map(|open| {
        let view = Arc::make_mut(&mut open.view);
        view.messages.iter_mut().chain(&mut view.root_messages)
    });
    let messages = c.messages.values_mut().flatten().chain(comments);
    for message in messages.filter(|message| !unsent(message) && has_file_here(message)) {
        set_state(message, FileState::Remote);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
    Ok(())
}

fn has_file_here(message: &ChatMessage) -> bool {
    if matches!(
        message.attachment,
        Some(MessageAttachment::LivePhoto {
            video_bytes: Some(_),
            ..
        })
    ) {
        return true;
    }
    message.attachment.as_ref().is_some_and(|attachment| {
        loads_by_parts(attachment)
            && matches!(
                attachment,
                MessageAttachment::Document {
                    downloaded: true,
                    ..
                } | MessageAttachment::Video {
                    downloaded: true,
                    ..
                } | MessageAttachment::Audio {
                    downloaded: true,
                    ..
                }
            )
    })
}

fn set_state(message: &mut ChatMessage, state: FileState) {
    if let Some(MessageAttachment::LivePhoto {
        downloading,
        video_bytes,
        ..
    }) = &mut message.attachment
    {
        *downloading = state == FileState::Loading;
        if state == FileState::Remote {
            *video_bytes = None;
        }
        return;
    }
    if let Some(
        MessageAttachment::Document {
            downloaded,
            downloading,
            ..
        }
        | MessageAttachment::Video {
            downloaded,
            downloading,
            ..
        }
        | MessageAttachment::Audio {
            downloaded,
            downloading,
            ..
        },
    ) = &mut message.attachment
    {
        *downloaded = state == FileState::Here;
        *downloading = state == FileState::Loading;
    }
}

pub(super) fn file_size(c: &TelegramClient, chat: ChatId, message_id: i64) -> Option<u64> {
    attachment_size(cloud_message(c, chat, message_id)?.attachment.as_ref()?)
}

fn attachment_size(attachment: &MessageAttachment) -> Option<u64> {
    match attachment {
        MessageAttachment::Document { size_bytes, .. }
        | MessageAttachment::Video { size_bytes, .. }
        | MessageAttachment::Audio { size_bytes, .. } => u64::try_from(*size_bytes).ok(),
        _ => None,
    }
}

pub(super) fn cloud_message(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&ChatMessage> {
    c.messages
        .get(&chat.stable_key())
        .and_then(|rows| rows.iter().find(|message| message.id == message_id))
        .or_else(|| discussion::find_message(c, chat, message_id))
}

pub(super) fn media_message(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&ChatMessage> {
    match chat {
        ChatId::Secret(id) => c
            .secret_messages
            .get(&id)
            .and_then(|rows| rows.iter().find(|message| message.id == message_id)),
        cloud => cloud_message(c, cloud, message_id),
    }
}

/// The attachment of a message whose file may leave the app now.
///
/// A file on the disk can outlive its message or a change to the permissions of the chat.
pub(super) fn exportable(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&MessageAttachment> {
    let message = media_message(c, chat, message_id)?;
    if !message.can_save_attachment() || chat_protected(chat, &c.chats) {
        return None;
    }
    message.attachment.as_ref()
}

// Recheck the current targets after a background eviction. An intervening edit
// or new download may have replaced the target from the original scan.
pub(super) fn refresh_cached(c: &mut TelegramClient) {
    let Some(cache) = &c.media_cache else { return };
    let queued = queued_documents(c);
    let targets = &c.pending_doc_downloads;
    let reconcile = |owner: i64, rows: &mut [ChatMessage]| {
        for message in rows {
            if !unsent(message)
                && has_file_here(message)
                && let Some(document) = targets.get(&(owner, message.id)).and_then(DocumentId::of)
                && !queued.contains(&document)
                && !cache.contains(&document.uri())
            {
                set_state(message, FileState::Remote);
            }
        }
    };
    for (&owner, rows) in &mut c.messages {
        reconcile(owner, rows);
    }
    if let Some(open) = &mut c.discussion {
        let view = Arc::make_mut(&mut open.view);
        let root = view
            .root_chat
            .unwrap_or(ChatId::Channel(view.target.channel_id));
        reconcile(root.stable_key(), &mut view.root_messages);
        if let Some(group) = view.group_chat {
            reconcile(group.stable_key(), &mut view.messages);
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
}

// A post and its copy in the comments are two messages with one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct DocumentId(i64);

impl DocumentId {
    pub(super) fn of(target: &DownloadTarget) -> Option<Self> {
        match target {
            DownloadTarget::CloudDocument { doc_id, .. } => Some(Self(*doc_id)),
            _ => None,
        }
    }

    pub(super) fn shared_with_account(self, owners: &storage::CacheReferences) -> bool {
        owners.documents.contains(&self.0)
    }

    pub(super) fn uri(self) -> String {
        format!("tg-document:{}", self.0)
    }
}
