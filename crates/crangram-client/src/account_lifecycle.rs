//! Phone number changes (`account.sendChangePhoneCode` / `account.changePhone`) and explicit
//! immediate account deletion (`account.deleteAccount`, `A10`).

/// Exact confirmation word required before immediate account deletion is authorized.
pub const DELETE_CONFIRMATION_PHRASE: &str = "DELETE";

/// Current stage of the phone number change verification workflow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PhoneChangeStage {
    /// Ready to enter a new international phone number.
    #[default]
    EnterPhone,
    /// Telegram sent a verification code to `phone_number`; awaiting code confirmation.
    VerifyCode {
        /// Target phone number being verified.
        phone_number: String,
        /// Human-readable code delivery channel (e.g. `"SMS"`, `"Telegram app"`).
        delivery_label: String,
        /// Optional cooldown before resending, in seconds.
        timeout_secs: Option<i32>,
    },
}

/// Public snapshot slice for phone number changes and immediate account deletion (`A10`).
///
/// Secrets (`phone_code_hash`, verification codes, and 2FA passwords) never enter this snapshot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountLifecycleState {
    /// Current step of the phone-change flow.
    pub phone_stage: PhoneChangeStage,
    /// True while a phone-change RPC (`sendChangePhoneCode`, `resendCode`, `changePhone`) is in flight.
    pub phone_busy: bool,
    /// Human-readable phone-change error message, if any.
    pub phone_error: Option<String>,
    /// Confirmation banner after a successful phone number update.
    pub phone_status: Option<String>,
    /// Monotonic counter incremented when a phone number change succeeds so UI clears code fields.
    pub phone_completed_seq: u64,
    /// True while an account-deletion password check or `account.deleteAccount` RPC is in flight.
    pub delete_busy: bool,
    /// True when Telegram reported that a two-step password is required to delete this account.
    pub delete_requires_password: bool,
    /// Optional two-step password hint reported by `account.getPassword`.
    pub delete_password_hint: Option<String>,
    /// Human-readable account-deletion error message, if any.
    pub delete_error: Option<String>,
}

/// Validates and normalizes a phone number entered for `account.sendChangePhoneCode`.
///
/// # Errors
///
/// Returns a static validation message when fewer than 5 digits are present or unsupported
/// characters appear.
pub fn validate_change_phone_number(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter the new phone number in international format");
    }
    let mut normalized = String::with_capacity(trimmed.len());
    let mut digits = 0usize;
    for (idx, ch) in trimmed.chars().enumerate() {
        if ch.is_ascii_digit() {
            normalized.push(ch);
            digits += 1;
        } else if ch == '+' && idx == 0 {
            normalized.push(ch);
        } else if matches!(ch, ' ' | '-' | '(' | ')') {
            continue;
        } else {
            return Err("Phone number can only contain digits, spaces, hyphens, and a leading +");
        }
    }
    if digits < 5 {
        return Err("Enter a full phone number including country code");
    }
    Ok(normalized)
}

/// Returns whether the user's typed confirmation matches [`DELETE_CONFIRMATION_PHRASE`].
#[must_use]
pub fn is_delete_confirmation_valid(input: &str) -> bool {
    input
        .trim()
        .eq_ignore_ascii_case(DELETE_CONFIRMATION_PHRASE)
}
