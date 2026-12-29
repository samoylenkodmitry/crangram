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
