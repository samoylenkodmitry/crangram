//! A paused upload belongs to the original topic. Only an explicit failure permits replay.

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

pub(in crate::client) const UNCERTAIN: &str =
    "Telegram did not confirm the attachment. Check scheduled messages before retrying.";

pub(in crate::client) fn retire_request(c: &mut TelegramClient, id: i64) {
    if c.pending_random_ids
        .get(&id)
        .is_some_and(PendingOutgoing::is_scheduled_upload)
    {
        super::discard(c, id);
    }
}

fn save_file(c: &TelegramClient, id: i64, file: &document::Document) -> Result<(), String> {
    let pending = c
        .pending_random_ids
        .get(&id)
        .ok_or("This upload was removed.")?;
    let row = pending
        .schedule_row
        .as_deref()
        .ok_or("This attachment is unavailable.")?;
    let target = DraftTarget {
        chat: pending.chat,
        topic_id: pending.topic_id,
    };
    let saved = document::save(&c.session, target, row, file, None).and_then(|stored| {
        // Incremental progress normally uses the write cache. A pause must survive restart.
        if matches!(file.stage, document::Stage::Uploading { acknowledged } if acknowledged > 0) {
            storage::flush_store()?;
        }
        Ok(stored)
    });
    if matches!(saved, Ok(true)) {
        Ok(())
    } else {
        Err("Could not save the upload. Check device storage.".into())
    }
}

pub(super) fn submit(
    c: &mut TelegramClient,
    target: DraftTarget,
    request: crangram_tl::api::functions::messages::SendMedia,
    delivery: SendDeliveryMode,
    checkpoint: Option<document::Document>,
) {
    let id = request.random_id;
    let result = (|| {
        if let Some(reason) = contact_policy::policy(c, target.chat).restriction() {
            return Err(reason);
        }
        if let Some(mut file) = checkpoint {
            // Keep the source pinned, but disable replay across a crash before sending.
            file.stage = document::Stage::Scheduling;
            save_file(c, id, &file)?;
        }
        scheduled::send_attachment(c, target, request, delivery)
    })();
    if let Err(reason) = result {
        pause(c, id, reason);
    }
}

pub(in crate::client) fn on_error(
    c: &mut TelegramClient,
    request: scheduled::Submission,
    error: &crangram_mtproto::RpcErrorInfo,
) {
    // A duplicate random ID can mean Telegram already accepted the file.
    // Unknown and server errors leave the result uncertain too.
    if matches!(error.code, 400 | 403 | 406 | 420) && error.message != "RANDOM_ID_DUPLICATE" {
        let mut reason = crate::updates::format_rpc_error(error);
        if let Some(part) = super::parts::missing_part(error)
            && let Some(pending) = c.pending_random_ids.get_mut(&request.random_id)
            && let super::OutgoingState::Uploading {
                checkpoint: Some(file),
                ..
            } = &mut pending.state
            && let document::Stage::Uploading { acknowledged } = &mut file.stage
        {
            *acknowledged = (*acknowledged).min(part);
            reason = "Telegram needs part of the file again.".into();
        }
        pause(c, request.random_id, reason);
    } else {
        retire_request(c, request.random_id);
        c.status_banner = Some(UNCERTAIN.into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(in crate::client) fn pause(c: &mut TelegramClient, id: i64, mut reason: String) {
    let checkpoint = c
        .pending_random_ids
        .get(&id)
        .and_then(|pending| match pending.state {
            super::OutgoingState::Uploading {
                checkpoint,
                delivery,
                ..
            } if delivery.schedule_date().is_some() => {
                checkpoint.map(|file| (pending.chat, pending.topic_id, file))
            }
            _ => None,
        });
    if let Some((chat, topic, file)) = checkpoint {
        if save_file(c, id, &file).is_ok() {
            reason.push_str(if chat.is_saved_messages(c.session.user_id) {
                " Resume the upload in Reminders."
            } else {
                " Resume the upload in Scheduled Messages."
            });
        } else {
            reason.push_str(" Resume before closing the app. Device storage is unavailable.");
        }
        if let Some(pending) = c.pending_random_ids.get_mut(&id) {
            pending.state =
                super::OutgoingState::Submitted(Box::new(Submission::RestoredDocument(file)));
        }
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
        retire_request(c, id);
    }
    c.status_banner = Some(reason);
    c.mark_dirty_slices(DirtySlices::BANNER);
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
        document::remove(&c.session, chat, id)
            .map_err(|_| "Could not clear this upload. Check device storage.")?;
        storage::discard_upload(&mut c.cached_media_keys, chat, id);
        c.pending_random_ids.remove(&id);
        return Ok(());
    }
    if let Some(reason) = pending.target().topic_restriction(c) {
        return Err(reason.into());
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
        save_file(c, id, &next)?;
    }
    restart.start(c, id)
}
