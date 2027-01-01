//! Keep cloud document uploads separate from sends awaiting a receipt.

use crangram_tl::TlSerialize;

use super::{DraftTarget, OutgoingState, TelegramClient};
use crate::{
    ChatMessage, DirtySlices, SendDeliveryMode,
    client::send_as,
    media::{NewUpload, UploadPayload},
    storage::outbox::document::{self, Document, Kind, Stage},
};

pub(in crate::client) fn checkpoint(c: &mut TelegramClient, job_id: u64) {
    let Some((payload, position)) = c.media.upload_position(job_id) else {
        return;
    };
    let (chat, random_id, reply_to, kind) = match payload {
        UploadPayload::CloudDocument {
            chat,
            random_id,
            reply_to,
            kind,
            ttl_seconds: None,
            is_round_video: false,
            ..
        } => (chat, random_id, reply_to, Kind::Document(*kind)),
        UploadPayload::CloudPhoto {
            chat,
            random_id,
            reply_to,
            ttl_seconds: None,
            ..
        } => (chat, random_id, reply_to, Kind::Photo),
        _ => return,
    };
    let Some(pending) = c
        .pending_random_ids
        .get(random_id)
        .filter(|p| p.chat == *chat)
    else {
        return;
    };
    let OutgoingState::Uploading {
        delivery,
        digest: Some(digest),
        checkpointed,
        ref original,
    } = pending.state
    else {
        return;
    };
    let target = DraftTarget {
        chat: *chat,
        topic_id: pending.topic_id,
    };
    let Some(row) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|rows| rows.iter().find(|row| row.id == *random_id && row.outgoing))
    else {
        return;
    };
    // Store only requests the outbox can reconstruct without changing their meaning.
    if !checkpointed
        && (position.acknowledged != 0
            || delivery.schedule_date().is_some()
            || row.protected
            || row.ttl_seconds > 0
            || document::metadata(row, original.as_deref()).is_none()
            || send_as::input_peer_for(c, *chat).is_some()
            || reply_to.as_ref().map(TlSerialize::to_bytes)
                != target
                    .reply_header(row.reply_to_id)
                    .as_ref()
                    .map(TlSerialize::to_bytes))
    {
        return;
    }
    let file = Document {
        stage: Stage::Uploading {
            acknowledged: position.acknowledged,
        },
        file_id: position.file_id,
        kind,
        digest,
        silent: delivery == SendDeliveryMode::Silent,
    };
    match document::save(&c.session, target, row, &file, original.as_deref()) {
        Ok(true) if !checkpointed => {
            if let Some(pending) = c.pending_random_ids.get_mut(random_id)
                && let OutgoingState::Uploading { checkpointed, .. } = &mut pending.state
            {
                *checkpointed = true;
            }
        }
        Err(err) => {
            log::warn!("failed to save upload progress: {err}");
            if !checkpointed {
                c.status_banner = Some("This upload cannot be recovered after restart.".into());
                c.mark_dirty_slices(DirtySlices::BANNER);
            }
        }
        _ => {}
    }
}

pub(super) fn resume(
    c: &TelegramClient,
    target: DraftTarget,
    row: &ChatMessage,
    file: &Document,
    bytes: Vec<u8>,
) -> Result<NewUpload, &'static str> {
    if !c.link.is_ready() {
        return Err("Reconnect to resume this upload.");
    }
    if c.input_peer_for(target.chat).is_none() {
        return Err("Open this chat again to refresh its details.");
    }
    if send_as::input_peer_for(c, target.chat).is_some() {
        return Err("Select the original sender to resume this upload.");
    }
    let Some((file_name, mime_type, _)) = document::metadata(row, None) else {
        return Err("The pending document is unavailable.");
    };
    Ok(NewUpload {
        file_name: file_name.to_owned(),
        bytes,
        payload: match file.kind {
            Kind::Photo => UploadPayload::CloudPhoto {
                chat: target.chat,
                caption: row.text.clone(),
                reply_to: target.reply_header(row.reply_to_id),
                random_id: row.id,
                ttl_seconds: None,
            },
            Kind::Document(kind) => UploadPayload::CloudDocument {
                kind,
                chat: target.chat,
                file_name: file_name.to_owned(),
                mime_type: mime_type.to_owned(),
                caption: row.text.clone(),
                reply_to: target.reply_header(row.reply_to_id),
                random_id: row.id,
                ttl_seconds: None,
                is_round_video: false,
            },
        },
    })
}
