//! A local interruption precedes submission. A Telegram queue item never has a local upload ID.

use super::{
    ChatId, DirtySlices, DraftTarget, PendingOutgoing, Submission, TelegramClient, paused,
};
use crate::{
    ScheduledAction, ScheduledUpload, SendDeliveryMode,
    client::{contact_policy, scheduled},
    storage::{self, outbox::document},
};

impl PendingOutgoing {
    fn interrupted_schedule(&self) -> Option<ScheduledUpload> {
        let row = self.schedule_row.as_deref()?;
        let Submission::RestoredDocument(file) = self.retry()? else {
            return None;
        };
        let (name, _, _) = document::metadata(row, None)?;
        Some(ScheduledUpload {
            random_id: row.id,
            topic_id: self.topic_id,
            file_name: name.into(),
            date: file.delivery.schedule_date()?,
            repeat: file.delivery.repeat(),
        })
    }
}

pub(in crate::client) fn interrupted_uploads(
    c: &TelegramClient,
    chat: ChatId,
    topic_id: Option<i32>,
) -> Vec<ScheduledUpload> {
    let mut rows: Vec<_> = c
        .pending_random_ids
        .values()
        .filter(|entry| entry.chat == chat && entry.topic_id == topic_id)
        .filter_map(PendingOutgoing::interrupted_schedule)
        .collect();
    rows.sort_by_key(|row| (row.date, row.random_id));
    rows
}

// Retire the local retry before sending the RPC. A lost reply must not offer
// another upload for something that may already be on the server.
fn retire(c: &mut TelegramClient, chat: ChatId, id: i64) -> Result<(), String> {
    if c.pending_random_ids
        .get(&id)
        .is_some_and(|p| p.schedule_row.is_some())
    {
        document::remove(&c.session, chat, id)
            .map_err(|_| "Could not clear this upload. Check device storage.")?;
        storage::discard_upload(&mut c.cached_media_keys, chat, id);
    }
    c.pending_random_ids.remove(&id);
    Ok(())
}

pub(super) fn finish(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i64,
    delivery: SendDeliveryMode,
    checkpoint: Option<document::Document>,
) -> bool {
    let result = scheduled::validate_single(c, chat, delivery)
        .map_err(str::to_owned)
        .and_then(|_| {
            if let Some(reason) = contact_policy::policy(c, chat).restriction() {
                return Err(reason);
            }
            retire(c, chat, id)
        });
    if let Err(reason) = result {
        // The last uploaded part can be replayed under the same file ID.
        // No message request has gone to Telegram.
        if let Some(file) = checkpoint
            && let Some(pending) = c.pending_random_ids.get_mut(&id)
        {
            let topic = pending.topic_id;
            pending.state =
                super::OutgoingState::Submitted(Box::new(Submission::RestoredDocument(file)));
            if c.outbox
                .as_ref()
                .is_some_and(|s| s.view.chat == chat && s.view.topic_id == topic)
            {
                let uploads = interrupted_uploads(c, chat, topic);
                if let Some(session) = &mut c.outbox {
                    let view = std::sync::Arc::make_mut(&mut session.view);
                    view.uploads = uploads;
                    view.upload_error = Some(reason.clone());
                    c.mark_dirty_slices(DirtySlices::SCHEDULED);
                }
            }
        } else {
            super::discard(c, id);
        }
        c.status_banner = Some(reason);
        c.mark_dirty_slices(DirtySlices::BANNER);
        return false;
    }
    true
}

pub(in crate::client) fn recover_upload(
    c: &mut TelegramClient,
    chat: ChatId,
    action: ScheduledAction,
) -> Result<(), String> {
    let (original, at) = match &action {
        ScheduledAction::ResumeUpload { original, at } => (original, *at),
        ScheduledAction::DiscardUpload(original) => (original, None),
        _ => return Ok(()),
    };
    let id = original.random_id;
    let Some(pending) = c.pending_random_ids.get(&id).filter(|p| {
        p.chat == chat
            && p.topic_id == c.topic_id()
            && p.interrupted_schedule().as_ref() == Some(original)
    }) else {
        return Err("This upload is no longer paused.".into());
    };
    if matches!(action, ScheduledAction::DiscardUpload(_)) {
        return retire(c, chat, id);
    }
    let (Some(row), Some(request)) = (pending.schedule_row.as_deref(), pending.retry()) else {
        return Err("This attachment is unavailable.".into());
    };
    let Submission::RestoredDocument(file) = request else {
        return Err("This attachment is unavailable.".into());
    };
    let mut next = *file;
    if let Some(at) = at {
        next.delivery = SendDeliveryMode::scheduled(at, original.repeat);
    }
    scheduled::validate_single(c, chat, next.delivery)?;
    if !c
        .dialogs
        .get(&chat.stable_key())
        .is_some_and(|d| d.can_post)
        || crate::updates::chat_protected(chat, &c.chats)
    {
        return Err("This chat no longer allows this upload.".into());
    }
    if let Some(reason) = contact_policy::policy(c, chat).restriction() {
        return Err(reason);
    }
    let target = DraftTarget {
        chat,
        topic_id: pending.topic_id,
    };
    let reply = match request.validate_quote(c, target, row)? {
        Some(verified) => verified.into_parts(c).0,
        None => target.reply_header(row.reply_to_id),
    };
    let bytes = super::pending_document(c, chat, id)
        .map_err(|_| "The original file is missing, unreadable or changed. Attach it again.")?
        .ok_or("The original file is unavailable.")?;
    let restart = paused::resume(c, target, row, &next, bytes, reply)?;
    if file.delivery != next.delivery {
        let saved = document::save(&c.session, target, row, &next, None)
            .and_then(|stored| storage::flush_store().map(|()| stored));
        if !matches!(saved, Ok(true)) {
            return Err("Could not save this delivery time. Check device storage.".into());
        }
    }
    restart.start(c, id)
}
