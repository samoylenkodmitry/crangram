//! Telegram mute deadlines. An absent topic setting inherits the dialog.

use std::collections::HashMap;

use crangram_tl::api::{enums, functions, types};

use super::{TelegramClient, sync};
use crate::{ChatId, DirtySlices, updates::peer_to_chat_id};

#[derive(Default)]
pub(super) struct Mutes {
    deadlines: HashMap<(ChatId, Option<i32>), i32>,
}

impl Mutes {
    pub(super) fn set(&mut self, chat: ChatId, topic: Option<i32>, until: Option<i32>) {
        let key = (chat, topic);
        if let Some(until) = until {
            self.deadlines.insert(key, until);
        } else {
            self.deadlines.remove(&key);
        }
    }

    pub(super) fn observe_topics(&mut self, topics: &[enums::ForumTopic]) {
        for topic in topics {
            if let enums::ForumTopic::ForumTopic(topic) = topic
                && !topic.short
            {
                self.set(
                    peer_to_chat_id(&topic.peer),
                    Some(topic.id),
                    topic.notify_settings.mute_until,
                );
            }
        }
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
}

pub(super) fn on_update(c: &mut TelegramClient, update: &types::UpdateNotifySettings, now: i32) {
    let until = update.notify_settings.mute_until;
    match &update.peer {
        enums::NotifyPeer::NotifyPeer(peer) => {
            let chat = peer_to_chat_id(&peer.peer);
            c.mutes.set(chat, None, until);
            if let Some(dialog) = c.dialogs.get_mut(&chat.stable_key()) {
                dialog.muted = c.mutes.muted(chat, None, now);
                sync::recompute_folder_unreads(c);
                c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::MESSAGES));
            }
        }
        enums::NotifyPeer::NotifyForumTopic(peer) => {
            c.mutes
                .set(peer_to_chat_id(&peer.peer), Some(peer.top_msg_id), until);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        _ => {}
    }
}

pub(super) fn request(
    peer: enums::InputNotifyPeer,
    until: i32,
) -> functions::account::UpdateNotifySettings {
    functions::account::UpdateNotifySettings {
        peer,
        settings: types::InputPeerNotifySettings {
            show_previews: None,
            silent: None,
            mute_until: Some(until),
            sound: None,
            stories_muted: None,
            stories_hide_sender: None,
            stories_sound: None,
        },
    }
}
