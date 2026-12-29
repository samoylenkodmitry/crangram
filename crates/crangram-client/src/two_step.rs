//! Two-step verification password creation, changes, disabling, recovery email management,
//! and forgotten password recovery (`A03`).

/// Minimum non-empty password length enforced locally before issuing SRP RPCs.
pub const MIN_TWO_STEP_PASSWORD_CHARS: usize = 1;
/// Maximum hint length accepted locally for two-step verification.
pub const MAX_TWO_STEP_HINT_CHARS: usize = 128;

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
    /// Transient confirmation banner for two-step verification actions.
    pub status_message: Option<String>,
    /// Transient error message for two-step verification actions.
    pub error: Option<String>,
}

/// Draft payload for creating or changing the account's two-step verification password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwoStepPasswordDraft {
    /// Current password (required when `has_password` is true, omitted when creating).
    pub current_password: Option<String>,
    /// New two-step verification password.
    pub new_password: String,
    /// Optional password hint (must not equal the password).
    pub hint: String,
    /// Optional recovery email address to attach or update simultaneously.
    pub recovery_email: Option<String>,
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
