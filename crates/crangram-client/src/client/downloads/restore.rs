//! Restarting a download never restores an RPC, an export request or a Telegram file
//! reference. The source must still identify the same file when the user resumes it.

use std::sync::Arc;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{
    DocumentId, FileDownload, FileState, Transfer, attachment_size, cloud_message, loads_by_parts,
    mark, open_target, percent,
};
use crate::{
    client::{PendingRpc, TelegramClient, tracked_rpc},
    media::DownloadTarget,
    model::{ChatId, DirtySlices},
    storage::downloads::{self, Entry},
    stream_queue::PartsFor,
    updates::{chat_protected, extract_chat_message, extract_chat_record},
};

pub(in crate::client) fn eligible(c: &TelegramClient, chat: ChatId, message_id: i64) -> bool {
    !chat.is_secret()
        && !chat_protected(chat, &c.chats)
        && cloud_message(c, chat, message_id)
            .is_some_and(|message| !message.protected && message.ttl_seconds == 0)
}

pub(in crate::client) fn load(c: &mut TelegramClient) {
    let Some(cache) = &c.media_cache else {
        return;
    };
    let entries = downloads::load(&c.session).unwrap_or_else(|err| {
        log::warn!("Could not restore downloads: {err}");
        Vec::new()
    });
    let count = entries.len();
    for entry in entries {
        let document = DocumentId(entry.document_id);
        let uri = document.uri();
        if cache.contains(&uri) {
            continue;
        }
        let stored = cache.stored_bytes(&uri).unwrap_or_default();
        c.file_downloads.push(FileDownload {
            chat: entry.chat,
            message_id: entry.message_id,
            document,
            name: entry.name,
            restorable: true,
            size: entry.size,
            transfer: Transfer::Interrupted,
            percent: percent(stored, entry.size),
            export_as: None,
        });
    }
    if c.file_downloads.len() != count {
        save(c);
    }
}

pub(in crate::client) fn clear(c: &mut TelegramClient) {
    c.file_downloads.clear();
    save(c);
}

// Progress comes from MediaCache. Persist only changes to queue membership.
pub(super) fn save(c: &TelegramClient) {
    let entries = c
        .file_downloads
        .iter()
        .filter(|file| file.restorable)
        .map(|file| Entry {
            chat: file.chat,
            message_id: file.message_id,
            document_id: file.document.0,
            name: Arc::clone(&file.name),
            size: file.size,
        });
    if let Err(err) = downloads::save(&c.session, entries) {
        log::warn!("Could not save the download queue: {err}");
    }
}

// A deletion can arrive before the original chat has been opened on this run.
// A running transfer may finish locally, but its entry must not survive another restart.
pub(in crate::client) fn forget(c: &mut TelegramClient, deleted: impl Fn(ChatId, i64) -> bool) {
    let mut changed = false;
    c.file_downloads.retain_mut(|file| {
        if !deleted(file.chat, file.message_id) {
            return true;
        }
        changed = true;
        file.restorable = false;
        matches!(file.transfer, Transfer::Loading(_))
    });
    if changed {
        save(c);
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    }
}

