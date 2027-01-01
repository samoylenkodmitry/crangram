use crangram_client::{TelegramDeepLink, parse_telegram_link};

/// A deliberate navigation action for a pasted link. Handles remain normal
/// search terms and invitation hashes never enter the directory query.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SearchLink {
    pub(crate) title: &'static str,
    pub(crate) detail: String,
    pub(crate) can_open: bool,
    pub(crate) requires_connection: bool,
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
                requires_connection: false,
            });
        };
        let requires_connection = !matches!(&target, TelegramDeepLink::Settings(_));
        let (title, detail) = match target {
            TelegramDeepLink::Settings(page) => ("Open settings", page.title().to_owned()),
            TelegramDeepLink::Username {
                username,
                message_id: None,
                ..
            } => ("Open chat", format!("@{username}")),
            TelegramDeepLink::Username {
                username,
                message_id: Some(id),
                ..
            } => ("Open message", format!("@{username} · Message {id}")),
            TelegramDeepLink::Topic {
                username,
                topic_id,
                message_id,
                ..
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
            TelegramDeepLink::BotStart {
                username,
                param,
                scope,
            } => {
                let title = match scope {
                    crangram_client::BotStartScope::Direct => "Start bot",
                    crangram_client::BotStartScope::Group => "Add bot to group",
                    crangram_client::BotStartScope::Channel => "Add bot to channel",
                };
                let detail = match param {
                    Some(p) => format!("@{username} · {p}"),
                    None => format!("@{username}"),
                };
                (title, detail)
            }
            TelegramDeepLink::Share { url, text } => {
                let detail = match (url, text) {
                    (Some(u), Some(t)) => format!("{t} · {u}"),
                    (Some(u), None) => u,
                    (None, Some(t)) => t,
                    (None, None) => "Share message to chat".into(),
                };
                ("Share to chat", detail)
            }
            TelegramDeepLink::Proxy { server, port, kind } => {
                let proto = match kind {
                    crangram_client::ProxyKind::MtProto { .. } => "MTProto",
                    crangram_client::ProxyKind::Socks5 { .. } => "SOCKS5",
                };
                ("Inspect proxy", format!("{proto} · {server}:{port}"))
            }
            TelegramDeepLink::StickerPack { short_name, kind } => {
                let title = match kind {
                    crangram_client::StickerPackKind::Stickers => "View sticker pack",
                    crangram_client::StickerPackKind::CustomEmoji => "View custom emoji pack",
                };
                (title, format!("@{short_name}"))
            }
            TelegramDeepLink::Story { username, story_id } => {
                ("Open story", format!("@{username} · Story #{story_id}"))
            }
            TelegramDeepLink::BusinessChat { .. } => (
                "Review business chat",
                "Check the recipient and suggested message".to_owned(),
            ),
            TelegramDeepLink::GiftAuction { slug } => ("View gift auction", slug),
            TelegramDeepLink::GiftCode(_) => {
                ("Check Premium gift", "Review before redeeming".to_owned())
            }
            TelegramDeepLink::FolderInvite { slug } => {
                ("Review chat folder", format!("addlist/{slug}"))
            }
            TelegramDeepLink::Call {
                username,
                slug,
                video,
            } => {
                let title = if video {
                    "Open video chat"
                } else {
                    "Open voice chat"
                };
                let detail = match (username, slug) {
                    (Some(u), Some(s)) => format!("@{u} · {s}"),
                    (Some(u), None) => format!("@{u}"),
                    (None, Some(s)) => format!("Room {s}"),
                    (None, None) => "Telegram group call".into(),
                };
                (title, detail)
            }
        };
        Some(Self {
            title,
            detail,
            can_open: true,
            requires_connection,
        })
    }
}
