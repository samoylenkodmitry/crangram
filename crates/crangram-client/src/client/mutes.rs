//! Telegram mute deadlines. An absent topic setting inherits the dialog.

use std::collections::{HashMap, HashSet};

use crangram_tl::api::{enums, functions, types};

use super::{
    TelegramClient,
    notify_settings::{AlertKind, configured_sound, decode_sound, encode_sound},
};
use crate::{ChatId, DirtySlices, notify_settings::TopicAlerts, updates::peer_to_chat_id};

#[derive(Default)]
pub(super) struct Mutes {
    deadlines: HashMap<(ChatId, Option<i32>), i32>,
    next_expiry: Option<i32>,
    // A default can mute thousands of dialogs without a per-dialog deadline.
    category_expiry: Option<i32>,
    // Inherited settings carry no override. Remember the completed read separately.
    known_topics: HashSet<(ChatId, i32)>,
}

impl Mutes {
    pub(super) fn invalidate_topics(&mut self) {
        self.known_topics.clear();
    }

    pub(super) fn topic_known(&self, chat: ChatId, id: i32) -> bool {
        self.known_topics.contains(&(chat, id))
    }

    pub(super) fn set(&mut self, chat: ChatId, topic: Option<i32>, until: Option<i32>) {
        let key = (chat, topic);
        if let Some(until) = until {
            self.deadlines.insert(key, until);
        } else {
            self.deadlines.remove(&key);
        }
        self.recompute_next_expiry();
    }

    pub(super) fn has_override(&self, chat: ChatId, topic_id: i32) -> bool {
        self.deadlines.contains_key(&(chat, Some(topic_id)))
    }

    pub(super) fn topic_deadline(&self, chat: ChatId, topic_id: i32) -> Option<i32> {
        self.deadlines.get(&(chat, Some(topic_id))).copied()
    }

    pub(super) fn dialog_deadline(&self, chat: ChatId) -> Option<i32> {
        self.deadlines.get(&(chat, None)).copied()
    }

    pub(super) fn muted(&self, chat: ChatId, topic: Option<i32>, now: i32) -> bool {
        topic
            .and_then(|id| self.deadlines.get(&(chat, Some(id))))
            .or_else(|| self.deadlines.get(&(chat, None)))
            .is_some_and(|&until| until > now)
    }

    pub(super) fn active_dialog_deadlines(&self, now: i32) -> Vec<crate::DialogSnoozeDeadline> {
        let mut list: Vec<_> = self
            .deadlines
            .iter()
            .filter_map(|(&(chat, topic), &mute_until)| {
                (topic.is_none() && mute_until > now)
                    .then_some(crate::DialogSnoozeDeadline { chat, mute_until })
            })
            .collect();
        list.sort_by_key(|d| d.chat.stable_key());
        list
    }

    pub(super) fn schedule_categories(&mut self, deadlines: impl Iterator<Item = i32>, now: i32) {
        self.category_expiry = deadlines.filter(|&at| at > now && at < i32::MAX).min();
    }

    pub(super) fn next_expiry(&self) -> Option<u64> {
        self.next_expiry
            .into_iter()
            .chain(self.category_expiry)
            .min()
            .map(|at| at.max(0) as u64)
    }

    pub(super) fn has_due_expiry(&self, now: i32) -> bool {
        self.next_expiry()
            .is_some_and(|deadline| deadline <= now.max(0) as u64)
    }

    pub(super) fn prune_expired(&mut self, now: i32) -> (bool, bool) {
        let mut dialog_expired = self.category_expiry.take_if(|time| *time <= now).is_some();
        let mut topic_expired = false;
        self.deadlines.retain(|&(_, topic), until| {
            if topic.is_none() {
                if *until <= now {
                    if *until > 0 {
                        dialog_expired = true;
                    }
                    return false;
                }
            } else if *until > 0 && *until <= now {
                *until = 0;
                topic_expired = true;
            }
            true
        });
        self.recompute_next_expiry();
        (dialog_expired, topic_expired)
    }

    fn recompute_next_expiry(&mut self) {
        self.next_expiry = self
            .deadlines
            .values()
            .copied()
            .filter(|&until| until > 0 && until < i32::MAX)
            .min();
    }
}

pub(super) fn observe_topics(c: &mut TelegramClient, topics: &[enums::ForumTopic]) {
    for topic in topics {
        if let enums::ForumTopic::ForumTopic(topic) = topic
            && !topic.short
        {
            observe_topic(
                c,
                peer_to_chat_id(&topic.peer),
                topic.id,
                &topic.notify_settings,
            );
        }
    }
}

