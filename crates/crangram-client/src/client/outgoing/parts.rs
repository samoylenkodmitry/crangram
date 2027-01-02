//! Recover expired cloud file parts during a pending send.

use std::collections::HashSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::api::enums::{InputFile, InputMedia};

use super::{
    ChatId, DirtySlices, OutgoingState, PendingRpc, Submission, TelegramClient, missing_receipt,
};
use crate::{
    client::{tracked_rpc, transfers::mark_upload_failed},
    media::{UploadAck, upload_part_query},
    storage::{load_media, message_media_cache_key},
};

// Keep only a digest during normal use. Read the cache once per repair attempt.
pub(super) enum Retention {
    Session,
    Persistent,
}

pub(super) struct Source {
    pub(super) digest: [u8; 32],
    pub(super) persisted: bool,
    attempt: Option<Attempt>,
}

struct Attempt {
    bytes: Vec<u8>,
    requested: HashSet<i32>,
}

impl Source {
    pub(super) fn new(digest: [u8; 32], retention: Retention) -> Self {
        Self {
            persisted: matches!(retention, Retention::Persistent),
            digest,
            attempt: None,
        }
    }

    pub(super) fn end_attempt(&mut self) {
        self.attempt = None;
    }

    fn query(
        &mut self,
        chat: ChatId,
        random_id: i64,
        media: &InputMedia,
        part: i32,
    ) -> Option<Vec<u8>> {
        let file = match media {
            InputMedia::UploadedPhoto(photo) if photo.video.is_none() => &photo.file,
            InputMedia::UploadedDocument(document) if document.thumb.is_none() => &document.file,
            _ => return None,
        };
        let (id, count) = match file {
            InputFile::InputFile(file) => (file.id, file.parts),
            InputFile::Big(file) => (file.id, file.parts),
            _ => return None,
        };
        if !(0..count).contains(&part) {
            return None;
        }
        if self.attempt.is_none() {
            let bytes = load_media(&message_media_cache_key(chat, random_id)).ok()??;
            if bytes.is_empty() || crangram_crypto::sha256(&bytes) != self.digest {
                return None;
            }
            self.attempt = Some(Attempt {
                bytes,
                requested: HashSet::new(),
            });
        }
        let attempt = self.attempt.as_mut()?;
        if !attempt.requested.insert(part) {
            return None;
        }
        upload_part_query(id, part, &attempt.bytes)
    }
}

pub(super) fn missing_part(error: &RpcErrorInfo) -> Option<i32> {
    let index = error
        .message
        .strip_prefix("FILE_PART_")?
        .strip_suffix("_MISSING")?;
    if error.code != 400 || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    index.parse().ok()
}

fn interrupted(c: &mut TelegramClient, random_id: i64, reason: String) {
    missing_receipt(c, random_id);
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::MESSAGES.union(DirtySlices::BANNER));
}

fn fail(c: &mut TelegramClient, chat: ChatId, random_id: i64) {
    mark_upload_failed(c, chat, random_id);
    c.status_banner = Some("The upload expired. Attach the file again.".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

pub(in crate::client) fn repair_missing_part(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    error: &RpcErrorInfo,
) -> bool {
    let Some(part) = missing_part(error) else {
        return false;
    };
    let Some(pending) = c
        .pending_random_ids
        .get_mut(&random_id)
        .filter(|p| p.chat == chat)
    else {
        return false;
    };
    let OutgoingState::Submitted(submission) = &mut pending.state else {
        return false;
    };
    let Submission::Upload(request, Some(source)) = submission.as_mut() else {
        return false;
    };
    if c.dialogs
        .get(&chat.stable_key())
        .is_some_and(|d| !d.can_post)
    {
        return false;
    }
    let Some(query) = source.query(chat, random_id, &request.media, part) else {
        fail(c, chat, random_id);
        return true;
    };
    match c.link.send_rpc_raw(&query) {
        Ok(id) => {
            c.pending_rpcs
                .insert(id, PendingRpc::RestoreUploadPart { chat, random_id });
        }
        Err(error) => interrupted(c, random_id, error.to_string()),
    }
    true
}

pub(in crate::client) fn part_saved(
    c: &mut TelegramClient,
    chat: ChatId,
    random_id: i64,
    ack: UploadAck,
) {
    // A delayed delivery update or dismissal may already have removed this send.
    let Some(pending) = c
        .pending_random_ids
        .get(&random_id)
        .filter(|p| p.chat == chat)
    else {
        return;
    };
    let Some(Submission::Upload(request, Some(source))) = pending.retry() else {
        return;
    };
    if source.attempt.is_none() {
        return;
    }
    if let Some(reason) = pending.target().topic_restriction(c) {
        interrupted(c, random_id, reason.into());
        return;
    }
    if ack == UploadAck::Rejected
        || c.dialogs
            .get(&chat.stable_key())
            .is_some_and(|d| !d.can_post)
    {
        fail(c, chat, random_id);
        return;
    }
    if let Err(reason) = super::quote::validate_media(c, chat, request) {
        mark_upload_failed(c, chat, random_id);
        c.status_banner = Some(reason.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    }
    let rpc = PendingRpc::SendMedia { chat, random_id };
    if let Err(reason) = tracked_rpc(&mut c.link, &mut c.pending_rpcs, request, rpc) {
        interrupted(c, random_id, reason);
    }
}
