//! Server deletions and the inclusive cutoff for inaccessible channel history.

use std::{collections::HashSet, sync::Arc};

use super::{TelegramClient, history_cleanup};
use crate::ChatId;

pub(super) fn messages(c: &mut TelegramClient, channel: Option<i64>, ids: &[i32]) {
    let ids: HashSet<_> = ids.iter().copied().map(i64::from).collect();
    if let Some(channel) = channel {
        super::discussion::remember_deleted(c, channel, ids.iter().copied());
    }
    withdraw(c, channel, |id| ids.contains(&id));
}

pub(super) fn hide_history(c: &mut TelegramClient, channel: i64, through: i32) {
    if through <= 0
        || c.hidden_through
            .get(&channel)
            .is_some_and(|old| *old >= through)
    {
        return;
    }
    c.hidden_through.insert(channel, through);
    // Channels can have millions of hidden IDs. Visit only local entries.
    withdraw(c, Some(channel), |id| {
        (1..=i64::from(through)).contains(&id)
    });
}

fn withdraw(c: &mut TelegramClient, channel: Option<i64>, removed: impl Fn(i64) -> bool) {
    let scope = channel.map(ChatId::Channel);
    let in_scope = |key: i64| match scope {
        Some(chat) => key == chat.stable_key(),
        None => key > -ChatId::CHANNEL_OFFSET && key < ChatId::Secret(i32::MIN).stable_key(),
    };
    let matches = |key: i64, id: i64| in_scope(key) && removed(id);
    let deleted = |chat: ChatId, id| matches(chat.stable_key(), id);

    super::notifications::cancel_deleted(c, deleted);
    c.posted_alerts
        .forget_actions(|chat, id, _| deleted(chat, id));
    c.posted_alerts.forget(|chat, id, _| deleted(chat, id));
    super::device_locations::forget(c, |key, id, _| matches(key, id));
    super::checkout::deleted(c, channel, &removed);
    super::draft_reply::forget_matching(c, |key, reply| matches(key, reply.id()));
    super::interrupted_edits::forget(c, |chat, id, _| deleted(chat, id));
    super::downloads::restore::forget(c, deleted);
    super::pinned::prune_matching(c, matches);
    c.covered_messages
        .retain(|&(chat, id), _| !deleted(chat, id));
    c.transcribe_translate.evict_matching(deleted);
    if let Some(channel) = channel {
        super::discussion::on_delete(c, channel, &removed);
    } else {
        super::ephemeral_media::withdraw(c, &removed);
    }

    if let Some(info) = &mut c.chat_info {
        info.shared_items
            .retain(|item| !deleted(info.chat, item.message_id));
    }
    if let Some(chat) = c.active_chat.filter(|chat| in_scope(chat.stable_key()))
        && let Some(search) = &mut c.in_chat_search
    {
        let before = search.hits.len();
        Arc::make_mut(&mut search.hits).retain(|hit| !deleted(chat, hit.message_id));
        search.total_count = search
            .total_count
            .saturating_sub((before - search.hits.len()) as u32);
    }
    if c.dialog_search
        .hits
        .iter()
        .any(|hit| deleted(hit.dialog.id, hit.message_id))
    {
        Arc::make_mut(&mut c.dialog_search.hits)
            .retain(|hit| !deleted(hit.dialog.id, hit.message_id));
    }

    let affected: HashSet<_> = c
        .message_media_ids
        .keys()
        .chain(c.pending_photos.keys())
        .chain(c.pending_doc_downloads.keys())
        .copied()
        .filter(|&(key, id)| matches(key, id))
        .collect();
    for (key, id) in affected {
        let chat = scope.unwrap_or_else(|| {
            if key > 0 {
                ChatId::User(key)
            } else {
                ChatId::Group(-key)
            }
        });
        super::sync::invalidate_replaced_media(c, chat, id, None);
        c.message_media_ids.remove(&(key, id));
        c.pending_photos.remove(&(key, id));
        c.pending_doc_downloads.remove(&(key, id));
    }
    let mut changed = Vec::new();
    for (&key, list) in &mut c.messages {
        if in_scope(key) {
            let before = list.len();
            list.retain(|msg| !history_cleanup::is_cloud_row(msg) || !removed(msg.id));
            if list.len() != before {
                changed.push(key);
            }
        }
    }
    for key in changed {
        history_cleanup::refresh_cloud_dialog_preview(c, key);
    }
    c.mark_dirty();
}
