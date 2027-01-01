//! Local alerts for unread reactions to messages sent by this account.
use std::collections::HashMap;

use crangram_tl::api::{enums, types};
use cranpose_services::{NotifyRequest, default_notifier, unix_time_secs};

use super::{TelegramClient, notify_settings};
use crate::{
    ChatId, NotificationLink, ReactionAlertAudience, notification_link::Target,
    updates::peer_to_chat_id,
};

#[derive(Default)]
pub(super) struct ReactionAlerts(HashMap<(ChatId, i32), Alert>);

struct Alert {
    topic: Option<i32>,
    date: i32,
    tag: String,
}

impl ReactionAlerts {
    pub(super) fn dismiss(&mut self, chat: ChatId, id: i32) {
        if let Some(alert) = self.0.remove(&(chat, id)) {
            default_notifier().cancel(&alert.tag);
        }
    }

    pub(super) fn read(&mut self, chat: ChatId, topic: Option<i32>) {
        self.0.retain(|&(peer, _), alert| {
            if peer == chat && (topic.is_none() || alert.topic == topic) {
                default_notifier().cancel(&alert.tag);
                return false;
            }
            true
        });
    }

    pub(super) fn forget(&mut self, deleted: impl Fn(ChatId, i64, i32) -> bool) {
        self.0.retain(|&(chat, id), alert| {
            if deleted(chat, i64::from(id), alert.date) {
                default_notifier().cancel(&alert.tag);
                return false;
            }
            true
        });
    }
}

pub(super) fn permitted(
    c: &TelegramClient,
    actor: ChatId,
    audience: ReactionAlertAudience,
) -> bool {
    match audience {
        ReactionAlertAudience::Off => false,
        ReactionAlertAudience::Contacts => matches!(actor,
            ChatId::User(id) if c.users.get(&id).is_some_and(|user| user.is_contact)),
        ReactionAlertAudience::Everyone => true,
    }
}

fn caption(c: &TelegramClient, reaction: &enums::Reaction) -> String {
    let glyph = match reaction {
        enums::Reaction::Emoji(e) => Some(e.emoticon.as_str()),
        enums::Reaction::CustomEmoji(e) => {
            c.custom_emoji_alts.get(&e.document_id).map(String::as_str)
        }
        _ => None,
    };
    match glyph.filter(|glyph| !glyph.is_empty()) {
        Some(glyph) => format!("Reacted {glyph} to your message"),
        None => "Reacted to your message".into(),
    }
}

pub(super) fn incoming(
    c: &mut TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    id: i32,
    reactions: &types::MessageReactions,
) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    let settings = &c.notify_settings.reactions;
    if !c.notify_settings.reactions_loaded
        || c.notify_settings.reactions_busy
        || c.viewing_message(chat, topic, i64::from(id))
        || !c
            .notify_settings
            .category(notify_settings::category_for_chat(c, chat))
            .loaded
        || notify_settings::effective_muted(c, chat, topic, unix_time_secs() as i32)
    {
        return;
    }
    let Some(row) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|rows| rows.iter().find(|m| m.id == i64::from(id) && m.outgoing))
    else {
        return;
    };
    let Some(recent) = reactions.recent_reactions.as_ref().and_then(|items| {
        items
            .iter()
            .filter(|item| {
                let actor = peer_to_chat_id(&item.peer_id);
                item.unread
                    && !item.my
                    && actor != ChatId::User(owner)
                    && permitted(c, actor, settings.messages)
            })
            .max_by_key(|item| item.date)
    }) else {
        return;
    };
    let notifier = default_notifier();
    if !notifier.allowed() {
        return;
    }
    let destination = NotificationLink {
        owner,
        environment: c.session.env,
        target: Target::Message {
            chat,
            id,
            scope: topic.into(),
        },
    }
    .to_string();
    // Reactions and incoming messages have independent read receipts.
    let tag = format!("reaction:{destination}");
    let request = if c.app_lock.hides_alerts()
        || !settings.show_previews
        || !notify_settings::effective_show_previews(c, chat, topic)
    {
        NotifyRequest::new(&tag, "CranGram", "New reaction")
    } else {
        let title = match peer_to_chat_id(&recent.peer_id) {
            ChatId::User(user) => c
                .users
                .get(&user)
                .map(crate::updates::UserRecord::display_name),
            ChatId::Channel(peer) | ChatId::Group(peer) => {
                c.chats.get(&peer).map(|r| r.title.clone())
            }
            ChatId::Secret(_) => None,
        }
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "CranGram".into());
        NotifyRequest::new(&tag, title, caption(c, &recent.reaction))
    };
    notifier.notify(
        request
            .with_sound(notify_settings::system_sound(c, &settings.sound))
            .with_deeplink(destination),
    );
    c.posted_alerts.reactions.0.insert(
        (chat, id),
        Alert {
            topic,
            date: row.date,
            tag,
        },
    );
}