pub(super) fn observe_topic(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i32,
    value: &types::PeerNotifySettings,
) {
    c.mutes.set(chat, Some(id), value.mute_until);
    super::ringtone_files::observe_settings(c, value);
    record_alerts(
        c,
        chat,
        id,
        TopicAlerts {
            show_previews: value.show_previews,
            silent: value.silent,
            sound: configured_sound(value, AlertKind::Message).map(decode_sound),
            stories_muted: value.stories_muted,
            stories_hide_sender: value.stories_hide_sender,
            stories_sound: configured_sound(value, AlertKind::Story).map(decode_sound),
        },
    );
}

pub(super) fn record_alerts(c: &mut TelegramClient, chat: ChatId, id: i32, alerts: TopicAlerts) {
    let key = (chat, id);
    let topics = &mut c.notify_settings.topic_alerts;
    let clear = alerts == TopicAlerts::default();
    if topics.get(&key) != Some(&alerts) && (!clear || topics.contains_key(&key)) {
        if clear {
            std::sync::Arc::make_mut(topics).remove(&key);
        } else {
            std::sync::Arc::make_mut(topics).insert(key, alerts);
        }
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
    if c.mutes.known_topics.insert(key) {
        super::notifications::topic::observed(c, chat, id);
    }
}

// Telegram replaces the whole topic record. A change to one option must
// retain every other option, including the deadline for a temporary mute.
pub(super) fn topic_peer(peer: enums::InputPeer, id: i32) -> enums::InputNotifyPeer {
    enums::InputNotifyPeer::InputNotifyForumTopic(types::InputNotifyForumTopic {
        peer,
        top_msg_id: id,
    })
}

pub(super) fn topic_request(
    c: &TelegramClient,
    chat: ChatId,
    id: i32,
    peer: enums::InputPeer,
    until: Option<i32>,
    replacement: Option<&TopicAlerts>,
) -> functions::account::UpdateNotifySettings {
    let mut settings = defaults();
    if let Some(alerts) = replacement.or_else(|| c.notify_settings.topic_alerts.get(&(chat, id))) {
        settings.show_previews = alerts.show_previews;
        settings.silent = alerts.silent;
        settings.sound = alerts.sound.as_ref().map(encode_sound);
        settings.stories_muted = alerts.stories_muted;
        settings.stories_hide_sender = alerts.stories_hide_sender;
        settings.stories_sound = alerts.stories_sound.as_ref().map(encode_sound);
    }
    settings.mute_until = until;
    functions::account::UpdateNotifySettings {
        peer: topic_peer(peer, id),
        settings,
    }
}

pub(super) fn tick_expired(c: &mut TelegramClient, now: i32) {
    if !c.mutes.has_due_expiry(now) {
        return;
    }
    let (dialogs_changed, topics_changed) = c.mutes.prune_expired(now);
    if dialogs_changed {
        // A chat can still be silent after its timer ends.
        super::notify_settings::sync_dialog_muted_states(c, now);
        c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
    } else if topics_changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn on_update(c: &mut TelegramClient, update: &types::UpdateNotifySettings, now: i32) {
    let until = update.notify_settings.mute_until;
    match &update.peer {
        enums::NotifyPeer::NotifyPeer(peer) => {
            let chat = peer_to_chat_id(&peer.peer);
            c.mutes.set(chat, None, until);
        }
        enums::NotifyPeer::NotifyForumTopic(peer) => {
            let key = (peer_to_chat_id(&peer.peer), peer.top_msg_id);
            // A newer server preference supersedes an outstanding local change.
            let mut confirmed = None;
            c.pending_rpcs.retain(|_, rpc| {
                if let super::PendingRpc::TopicAction(request) = rpc
                    && request.changes_alerts(Some(key))
                {
                    confirmed = request.confirmed_mute(until);
                    return false;
                }
                true
            });
            if let Some(link) = confirmed {
                c.posted_alerts.dismiss(link);
            }
            observe_topic(c, key.0, key.1, &update.notify_settings);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        _ => {}
    }
    super::notify_settings::on_live_notify_update(c, update, now);
}

pub(super) fn request(
    c: &TelegramClient,
    chat: ChatId,
    peer: enums::InputNotifyPeer,
    until: i32,
) -> functions::account::UpdateNotifySettings {
    functions::account::UpdateNotifySettings {
        peer,
        settings: super::notify_settings::build_quick_mute_settings(c, chat, until),
    }
}

fn defaults() -> types::InputPeerNotifySettings {
    types::InputPeerNotifySettings {
        show_previews: None,
        silent: None,
        mute_until: None,
        sound: None,
        stories_muted: None,
        stories_hide_sender: None,
        stories_sound: None,
    }
}
