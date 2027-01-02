//! Sign-in prompts and their server-authorized fallback.

/// Current phone challenge or email setup step.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum CodeDelivery {
    /// Code in another Telegram session.
    App(i32),
    /// Text message.
    Sms(i32),
    /// Automated voice call.
    Call(i32),
    /// Caller ID matching this pattern.
    FlashCall(String),
    /// Trailing digits of an incoming number with this prefix.
    MissedCall(String, i32),
    /// Code sent to the masked login email.
    Email(String, i32),
    /// Login email with a reset option issued for the current challenge.
    EmailWithReset {
        /// Masked destination supplied by Telegram.
        pattern: String,
        /// Number of digits in the sign-in code.
        length: i32,
        /// Server permission or outstanding request.
        reset: LoginEmailReset,
    },
    /// User must supply a login email.
    SetUpEmail,
    /// Confirm a new login email before continuing sign-in.
    ConfirmEmail(String, i32),
    /// Fragment provides the code at this URL.
    Fragment(String, i32),
    /// This method requires platform attestation.
    Firebase,
    /// A single word with an optional prefix.
    Word(Option<String>),
    /// A phrase with an optional prefix.
    Phrase(Option<String>),
}

impl CodeDelivery {
    /// Returns the exact digit count Telegram requested, when the challenge has one.
    #[must_use]
    pub fn digit_count(&self) -> Option<usize> {
        let length = match self {
            Self::App(n)
            | Self::Sms(n)
            | Self::Call(n)
            | Self::MissedCall(_, n)
            | Self::Email(_, n)
            | Self::EmailWithReset { length: n, .. }
            | Self::ConfirmEmail(_, n)
            | Self::Fragment(_, n) => *n,
            _ => return None,
        };
        usize::try_from(length).ok().filter(|&n| n > 0)
    }
}

/// Only Telegram may offer a login email reset. Deadlines use Unix milliseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LoginEmailReset {
    /// The user can request a reset at or after this deadline.
    AvailableAt(u64),
    /// A previous reset is pending until this deadline.
    PendingUntil(u64),
}

impl LoginEmailReset {
    /// Earliest time the client can submit this step.
    #[must_use]
    pub const fn deadline(self) -> u64 {
        match self {
            Self::AvailableAt(at) | Self::PendingUntil(at) => at,
        }
    }
}

/// Alternate methods defined by Telegram's auth.codeType.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ResendMethod {
    /// Text message.
    Sms,
    /// Automated phone call.
    Call,
    /// Caller ID.
    FlashCall,
    /// Trailing digits of a missed call.
    MissedCall,
    /// Fragment website.
    Fragment,
}

/// Telegram supplies this option only when another method is available.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct ResendOption {
    /// Next method selected by Telegram.
    pub method: ResendMethod,
    /// Earliest resend time in Unix milliseconds.
    pub available_at_ms: u64,
}
