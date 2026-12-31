//! Private chat contact permissions for the signed-in account.

/// The result of resolving Telegram's public price or Premium hint against the current account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContactPolicy {
    /// No private contact restriction applies.
    #[default]
    Free,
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
            Self::Checking => Some("Checking message permissions…".into()),
            Self::Unavailable => Some("Could not check message permissions.".into()),
            Self::Premium => Some("Telegram Premium is required to message this person.".into()),
            Self::Stars(amount) => Some(format!(
                "{} per message. Paid sending is unavailable.",
                crate::invoice::stars_label(amount.unsigned_abs())
            )),
        }
    }
}
