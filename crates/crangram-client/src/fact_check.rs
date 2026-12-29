//! Fact-check annotations attached to Telegram messages (`Message.factcheck` and `messages.getFactCheck`).

use crangram_tl::api::types;

use crate::{TextSpan, updates::parse_entities};

/// Fact-check note attached to a Telegram message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageFactCheck {
    /// Whether Telegram marked the check incomplete and eligible for on-demand refresh.
    pub need_check: bool,
    /// Optional ISO 3166-1 alpha-2 country code of the fact-checking organization.
    pub country: Option<String>,
    /// Fact-check explanatory text (empty until an incomplete check has been fetched).
    pub text: String,
    /// Rich text entities inside `text` (links, bold, italic, etc.).
    pub entities: Vec<TextSpan>,
    /// Telegram-supplied cache hash for this fact-check record.
    pub hash: i64,
    /// Whether an on-demand `messages.getFactCheck` lookup is currently in flight.
    pub loading: bool,
    /// Non-blocking error reported if the latest refresh failed (the message remains readable).
    pub error: Option<String>,
}

impl MessageFactCheck {
    /// Returns `true` when the fact check has no rendered text yet or Telegram requests a refresh.
    #[must_use]
    pub fn can_refresh(&self) -> bool {
        self.need_check || self.text.is_empty() || self.error.is_some()
    }
}

pub(crate) fn extract_fact_check(fc: &types::FactCheck) -> Option<MessageFactCheck> {
    let (text, entities) = match &fc.text {
        Some(t) => {
            let spans = parse_entities(&t.text, &t.entities);
            (t.text.clone(), spans)
        }
        None => (String::new(), Vec::new()),
    };
    let country = fc
        .country
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_uppercase);
    if !fc.need_check && text.is_empty() && fc.hash == 0 {
        return None;
    }
    Some(MessageFactCheck {
        need_check: fc.need_check,
        country,
        text,
        entities,
        hash: fc.hash,
        loading: false,
        error: None,
    })
}
