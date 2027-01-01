//! Only a user action may rebuild a cloud send after a process restart.

use super::{DraftTarget, OutgoingState, PendingOutgoing, Submission, TelegramClient, TextRequest};
use crate::{
    ChatMessage, DeliveryState, SendDeliveryMode,
    client::{effects_dice_emoji, messaging, send_as},
    storage::{self, outbox},
};

pub(in crate::client) fn load(c: &mut TelegramClient) {
    let restore = |queue| {
        outbox::edits::load(&c.session, queue).unwrap_or_else(|err| {
            log::warn!("failed to restore interrupted edits: {err}");
            Default::default()
        })
    };
    c.interrupted_edits = restore(outbox::edits::Queue::History);
    c.scheduled_edits = restore(outbox::edits::Queue::Scheduled);
    let entries = match outbox::load(&c.session) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("failed to restore pending messages: {err}");
            return;
        }
    };
    for outbox::Entry {
        target,
        random_id,
        date,
        parent,
        body,
        content,
    } in entries
    {
        if c.pending_random_ids.contains_key(&random_id) {
            continue;
        }
        let chat = target.chat;
        let mut row = messaging::local_text(c, chat, random_id, date, body, parent, None);
        row.delivery = DeliveryState::Unconfirmed;
        let submission = match content {
            outbox::Content::Text(options) => {
                if let Some(effect) = options.effect {
                    effects_dice_emoji::record_message_effect(c, chat, random_id, effect);
                }
                row.reply_preview = super::quote::restored_link(c, options.quote);
                Submission::Restored(options)
            }
            outbox::Content::Document(file, mut attachment) => {
                if matches!(file.stage, outbox::document::Stage::Scheduling) {
                    // A process exit after dispatch leaves delivery uncertain. Never retry this send.
                    if let Err(err) = outbox::document::remove(&c.session, chat, random_id) {
                        log::warn!("failed to retire scheduled upload: {err}");
                    }
                    storage::discard_upload(&mut c.cached_media_keys, chat, random_id);
                    c.status_banner = Some(super::scheduled_upload::UNCERTAIN.into());
                    continue;
                }
                row.reply_preview = super::quote::restored_link(c, file.quote);
                if matches!(file.stage, outbox::document::Stage::Uploading { .. }) {
                    row.delivery = DeliveryState::UploadPaused;
                }
                if let Some(downloaded) = attachment.local_upload_downloaded_mut() {
                    *downloaded = c.cached_media_keys.contains(&storage::media_blob_key(
                        &storage::message_media_cache_key(chat, random_id),
                    ));
                }
                row.attachment = Some(attachment);
                Submission::RestoredDocument(file)
            }
        };
        let schedule_row = if matches!(&submission, Submission::RestoredDocument(file) if file.delivery.schedule_date().is_some())
        {
            Some(Box::new(row))
        } else {
            c.messages.entry(chat.stable_key()).or_default().push(row);
            None
        };
        c.pending_random_ids.insert(
            random_id,
            PendingOutgoing {
                chat,
                topic_id: target.topic_id,
                schedule_row,
                state: OutgoingState::Submitted(Box::new(submission)),
            },
        );
    }
}

pub(super) fn restored_request(
    c: &TelegramClient,
    target: DraftTarget,
    row: &ChatMessage,
    options: &outbox::Options,
    reply: Option<crangram_tl::api::enums::InputReplyTo>,
) -> Result<TextRequest, String> {
    let chat = target.chat;
    let peer = c
        .input_peer_for(chat)
        .ok_or("Open this chat again to refresh its details.")?;
    let sender = send_as::input_peer_for(c, chat);
    if sender
        .as_ref()
        .and_then(|peer| crate::updates::input_peer_to_chat_id(peer, c.session.user_id))
        != options.send_as
    {
        return Err("Select the original sender to retry this message.".into());
    }
    effects_dice_emoji::validate_media_effect(c, chat, options.effect)?;
    let entities = crate::rich_text::encode_entities_with_users(&row.text, &row.entities, |uid| {
        c.input_user_for(uid)
    });
    let mode = if options.silent {
        SendDeliveryMode::Silent
    } else {
        SendDeliveryMode::Normal
    };
    let mut request =
        messaging::text_request(peer, row.text.clone(), entities, reply, row.id, mode);
    request.clear_draft = false;
    request.send_as = sender;
    request.effect = options.effect;
    Ok(TextRequest::new(request, options.preview.clone()))
}

fn forget_saved(session: &storage::SessionRecord, id: i64, pending: &PendingOutgoing) {
    let result = match pending.retry() {
        Some(Submission::Text(..) | Submission::Restored(_)) => outbox::remove(session, id),
        None if matches!(
            pending.state,
            OutgoingState::Uploading {
                checkpoint: Some(_),
                ..
            }
        ) =>
        {
            outbox::document::remove(session, pending.chat, id)
        }
        Some(Submission::RestoredDocument(_)) => {
            outbox::document::remove(session, pending.chat, id)
        }
        Some(Submission::Upload(_, Some(source))) if source.persisted => {
            outbox::document::remove(session, pending.chat, id)
        }
        _ => return,
    };
    if let Err(err) = result {
        log::warn!("failed to clear pending message: {err}");
    }
}

pub(in crate::client) fn discard(c: &mut TelegramClient, id: i64) -> Option<PendingOutgoing> {
    let pending = c.pending_random_ids.remove(&id)?;
    forget_saved(&c.session, id, &pending);
    if pending.schedule_row.is_some() {
        storage::discard_upload(&mut c.cached_media_keys, pending.chat, id);
    }
    Some(pending)
}

pub(in crate::client) fn forget(
    c: &mut TelegramClient,
    deleted: impl Fn(i64, &PendingOutgoing) -> bool,
) {
    c.pending_random_ids.retain(|&id, pending| {
        if deleted(id, pending) {
            forget_saved(&c.session, id, pending);
            if pending.schedule_row.is_some() {
                storage::discard_upload(&mut c.cached_media_keys, pending.chat, id);
            }
            false
        } else {
            true
        }
    });
}
