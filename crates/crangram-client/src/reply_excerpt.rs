//! The text of a reply and the source supplied by Telegram for cross-chat quotes.

use std::sync::Arc;

use crate::ChatId;

/// Excerpt below the sender in a message bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyExcerpt {
    /// Quoted text or a short description of the parent message.
    pub text: Arc<str>,
    /// An explicit source outside the current history.
    pub source: Option<Arc<QuoteSource>>,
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
        }
    }
}
