use std::collections::{BTreeMap, HashMap};

use cranpose_services::default_notifier;

use crate::{
    ChatId, NotificationLink,
    notification_link::{MessageScope, Target},
};

// A page of messages can leave memory while its notifications are still on screen.
// Keep only the identifiers and dates needed to match read and deletion updates.
#[derive(Default)]
pub(super) struct PostedAlerts {
    pub(super) waiting: Vec<Waiting>,
    pub(super) actions: Vec<(NotificationLink, crate::NotificationQuickAction)>,
    pub(super) reactions: super::reaction_alerts::ReactionAlerts,
    messages: HashMap<ChatId, BTreeMap<i32, PostedMessage>>,
    secrets: HashMap<i32, NotificationLink>,
    call: Option<NotificationLink>,
}

// Never copy private previews while Telegram is still loading the account defaults.
#[derive(Clone, Copy)]
pub(super) enum Waiting {
    Message {
        chat: ChatId,
        id: i32,
        scope: MessageScope,
        date: i32,
    },
    Secret(i32),
    Story {
        peer: ChatId,
        id: i32,
    },
}

impl Waiting {
    pub(super) fn chat(self) -> ChatId {
        match self {
            Self::Message { chat, .. } => chat,
            Self::Secret(id) => ChatId::Secret(id),
            Self::Story { peer, .. } => peer,
        }
    }
}

struct PostedMessage {
    link: NotificationLink,
    date: i32,
}

fn cancel(link: NotificationLink) {
    default_notifier().cancel(&link.to_string());
}

impl PostedAlerts {
    pub(super) fn message(&mut self, link: NotificationLink, date: i32) {
        if let Target::Message { chat, id, .. } = link.target {
            let previous = self
                .messages
                .entry(chat)
                .or_default()
                .insert(id, PostedMessage { link, date });
            if let Some(old) = previous
                && old.link != link
            {
                cancel(old.link);
            }
        }
    }

    pub(super) fn incoming(&mut self, link: NotificationLink) {
        match link.target {
            Target::Secret(id) => {
                self.secrets.insert(id, link);
            }
            Target::Call(_) => {
                if let Some(old) = self.call.replace(link)
                    && old != link
                {
                    cancel(old);
                }
            }
            _ => {}
        }
    }

    pub(super) fn contains(&self, link: NotificationLink) -> bool {
        match link.target {
            Target::Secret(id) => self.secrets.get(&id) == Some(&link),
            Target::Message { chat, id, .. } => self
                .messages
                .get(&chat)
                .and_then(|messages| messages.get(&id))
                .is_some_and(|posted| posted.link == link),
            _ => false,
        }
    }

    pub(super) fn dismiss(&mut self, link: NotificationLink) {
        if self.contains(link) {
            match link.target {
                Target::Secret(id) => {
                    self.secrets.remove(&id);
                }
                Target::Message { chat, id, .. } => {
                    if let Some(messages) = self.messages.get_mut(&chat) {
                        messages.remove(&id);
                        if messages.is_empty() {
                            self.messages.remove(&chat);
                        }
                    }
                }
                _ => {}
            }
        }
        cancel(link);
    }

    pub(super) fn end_call(&mut self) {
        if let Some(link) = self.call.take() {
            cancel(link);
        }
    }

    pub(super) fn read_secret(&mut self, id: i32) {
        self.waiting
            .retain(|event| !matches!(*event, Waiting::Secret(secret) if secret == id));
        if let Some(link) = self.secrets.remove(&id) {
            cancel(link);
        }
    }

    pub(super) fn read(&mut self, chat: ChatId, topic: Option<i32>, through: Option<i32>) {
        self.read_scope(chat, topic.map(MessageScope::Topic), through);
    }

    pub(super) fn read_scope(
        &mut self,
        chat: ChatId,
        target: Option<MessageScope>,
        through: Option<i32>,
    ) {
        self.waiting.retain(|event| !matches!(*event, Waiting::Message { chat: peer, id, scope, .. }
            if peer == chat && target.is_none_or(|t| t == scope) && through.is_none_or(|end| id <= end)));
        let Some(alerts) = self.messages.get_mut(&chat) else {
            return;
        };
        let end = through.unwrap_or(i32::MAX);
        let removed = alerts.extract_if(..=end, |_, alert| {
            target.is_none() || matches!(alert.link.target, Target::Message { scope, .. } if target == Some(scope))
        });
        for (_, alert) in removed {
            cancel(alert.link);
        }
        if alerts.is_empty() {
            self.messages.remove(&chat);
        }
    }

    pub(super) fn message_date(&self, chat: ChatId, id: i32) -> Option<i32> {
        self.messages.get(&chat)?.get(&id).map(|alert| alert.date)
    }

    pub(super) fn forget(&mut self, deleted: impl Fn(ChatId, i64, Option<i32>) -> bool) {
        self.waiting.retain(|event| {
            let Waiting::Message {
                chat,
                id,
                scope,
                date,
            } = *event
            else {
                return true;
            };
            let target = Target::Message { chat, id, scope };
            !target.references_message(|peer, message| {
                deleted(peer, i64::from(message), (message == id).then_some(date))
            })
        });
        self.reactions
            .forget(|chat, id, date| deleted(chat, id, Some(date)));
        self.forget_delivered(deleted);
    }

    fn forget_delivered(&mut self, deleted: impl Fn(ChatId, i64, Option<i32>) -> bool) {
        self.messages.retain(|_, alerts| {
            alerts.retain(|&id, alert| {
                if alert.link.target.references_message(|peer, message| {
                    deleted(
                        peer,
                        i64::from(message),
                        (message == id).then_some(alert.date),
                    )
                }) {
                    cancel(alert.link);
                    return false;
                }
                true
            });
            !alerts.is_empty()
        });
    }

    pub(super) fn clear(&mut self) {
        self.waiting.clear();
        self.reactions.discard_waiting();
        self.withdraw();
    }

    // Waiting alerts have no system preview yet. Delivery will apply the new policy.
    pub(super) fn withdraw(&mut self) {
        self.actions.clear();
        self.end_call();
        for (_, link) in self.secrets.drain() {
            cancel(link);
        }
        self.reactions.forget_posted(|_, _, _| true);
        self.forget_delivered(|_, _, _| true);
    }
}
