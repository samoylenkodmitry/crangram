//! Two-step verification password creation, changes, disabling, recovery email management,
//! and forgotten password recovery (`A03`).

use std::{fmt, ops::Deref};

use zeroize::Zeroize;

/// Minimum non-empty password length enforced locally before issuing SRP RPCs.
pub const MIN_TWO_STEP_PASSWORD_CHARS: usize = 1;
/// Maximum hint length accepted locally for two-step verification.
pub const MAX_TWO_STEP_HINT_CHARS: usize = 128;

/// Secret text payload (cloud password or emailed verification code) that masks itself in
/// [`Debug`] output and zeroizes its heap buffer on [`Drop`].
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SensitiveText(String);

impl SensitiveText {
    /// Wraps a secret string so it is never printed in `Debug` output and is zeroized on drop.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Borrows the underlying secret text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Explicitly zeroes the underlying buffer in place.
    pub fn zeroize_in_place(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for SensitiveText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl Drop for SensitiveText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Deref for SensitiveText {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<str> for SensitiveText {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<String> for SensitiveText {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SensitiveText {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl PartialEq<&str> for SensitiveText {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<str> for SensitiveText {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<String> for SensitiveText {
    fn eq(&self, other: &String) -> bool {
        &self.0 == other
    }
}

/// Client state for Settings -> Two-Step Verification (`account.Password`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TwoStepState {
    /// Whether `account.getPassword` has loaded at least once for the current session.
    pub loaded: bool,
    /// Whether `account.getPassword` is currently in flight.
    pub loading: bool,
    /// Whether a password or recovery-email mutation is currently in flight.
    pub busy: bool,
    /// Whether a two-step cloud password is currently configured on the account.
    pub has_password: bool,
    /// Whether a confirmed recovery email is currently linked to the account.
    pub has_recovery: bool,
    /// Current password hint configured on Telegram, if any.
    pub hint: String,
    /// Masked recovery email awaiting confirmation (`email_unconfirmed_pattern`), if any.
    pub email_unconfirmed_pattern: Option<String>,
    /// Masked login email pattern reported by Telegram, if any.
    pub login_email_pattern: Option<String>,
    /// Unix timestamp of a pending 7-day password reset, if any.
    pub pending_reset_date: Option<i32>,
    /// Monotonic counter incremented after each confirmed password or recovery-email change.
    pub completed_seq: u64,
    /// Transient confirmation banner for two-step verification actions.
    pub status_message: Option<String>,
    /// Transient error message for two-step verification actions.
    pub error: Option<String>,
}

/// Draft payload for creating or changing the account's two-step verification password.
#[derive(Clone, PartialEq, Eq)]
pub struct TwoStepPasswordDraft {
    /// Current password (required when `has_password` is true, omitted when creating).
    pub current_password: Option<SensitiveText>,
    /// New two-step verification password.
    pub new_password: SensitiveText,
    /// Optional password hint (must not equal the password).
    pub hint: String,
    /// Optional recovery email address to attach or update simultaneously.
    pub recovery_email: Option<String>,
}

impl fmt::Debug for TwoStepPasswordDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TwoStepPasswordDraft")
            .field(
                "current_password",
                &self.current_password.as_ref().map(|_| "<redacted>"),
            )
            .field("new_password", &"<redacted>")
            .field("hint", &self.hint)
            .field("recovery_email", &self.recovery_email)
            .finish()
    }
}

/// Validates a new password and optional hint before invoking SRP derivation.
pub fn validate_new_password(new_password: &str, hint: &str) -> Result<(), &'static str> {
    if new_password.chars().count() < MIN_TWO_STEP_PASSWORD_CHARS {
        return Err("Enter a new two-step verification password");
    }
    let trimmed_hint = hint.trim();
    if trimmed_hint.chars().count() > MAX_TWO_STEP_HINT_CHARS {
        return Err("Password hint is too long");
    }
    if !trimmed_hint.is_empty() && trimmed_hint == new_password {
        return Err("Password hint cannot match the password");
    }
    Ok(())
}

/// Validates a candidate recovery email address format before sending it to Telegram.
pub fn validate_recovery_email(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a recovery email address");
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err("Enter a valid recovery email address");
    };
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || trimmed.contains(' ') {
        return Err("Enter a valid recovery email address");
    }
    Ok(trimmed.to_owned())
}
