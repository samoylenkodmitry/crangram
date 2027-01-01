//! Native controls have a separate input path from user-opened links.
use cranpose_services::{
    NotificationAction, NotificationCategory, NotificationInput, NotificationResponse,
    set_notification_categories,
};

use crate::{
    NotificationLink, NotificationQuickAction, NotifyMutePreset, notification_link::Target,
};

pub(crate) const CONVERSATION: &str = "crangram.conversation";
pub(crate) const READ_ONLY: &str = "crangram.read-only";
const REPLY: &str = "reply";
const READ: &str = "mark-read";
const MUTE: &str = "mute-one-hour";

pub(crate) fn register() {
    let controls = [
        NotificationAction {
            id: READ.into(),
            title: "Mark read".into(),
            input: NotificationInput::Button,
        },
        NotificationAction {
            id: MUTE.into(),
            title: "Mute for 1 hour".into(),
            input: NotificationInput::Button,
        },
    ];
    let reply = NotificationAction {
        id: REPLY.into(),
        title: "Reply".into(),
        input: NotificationInput::Text {
            send: "Send".into(),
            placeholder: "Message".into(),
        },
    };
    let categories = vec![
        NotificationCategory {
            id: CONVERSATION.into(),
            actions: std::iter::once(reply)
                .chain(controls.iter().cloned())
                .collect(),
        },
        NotificationCategory {
            id: READ_ONLY.into(),
            actions: Vec::from(controls),
        },
    ];
    if !set_notification_categories(categories) {
        log::warn!("Cranpose rejected the notification categories");
    }
}

impl NotificationQuickAction {
    /// Decode only a native response. The client rechecks the active account, lock and write rights.
    #[must_use]
    pub fn from_system(response: NotificationResponse) -> Option<(NotificationLink, Self)> {
        let link = NotificationLink::parse(&response.notification_id)?;
        if !matches!(link.target, Target::Message { .. } | Target::Secret(_)) {
            return None;
        }
        let action = match (response.action_id.as_str(), response.text) {
            (READ, None) => Self::MarkRead,
            (MUTE, None) => Self::Mute(NotifyMutePreset::OneHour),
            (REPLY, Some(text)) if !text.trim().is_empty() => Self::InlineReply(text),
            _ => return None,
        };
        Some((link, action))
    }
}
