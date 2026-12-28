use crangram_client::{TelegramDeepLink, parse_telegram_link};

/// A deliberate navigation action for a pasted link. Handles remain normal
/// search terms and invitation hashes never enter the directory query.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SearchLink {
    pub(crate) title: &'static str,
    pub(crate) detail: String,
    pub(crate) can_open: bool,
}

impl SearchLink {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if !TelegramDeepLink::is_telegram_url(raw) {
            return None;
        }
        let Some(target) = parse_telegram_link(raw) else {
            return Some(Self {
                title: "Cannot open link",
                detail: "Check the Telegram link or enter a chat name.".into(),
                can_open: false,
            });
        };
        let (title, detail) = match target {
            TelegramDeepLink::Username {
                username,
                message_id: None,
            } => ("Open chat", format!("@{username}")),
            TelegramDeepLink::Username {
                username,
                message_id: Some(id),
            } => ("Open message", format!("@{username} · Message {id}")),
            TelegramDeepLink::Topic {
                username,
                topic_id,
                message_id,
            } => (
                "Open message",
                format!("@{username} · Topic {topic_id} · Message {message_id}"),
            ),
            TelegramDeepLink::ChannelPost {
                topic_id,
                message_id,
                ..
            } => {
                let detail = match topic_id {
                    Some(id) => format!("Private chat · Topic {id} · Message {message_id}"),
                    None => format!("Private chat · Message {message_id}"),
                };
                ("Open message", detail)
            }
            TelegramDeepLink::Invite { .. } => ("Review invitation", "Telegram invitation".into()),
        };
        Some(Self {
            title,
            detail,
            can_open: true,
        })
    }
}
