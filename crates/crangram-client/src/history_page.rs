//! Exclusive page offsets come from a single history stream. The shared cache
//! also contains jumps and replies from unrelated windows.

use crangram_tl::api::enums;

use crate::{ChatId, updates::message_date};

/// Indicates whether Telegram returned the complete history or a page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryExtent {
    /// Telegram returned all messages.
    Complete,
    /// Telegram may have older messages.
    Slice,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum HistoryPage {
    #[default]
    Latest,
    Before(i32),
    Complete,
}

impl HistoryPage {
    pub(crate) fn offset(self) -> Option<i32> {
        match self {
            Self::Latest => Some(0),
            Self::Before(id) => Some(id),
            Self::Complete => None,
        }
    }

    pub(crate) fn advance(
        &mut self,
        chat: ChatId,
        messages: &[enums::Message],
        extent: HistoryExtent,
    ) {
        let oldest = messages
            .iter()
            .filter_map(|message| {
                let (peer, id, _) = message_date(message)?;
                (peer == chat && id > 0).then_some(id)
            })
            .min();
        *self = match (self.offset(), oldest) {
            (Some(previous), Some(id))
                if extent == HistoryExtent::Slice && (previous == 0 || id < previous) =>
            {
                Self::Before(id)
            }
            _ => Self::Complete,
        };
    }
}
