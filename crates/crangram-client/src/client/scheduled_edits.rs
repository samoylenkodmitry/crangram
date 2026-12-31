//! A scheduled edit stays local until the queue shows an authoritative revision.
use std::sync::Arc;

use crangram_tl::api::enums;

use super::TelegramClient;
use crate::{
    ChatId, DirtySlices, LinkPreview, ScheduledId, ScheduledMessage, ScheduledRecovery,
    storage::outbox::edits::{self, Edit},
    updates::{chat_protected, peer_to_chat_id},
};

fn persist(c: &mut TelegramClient) {
    if let Err(err) = edits::save(&c.session, edits::Queue::Scheduled, &c.scheduled_edits) {
        log::warn!("scheduled edit storage: {err}");
        c.status_banner = Some("Could not save local changes to scheduled messages.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

pub(super) fn forget(c: &mut TelegramClient, mut remove: impl FnMut(ChatId, i64) -> bool) {
    let count = c.scheduled_edits.len();
    c.scheduled_edits.retain(|&(chat, id), _| !remove(chat, id));
    if c.scheduled_edits.len() != count {
        persist(c);
    }
}

pub(super) fn prepare(
    row: &ScheduledMessage,
    text: &str,
    spans: &[crate::TextSpan],
) -> Option<Edit> {
    let body = row.body.as_ref()?;
    let revision = body.revision?;
    Some(Edit {
        date: row.date.wire_date(),
        original: revision.identify(&body.text, &body.entities),
        submitted: revision.identify(text, spans),
        text: text.into(),
        preview: LinkPreview::Automatic,
    })
}

pub(super) fn remember(c: &mut TelegramClient, chat: ChatId, id: ScheduledId, edit: Edit) {
    c.scheduled_edits.insert((chat, i64::from(id.0)), edit);
    persist(c);
}

pub(super) fn discard(c: &mut TelegramClient, chat: ChatId, id: ScheduledId) {
    forget(c, |owner, key| owner == chat && key == i64::from(id.0));
    if let Some(s) = &mut c.outbox
        && let Some(body) = Arc::make_mut(&mut s.view)
            .messages
            .iter_mut()
            .find(|m| m.id == id)
            .and_then(|m| m.body.as_mut())
    {
        body.recovery = None;
        c.mark_dirty_slices(DirtySlices::SCHEDULED);
    }
}

fn review(row: &ScheduledMessage, edit: &Edit) -> Option<ScheduledRecovery> {
    let body = row.body.as_ref()?;
    let current = body.revision?.identify(&body.text, &body.entities);
    if current == edit.submitted {
        return None;
    }
    let text = Arc::clone(&edit.text);
    Some(if current == edit.original {
        ScheduledRecovery::Resume(text)
    } else {
        ScheduledRecovery::Changed(text)
    })
}

pub(super) enum Coverage {
    Complete,
    Partial,
}

pub(super) fn reconcile(c: &mut TelegramClient, coverage: Coverage) {
    if c.scheduled_edits.is_empty() {
        return;
    }
    let Some(session) = &mut c.outbox else { return };
    let view = Arc::make_mut(&mut session.view);
    let chat = view.chat;
    let protected = chat_protected(chat, &c.chats);
    let before = c.scheduled_edits.len();
    c.scheduled_edits.retain(|&(owner, id), edit| {
        if chat != owner {
            return true;
        }
        let Some(row) = view.messages.iter_mut().find(|m| i64::from(m.id.0) == id) else {
            // An absent entry may belong to a different topic or an unloaded page.
            return matches!(coverage, Coverage::Partial) || view.topic_id.is_some();
        };
        let pending = if protected { None } else { review(row, edit) };
        let keep = pending.is_some();
        if let Some(body) = row.body.as_mut() {
            body.recovery = pending;
        }
        keep
    });
    if before != c.scheduled_edits.len() {
        persist(c);
    }
}

pub(super) fn on_update(c: &mut TelegramClient, update: &enums::Update) {
    if c.scheduled_edits.is_empty() {
        return;
    }
    match update {
        enums::Update::DeleteScheduledMessages(u) => {
            let chat = peer_to_chat_id(&u.peer);
            forget(c, |owner, id| {
                owner == chat && u.messages.iter().any(|&deleted| i64::from(deleted) == id)
            });
        }
        enums::Update::NewScheduledMessage(u) => {
            let enums::Message::Message(msg) = &u.message else {
                return;
            };
            let chat = peer_to_chat_id(&msg.peer_id);
            let key = (chat, i64::from(msg.id));
            if let Some(edit) = c.scheduled_edits.get(&key)
                && (chat_protected(chat, &c.chats)
                    || ScheduledMessage::from_message(chat, &u.message)
                        .and_then(|row| review(&row, edit))
                        .is_none())
            {
                c.scheduled_edits.remove(&key);
                persist(c);
            }
        }
        _ => {}
    }
}
