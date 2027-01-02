//! Local alerts for unread reactions to messages sent by this account.
use std::{borrow::Cow, collections::HashMap};

use crangram_tl::api::{enums, types};
use cranpose_services::{NotifyRequest, default_notifier, unix_time_secs};

use super::{
    TelegramClient,
    notifications::topic::{self, Policy},
    notify_settings,
};
use crate::{
    ChatId, NotificationLink, ReactionAlertAudience,
    notification_link::{MessageScope, Target},
    updates::peer_to_chat_id,
};

#[derive(Default)]
pub(super) struct ReactionAlerts {
    posted: HashMap<(ChatId, i32), Alert>,
    waiting: HashMap<(ChatId, i32), Pending>,
}

struct Pending {
    scope: MessageScope,
    date: i32,
    recent: Vec<types::MessagePeerReaction>,
}

struct Alert {
    scope: MessageScope,
    date: i32,
    tag: String,
}

impl ReactionAlerts {
    pub(super) fn waiting_for(&self, chat: ChatId, id: i32) -> bool {
        self.waiting.contains_key(&(chat, id))
    }

    pub(super) fn discard_topic(&mut self, chat: ChatId, id: i32) {
        self.waiting
            .retain(|&(peer, _), event| peer != chat || event.scope.topic() != Some(id));
    }

    pub(super) fn discard_waiting(&mut self) {
        self.waiting.clear();
    }

    pub(super) fn dismiss(&mut self, chat: ChatId, id: i32) {
        self.waiting.remove(&(chat, id));
        if let Some(alert) = self.posted.remove(&(chat, id)) {
            default_notifier().cancel(&alert.tag);
        }
    }

    pub(super) fn read(&mut self, chat: ChatId, topic: Option<i32>) {
        self.waiting.retain(|&(peer, _), alert| {
            peer != chat || (topic.is_some() && alert.scope.thread_id() != topic)
        });
        self.posted.retain(|&(peer, _), alert| {
            if peer == chat && (topic.is_none() || alert.scope.thread_id() == topic) {
                default_notifier().cancel(&alert.tag);
                return false;
            }
            true
        });
    }

    pub(super) fn forget(&mut self, deleted: impl Fn(ChatId, i64, Option<i32>) -> bool) {
        self.waiting.retain(|&(chat, id), item| {
            let target = Target::Message {
                chat,
                id,
                scope: item.scope,
            };
            !target.deleted(item.date, &deleted)
        });
        self.forget_posted(deleted);
    }

    pub(super) fn forget_posted(&mut self, deleted: impl Fn(ChatId, i64, Option<i32>) -> bool) {
        self.posted.retain(|&(chat, id), alert| {
            let target = Target::Message {
                chat,
                id,
                scope: alert.scope,
            };
            if target.deleted(alert.date, &deleted) {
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
    let alerts = &mut c.posted_alerts.reactions;
    alerts.waiting.remove(&(chat, id));
    let Some(recent) = reactions.recent_reactions.as_deref() else {
        return;
    };
    deliver(c, chat, topic, id, Cow::Borrowed(recent), None);
}

pub(super) fn settings_ready(c: &mut TelegramClient) {
    let waiting = std::mem::take(&mut c.posted_alerts.reactions.waiting);
    for ((chat, id), alert) in waiting {
        deliver(
            c,
            chat,
            alert.scope.thread_id(),
            id,
            Cow::Owned(alert.recent),
            Some(alert.scope),
        );
    }
}

fn deliver(
    c: &mut TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
    id: i32,
    recent: Cow<'_, [types::MessagePeerReaction]>,
    queued_scope: Option<MessageScope>,
) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    if c.notify_settings.reactions_busy || c.viewing_message(chat, topic, i64::from(id)) {
        return;
    }
    let Some(date) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|rows| rows.iter().find(|m| m.id == i64::from(id) && m.outgoing))
        .map(|row| row.date)
    else {
        return;
    };
    let scope = match (chat, topic) {
        (ChatId::Channel(channel), Some(root)) => match c.chats.get(&channel) {
            Some(row) if row.is_forum => MessageScope::Topic(root),
            Some(row) if row.has_discussion && root > 0 && root < id => MessageScope::Reply(root),
            None => return,
            _ => MessageScope::Chat,
        },
        _ => MessageScope::Chat,
    };
    let target = Target::Message { chat, id, scope };
    if queued_scope.is_some_and(|original| original != scope)
        || super::notifications::hidden(c, target)
    {
        return;
    }
    let topic_policy = topic::policy(c, chat, scope.topic());
    if topic_policy == Policy::Unavailable {
        return;
    }
    let policy = &c.notify_settings;
    let category = policy.category(notify_settings::category_for_chat(c, chat));
    if !policy.reactions_loaded || !category.loaded || topic_policy == Policy::Loading {
        // Wait only for a real outstanding read. A failed read must not disclose anything.
        if (policy.reactions_loaded || policy.reactions_loading)
            && (category.loaded || category.loading)
        {
            c.posted_alerts.reactions.waiting.insert(
                (chat, id),
                Pending {
                    scope,
                    date,
                    recent: recent.into_owned(),
                },
            );
        }
        return;
    }
    if notify_settings::effective_muted(c, chat, scope.topic(), unix_time_secs() as i32) {
        return;
    }
    let settings = &policy.reactions;
    let Some(recent) = recent
        .iter()
        .filter(|item| {
            let actor = peer_to_chat_id(&item.peer_id);
            item.unread
                && !item.my
                && actor != ChatId::User(owner)
                && permitted(c, actor, settings.messages)
        })
        .max_by_key(|item| item.date)
    else {
        return;
    };
    let notifier = default_notifier();
    if !notifier.allowed() {
        return;
    }
    let destination = NotificationLink {
        owner,
        environment: c.session.env,
        target,
    }
    .to_string();
    // Reactions and incoming messages have independent read receipts.
    let tag = format!("reaction:{destination}");
    let request = if c.app_lock.hides_alerts()
        || !settings.show_previews
        || !notify_settings::effective_show_previews(c, chat, scope.topic())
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
    c.posted_alerts
        .reactions
        .posted
        .insert((chat, id), Alert { scope, date, tag });
}
