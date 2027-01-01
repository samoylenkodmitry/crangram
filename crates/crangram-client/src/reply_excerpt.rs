//! The text of a reply and the source supplied by Telegram for cross-chat quotes.

use std::sync::Arc;

use crate::{ChatId, ChatMessage};

impl ChatMessage {
    /// One-line composer label for a reply to the whole message.
    #[must_use]
    pub fn reply_label(&self) -> String {
        if self.protected {
            return "Message".into();
        }
        if self.text.is_empty() {
            return "Attachment".into();
        }
        crate::updates::message_preview(self)
    }
}

/// Excerpt below the sender in a message bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyExcerpt {
    /// Quoted text or a short description of the parent message.
    pub text: Arc<str>,
    /// An explicit source outside the current history.
    pub source: Option<Arc<QuoteSource>>,
    /// Stable checklist item ID when replying to one task inside a checklist (`todo_item_id`, `L481`).
    pub todo_item_id: Option<i32>,
}

impl ReplyExcerpt {
    /// Creates an excerpt linked to a specific checklist task ID so it survives task reordering.
    #[must_use]
    pub fn for_todo_item(todo_item_id: i32, text: impl Into<Arc<str>>) -> Self {
        Self {
            text: text.into(),
            source: None,
            todo_item_id: Some(todo_item_id),
        }
    }
}

/// A remote parent. Hidden or deleted originals can lack a destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteSource {
    /// Original conversation.
    pub chat: ChatId,
    /// Telegram message number in the original conversation.
    pub message_id: Option<i32>,
    /// Telegram's attribution, with a conversation title as fallback.
    pub author: String,
}

impl From<String> for ReplyExcerpt {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl std::ops::Deref for ReplyExcerpt {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl From<&str> for ReplyExcerpt {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            source: None,
            todo_item_id: None,
        }
    }
}
