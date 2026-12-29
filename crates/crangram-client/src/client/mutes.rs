//! Telegram mute deadlines. An absent topic setting inherits the dialog.

use std::collections::HashMap;

use crangram_tl::api::{enums, functions, types};

use super::TelegramClient;
use crate::{ChatId, DirtySlices, updates::peer_to_chat_id};

#[derive(Default)]
pub(super) struct Mutes {
    deadlines: HashMap<(ChatId, Option<i32>), i32>,
    // Telegram replaces these flags together. Keep unrelated topic preferences intact.
    preferences: HashMap<(ChatId, i32), types::InputPeerNotifySettings>,
    next_expiry: Option<i32>,
}

impl Mutes {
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

    fn observe_topic(&mut self, chat: ChatId, id: i32, value: &types::PeerNotifySettings) {
        self.set(chat, Some(id), value.mute_until);
        let preferences = types::InputPeerNotifySettings {
            show_previews: value.show_previews,
            silent: value.silent,
            mute_until: None,
            sound: value.other_sound.clone(),
            stories_muted: value.stories_muted,
            stories_hide_sender: value.stories_hide_sender,
            stories_sound: value.stories_other_sound.clone(),
        };
        if preferences == defaults() {
            self.preferences.remove(&(chat, id));
        } else {
            self.preferences.insert((chat, id), preferences);
        }
    }

    pub(super) fn topic_request(
        &self,
        chat: ChatId,
        id: i32,
        peer: enums::InputPeer,
        until: Option<i32>,
    ) -> functions::account::UpdateNotifySettings {
        let mut settings = self
            .preferences
            .get(&(chat, id))
            .cloned()
            .unwrap_or_else(defaults);
        settings.mute_until = until;
        functions::account::UpdateNotifySettings {
            peer: enums::InputNotifyPeer::InputNotifyForumTopic(types::InputNotifyForumTopic {
                peer,
                top_msg_id: id,
            }),
            settings,
        }
    }

    pub(super) fn observe_topics(&mut self, topics: &[enums::ForumTopic]) {
        for topic in topics {
            if let enums::ForumTopic::ForumTopic(topic) = topic
                && !topic.short
            {
                self.observe_topic(
                    peer_to_chat_id(&topic.peer),
                    topic.id,
                    &topic.notify_settings,
                );
            }
        }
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

    pub(super) fn has_due_expiry(&self, now: i32) -> bool {
        self.next_expiry.is_some_and(|deadline| deadline <= now)
    }

    pub(super) fn prune_expired(&mut self, now: i32) -> (bool, bool) {
        let mut dialog_expired = false;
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

pub(super) fn tick_expired(c: &mut TelegramClient, now: i32) {
    if !c.mutes.has_due_expiry(now) {
        return;
    }
    let (mut dialogs_changed, topics_changed) = c.mutes.prune_expired(now);
    for dialog in c.dialogs.values_mut() {
        let muted = c.mutes.muted(dialog.id, None, now);
        if dialog.muted != muted {
            dialog.muted = muted;
            dialogs_changed = true;
        }
    }
    if c.cached_snapshot
        .dialog_snooze_deadlines
        .iter()
        .any(|d| d.mute_until <= now)
    {
        dialogs_changed = true;
    }
    if dialogs_changed {
        super::sync::recompute_folder_unreads(c);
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
            c.mutes.observe_topic(
                peer_to_chat_id(&peer.peer),
                peer.top_msg_id,
                &update.notify_settings,
            );
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        _ => {}
    }
    super::notify_settings::on_live_notify_update(c, update, now);
}

pub(super) fn request(
    peer: enums::InputNotifyPeer,
    until: i32,
) -> functions::account::UpdateNotifySettings {
    functions::account::UpdateNotifySettings {
        peer,
        settings: types::InputPeerNotifySettings {
            mute_until: Some(until),
            ..defaults()
        },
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
