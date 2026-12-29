//! Files of messages that arrive by parts, for a player or for the disk.

use std::sync::Arc;

use cranpose_services::{MediaCache, MediaDownload, ProgressiveMedia};

use super::{TelegramClient, discussion};
use crate::{
    media::{DOWNLOAD_PART_BYTES, DownloadTarget},
    model::{
        ChatId, ChatMessage, DirtySlices, ExportContent, FileProgress, MediaExport,
        MessageAttachment,
    },
    storage::{OGG_MIME, playable_mime},
    stream_queue::PartsFor,
    updates::chat_protected,
};

/// A file that loads to the disk until it is whole or until somebody stops it.
pub(crate) struct FileDownload {
    chat: ChatId,
    message_id: i64,
    document: DocumentId,
    download: MediaDownload,
    percent: u8,
    // The Save dialog gets the file under this name as soon as the file is whole.
    export_as: Option<String>,
}

/// What a message shows about its file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FileState {
    Remote,
    Loading,
    Here,
}

impl FileDownload {
    pub(super) fn progress(&self) -> FileProgress {
        FileProgress {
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
            && file_size(c, self.chat, self.message_id) == Some(self.download.media().size())
            && cloud_message(c, self.chat, self.message_id)
                .and_then(|message| message.attachment.as_ref())
                .is_some_and(loads_by_parts)
    }

    // Returns whether the number changed.
    fn count(&mut self) -> bool {
        let media = self.download.media();
        let loaded = u128::from(media.loaded_bytes()) * 100;
        let percent = u8::try_from(loaded / u128::from(media.size().max(1))).unwrap_or(100);
        std::mem::replace(&mut self.percent, percent) != percent
    }
}

/// Whether the file of a message can stay on the disk from its first byte to its last one.
///
/// A GIF plays in its message and an Ogg file plays as a voice note. Both need their bytes in
/// memory.
pub(super) fn loads_by_parts(attachment: &MessageAttachment) -> bool {
    match attachment {
        MessageAttachment::Document { .. } => true,
        MessageAttachment::Video { is_gif, .. } => !is_gif,
        MessageAttachment::Audio {
            mime_type, title, ..
        } => playable_mime(mime_type, title) != OGG_MIME,
        _ => false,
    }
}

// A legacy message key does not distinguish two different files in the same post.
pub(super) fn uses_document_cache(c: &TelegramClient, chat: ChatId, message_id: i64) -> bool {
    c.media_cache.is_some()
        && c.pending_doc_downloads
            .contains_key(&(chat.stable_key(), message_id))
        && cloud_message(c, chat, message_id)
            .and_then(|message| message.attachment.as_ref())
            .is_some_and(loads_by_parts)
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
    let document = DocumentId::of(target).ok_or("the file has to load whole")?;
    let cache = c
        .media_cache
        .as_ref()
        .ok_or("this device has no folder for media files")?;
    let media = cache.open_media(&document.uri(), size, DOWNLOAD_PART_BYTES as u64);
    if !media.is_whole() {
        c.media.bring_parts(&media, target.clone(), reader);
    }
    Ok((media, document))
}

/// Loads the parts that are missing on the disk. The Save dialog then gets the file under the
/// name `export_as`.
pub(super) fn start(
    c: &mut TelegramClient,
    (chat, message_id): (ChatId, i64),
    export_as: Option<String>,
) -> Result<(), &'static str> {
    let size = file_size(c, chat, message_id).ok_or("the message has no file")?;
    let (media, document) = open(c, (chat, message_id), size, PartsFor::Download)?;
    // An edit can reuse a message ID while its previous download is in flight.
    c.file_downloads
        .retain(|file| !file.is_of(chat, message_id) || file.document == document);
    let running = c
        .file_downloads
        .iter_mut()
        .find(|file| file.is_of(chat, message_id));
    if let Some(running) = running {
        running.export_as = export_as.or_else(|| running.export_as.take());
        return Ok(());
    }
    if !media.is_whole() {
        mark(c, chat, message_id, FileState::Loading);
    }
    c.file_downloads.push(FileDownload {
        chat,
        message_id,
        document,
        download: media.download(),
        percent: 0,
        export_as,
    });
    tick(c);
    Ok(())
}