pub(in crate::client) fn send(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    pending: PendingRpc,
) -> Result<i64, String> {
    let id = i32::try_from(message_id).map_err(|_| "The message is unavailable")?;
    let id = vec![enums::InputMessage::Id(types::InputMessageId { id })];
    if let ChatId::Channel(channel_id) = chat {
        let channel = c
            .input_channel_for(channel_id)
            .ok_or("Open this channel to refresh access to the file")?;
        let rpc = functions::channels::GetMessages { channel, id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    } else {
        let rpc = functions::messages::GetMessages { id };
        tracked_rpc(&mut c.link, &mut c.pending_rpcs, &rpc, pending)
    }
}

// Keep only a weak reader while the message is in flight. Dropping the request
// on disconnect or account change must wake a waiting player.
pub(in crate::client) struct Track {
    reader: Option<crate::media_stream::PendingStream>,
    duration_secs: i32,
}

impl Drop for Track {
    fn drop(&mut self) {
        if let Some(stream) = self.reader.as_ref().and_then(|reader| reader.reader()) {
            stream.fail("Reconnect to load this track.");
        }
    }
}

pub(in crate::client) fn play(
    c: &mut TelegramClient,
    stream: crate::MediaStream,
    duration_secs: i32,
) {
    let chat = stream.chat();
    let id = stream.message_id();
    if chat.is_secret() || id <= 0 || cloud_message(c, chat, id).is_some() {
        return crate::client::messaging::handle_stream_media(c, &stream);
    }
    let track = Track {
        reader: Some(stream.pending_reader()),
        duration_secs,
    };
    if let Err(error) = send(c, chat, id, PendingRpc::QueueTrack(track)) {
        stream.fail(error);
    }
}

pub(in crate::client) fn track(c: &mut TelegramClient, mut track: Track, body: &[u8]) {
    use enums::messages::Messages;
    let Some(reader) = track.reader.take().and_then(|reader| reader.reader()) else {
        return;
    };
    let chat = reader.chat();
    let id = reader.message_id();
    let rows = match Messages::from_bytes(body) {
        Ok(Messages::Messages(page)) => page.messages,
        Ok(Messages::Slice(page)) => page.messages,
        Ok(Messages::ChannelMessages(page)) => page.messages,
        _ => return reader.fail("Telegram could not retrieve the queued track."),
    };
    let now = unix_time_secs() as i32;
    let Some(source) = rows
        .iter()
        .filter_map(|item| extract_chat_message(item, &c.users, &c.chats, now))
        .find(|source| source.chat == chat && source.message.id == id)
    else {
        return reader.fail("The queued message is no longer available.");
    };
    if source.message.ttl_seconds > 0
        || !matches!(source.message.attachment,
        Some(crate::MessageAttachment::Audio{size_bytes,duration_secs,..}) if u64::try_from(size_bytes)==Ok(reader.size()) && duration_secs==track.duration_secs)
    {
        return reader.fail("The original audio changed. Open the message to play the new file.");
    }
    let Some(target) = source.deferred_download else {
        return reader.fail("The original audio is unavailable.");
    };
    match open_target(
        c.media_cache.as_ref(),
        &mut c.media,
        &target,
        reader.size(),
        PartsFor::Playback,
    ) {
        Ok((parts, _)) => reader.play_parts(parts),
        Err(reason) => reader.fail(reason),
    }
}

pub(super) fn request(c: &mut TelegramClient, at: usize) {
    let file = &c.file_downloads[at];
    match send(c, file.chat, file.message_id, PendingRpc::ResumeDownload) {
        Ok(id) => {
            c.file_downloads[at].transfer = Transfer::Checking(id);
            c.mark_dirty_slices(DirtySlices::DOWNLOADS);
        }
        Err(reason) => {
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

fn checking(c: &TelegramClient, request: i64) -> Option<usize> {
    c.file_downloads
        .iter()
        .position(|file| matches!(file.transfer, Transfer::Checking(id) if id == request))
}

pub(in crate::client) fn disconnected(c: &mut TelegramClient) {
    let mut changed = false;
    for file in &mut c.file_downloads {
        if matches!(file.transfer, Transfer::Checking(_)) {
            file.transfer = Transfer::Interrupted;
            changed = true;
        }
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::DOWNLOADS);
    }
}

pub(in crate::client) fn failed(c: &mut TelegramClient, request: i64) {
    if let Some(at) = checking(c, request) {
        c.file_downloads[at].transfer = Transfer::Interrupted;
        c.status_banner = Some("Could not check the original message. Try again.".to_owned());
        c.mark_dirty_slices(DirtySlices::DOWNLOADS.union(DirtySlices::BANNER));
    }
}

fn source(
    c: &TelegramClient,
    file: &FileDownload,
    messages: &[enums::Message],
    chats: &[enums::Chat],
) -> Option<DownloadTarget> {
    if chat_protected(file.chat, &c.chats)
        || chats.iter().filter_map(extract_chat_record).any(|peer| {
            peer.protected
                && match file.chat {
                    ChatId::Channel(id) => peer.is_channel && peer.id == id,
                    ChatId::Group(id) => !peer.is_channel && peer.id == id,
                    _ => false,
                }
        })
        || (cloud_message(c, file.chat, file.message_id).is_some() && !file.still_attached(c))
    {
        return None;
    }
    let now = unix_time_secs() as i32;
    let found = messages
        .iter()
        .filter_map(|message| extract_chat_message(message, &c.users, &c.chats, now))
        .find(|found| found.chat == file.chat && found.message.id == file.message_id)?;
    let attachment = found.message.attachment.as_ref()?;
    let target = found.deferred_download?;
    (!found.message.protected
        && found.message.ttl_seconds == 0
        && loads_by_parts(attachment)
        && attachment_size(attachment) == Some(file.size)
        && DocumentId::of(&target) == Some(file.document))
    .then_some(target)
}

pub(in crate::client) fn received(c: &mut TelegramClient, request: i64, body: &[u8]) {
    use enums::messages::Messages;
    let Some(at) = checking(c, request) else {
        return;
    };
    let (messages, chats) = match Messages::from_bytes(body) {
        Ok(Messages::Messages(rows)) => (rows.messages, rows.chats),
        Ok(Messages::Slice(rows)) => (rows.messages, rows.chats),
        Ok(Messages::ChannelMessages(rows)) => (rows.messages, rows.chats),
        Ok(Messages::NotModified(_)) | Err(_) => return failed(c, request),
    };
    let file = &c.file_downloads[at];
    let Some(target) = source(c, file, &messages, &chats) else {
        c.file_downloads.remove(at);
        save(c);
        c.status_banner = Some("The original file is no longer available".to_owned());
        c.mark_dirty_slices(DirtySlices::DOWNLOADS.union(DirtySlices::BANNER));
        return;
    };
    let Ok((media, _)) = open_target(
        c.media_cache.as_ref(),
        &mut c.media,
        &target,
        file.size,
        PartsFor::Download,
    ) else {
        return failed(c, request);
    };
    let file = &mut c.file_downloads[at];
    file.transfer = Transfer::Loading(media.download());
    let (chat, message_id) = (file.chat, file.message_id);
    mark(c, chat, message_id, FileState::Loading);
    c.mark_dirty_slices(DirtySlices::DOWNLOADS);
}
