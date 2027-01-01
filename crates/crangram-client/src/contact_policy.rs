//! Private chat contact permissions for the signed-in account.

/// A one-use private chat price for the active sender and recipient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivateTextQuote {
    /// Account for which Telegram supplied the price.
    pub sender: crate::ChatId,
    /// The private chat that will receive this message.
    pub recipient: crate::ChatId,
    /// Maximum charge for one message or attachment.
    pub stars: std::num::NonZeroU64,
    /// Replaced when a chat opens, a price changes or an approval is consumed.
    pub revision: i64,
}

impl PrivateTextQuote {
    /// Stars amount for the review dialog.
    #[must_use]
    pub fn amount(self) -> String {
        crate::invoice::stars_label(self.stars.get())
    }
}

/// Paid text state for the current conversation. A quote alone cannot spend Stars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrivateTextState {
    /// Available only after resolving the recipient's full profile.
    pub quote: Option<PrivateTextQuote>,
    /// An explicitly approved request awaits Telegram's receipt.
    pub sending: bool,
    /// Revision of the last accepted message for clearing its unchanged draft.
    pub delivered: Option<i64>,
}

/// The result of resolving Telegram's public price or Premium hint against the current account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContactPolicy {
    /// No private contact restriction applies.
    #[default]
    Free,
    /// The Telegram Replies service accepts no outgoing messages.
    Replies,
    /// Telegram explicitly waived this account's message price.
    Exempt,
    /// The full profile has not resolved a public restriction yet.
    Checking,
    /// The user can retry a failed lookup.
    Unavailable,
    /// Telegram requires a Premium account to initiate contact.
    Premium,
    /// Each new message requires this many Stars. No charge is authorized.
    Stars(i64),
}

impl ContactPolicy {
    /// Whether this user can send ordinary messages without purchasing anything.
    #[must_use]
    pub const fn can_send(self) -> bool {
        matches!(self, Self::Free | Self::Exempt)
    }

    /// Reason the composer cannot send to this recipient.
    #[must_use]
    pub fn restriction(self) -> Option<String> {
        match self {
            Self::Free | Self::Exempt => None,
            Self::Replies => Some("Open a reply to continue in its discussion.".into()),
            Self::Checking => Some("Checking message permissions…".into()),
            Self::Unavailable => Some("Could not check message permissions.".into()),
            Self::Premium => Some("Telegram Premium is required to message this person.".into()),
            Self::Stars(amount) => Some(format!(
                "{} per message.",
                crate::invoice::stars_label(amount.unsigned_abs())
            )),
        }
    }
}