/// Stops the download of a file. The parts that are here stay for the next one.
pub(super) fn pause(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let before = c.file_downloads.len();
    c.file_downloads
        .retain(|file| !file.is_of(chat, message_id));
    if c.file_downloads.len() < before {
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
        mark(c, chat, message_id, FileState::Remote);
    }
}

/// Looks at the files that load and ends the ones that are whole or that failed.
pub(super) fn tick(c: &mut TelegramClient) {
    let mut at = 0;
    while let Some(file) = c.file_downloads.get_mut(at) {
        if file.count() {
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
            continue;
        }
        let media = file.download.media();
        if media.is_whole() {
            // The Save dialog takes one file after another.
            if file.export_as.is_some() && c.pending_export.is_some() {
                at += 1;
                continue;
            }
            let file = c.file_downloads.remove(at);
            finish(c, file);
        } else if let Some(reason) = media.failure() {
            let file = c.file_downloads.remove(at);
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
            if !file.still_attached(c) {
                continue;
            }
            c.status_banner = Some(format!("The file did not load: {reason}"));
            c.mark_dirty_slices(DirtySlices::BANNER);
            mark(c, file.chat, file.message_id, FileState::Remote);
        } else {
            at += 1;
        }
    }
}

fn finish(c: &mut TelegramClient, file: FileDownload) {
    let media = file.download.media().clone();
    let current = file.still_attached(c);
    if current {
        mark(c, file.chat, file.message_id, FileState::Here);
    }
    if let Some(file_name) = file.export_as {
        if current && exportable(c, file.chat, file.message_id).is_some() {
            c.pending_export = Some(MediaExport {
                file_name,
                content: ExportContent::File(media),
            });
            c.status_banner = None;
        } else {
            c.status_banner = Some("This file can no longer be saved".to_owned());
        }
        c.mark_dirty_slices(DirtySlices::EXPORT.union(DirtySlices::BANNER));
    }
    c.mark_dirty_slices(DirtySlices::DOWNLOADS);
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
    } else if c
        .file_downloads
        .iter()
        .any(|file| file.is_of(chat, message.id) && file.document == document)
    {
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

/// Removes the media files from the disk and shows that in their messages.
pub(super) fn clear(c: &mut TelegramClient) {
    if let Some(cache) = &c.media_cache {
        cache.clear();
    }
    let comments = c.discussion.iter_mut().flat_map(|open| {
        let view = Arc::make_mut(&mut open.view);
        view.messages.iter_mut().chain(&mut view.root_messages)
    });
    let messages = c.messages.values_mut().flatten().chain(comments);
    for message in messages.filter(|message| has_file_here(message)) {
        set_state(message, FileState::Remote);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::DISCUSSION));
}

fn has_file_here(message: &ChatMessage) -> bool {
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
    match &cloud_message(c, chat, message_id)?.attachment {
        Some(
            MessageAttachment::Document { size_bytes, .. }
            | MessageAttachment::Video { size_bytes, .. }
            | MessageAttachment::Audio { size_bytes, .. },
        ) => u64::try_from(*size_bytes).ok(),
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

/// The attachment of a message whose file may leave the app now.
///
/// A file on the disk can outlive its message or a change to the permissions of the chat.
pub(super) fn exportable(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&MessageAttachment> {
    let message = match chat {
        ChatId::Secret(id) => c
            .secret_messages
            .get(&id)
            .and_then(|rows| rows.iter().find(|message| message.id == message_id)),
        cloud => cloud_message(c, cloud, message_id),
    }?;
    if message.protected || chat_protected(chat, &c.chats) {
        return None;
    }
    message.attachment.as_ref()
}

/// Opens the cache of media files after the folder of the application is known.
pub(super) fn cache() -> Option<MediaCache> {
    crate::storage::open_media_cache()
        .inspect_err(|error| log::warn!("media files cannot stay on this device: {error}"))
        .ok()
}

// A post and its copy in the comments are two messages with one document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct DocumentId(i64);

impl DocumentId {
    fn of(target: &DownloadTarget) -> Option<Self> {
        match target {
            DownloadTarget::CloudDocument { doc_id, .. } => Some(Self(*doc_id)),
            _ => None,
        }
    }

    fn uri(self) -> String {
        format!("tg-document:{}", self.0)
    }
}
