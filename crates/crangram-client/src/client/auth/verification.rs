//! Sign-in challenges stay in the client. The UI sees only prompts and deadlines.
use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_ms;

use super::{
    AuthStage, CodeDelivery, PendingRpc, PhoneChallenge, TelegramClient, fail_request,
    finish_authorization, send_auth_rpc,
};
use crate::{LoginEmailReset, ResendMethod, ResendOption};

#[derive(Debug, Clone, Copy)]
pub(crate) enum VerificationRpc {
    Resend,
    SendEmail,
    VerifyEmail,
    ResetEmail,
}

fn next_revision(next: &mut u64) -> u64 {
    let revision = *next;
    *next = revision.wrapping_add(1);
    revision
}

// The pending date is absolute. The availability period starts with this challenge.
// https://core.telegram.org/constructor/auth.sentCodeTypeEmailCode
fn reset_offer(method: &types::auth::SentCodeTypeEmailCode) -> Option<LoginEmailReset> {
    if let Some(date) = method.reset_pending_date {
        let seconds = u64::try_from(date).ok().filter(|&s| s > 0)?;
        return Some(LoginEmailReset::PendingUntil(seconds * 1000));
    }
    let seconds = u64::try_from(method.reset_available_period?).ok()?;
    Some(LoginEmailReset::AvailableAt(
        unix_time_ms().saturating_add(seconds * 1000),
    ))
}

fn delivery(method: enums::auth::SentCodeType) -> CodeDelivery {
    use enums::auth::SentCodeType as Method;
    match method {
        Method::App(v) => CodeDelivery::App(v.length),
        Method::Call(v) => CodeDelivery::Call(v.length),
        Method::Sms(v) => CodeDelivery::Sms(v.length),
        Method::FlashCall(v) => CodeDelivery::FlashCall(v.pattern),
        Method::MissedCall(v) => CodeDelivery::MissedCall(v.prefix, v.length),
        Method::SmsWord(v) => CodeDelivery::Word(v.beginning),
        Method::SmsPhrase(v) => CodeDelivery::Phrase(v.beginning),
        Method::FragmentSms(v) => CodeDelivery::Fragment(v.url, v.length),
        Method::FirebaseSms(_) => CodeDelivery::Firebase,
        Method::EmailCode(v) => match reset_offer(&v) {
            Some(reset) => CodeDelivery::EmailWithReset {
                pattern: v.email_pattern,
                length: v.length,
                reset,
            },
            None => CodeDelivery::Email(v.email_pattern, v.length),
        },
        Method::SetUpEmailRequired(_) => CodeDelivery::SetUpEmail,
    }
}

fn fallback(next: enums::auth::CodeType, timeout: Option<i32>) -> ResendOption {
    use enums::auth::CodeType as Next;
    let method = match next {
        Next::Sms(_) => ResendMethod::Sms,
        Next::Call(_) => ResendMethod::Call,
        Next::FlashCall(_) => ResendMethod::FlashCall,
        Next::MissedCall(_) => ResendMethod::MissedCall,
        Next::FragmentSms(_) => ResendMethod::Fragment,
    };
    let seconds = timeout
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or_default();
    ResendOption {
        method,
        available_at_ms: unix_time_ms().saturating_add(seconds * 1000),
    }
}

pub(super) fn apply(c: &mut TelegramClient, phone: String, response: enums::auth::SentCode) {
    match response {
        enums::auth::SentCode::SentCode(sent) => {
            let revision = next_revision(&mut c.next_challenge_revision);
            c.phone_challenge = Some(PhoneChallenge {
                phone: phone.clone(),
                hash: zeroize::Zeroizing::new(sent.phone_code_hash),
            });
            c.auth_stage = AuthStage::EnterCode {
                phone, delivery: delivery(sent.r#type), revision,
                resend: sent.next_type.map(|m| fallback(m, sent.timeout)),
            };
            c.auth_error = None;
            c.mark_dirty();
        }
        enums::auth::SentCode::Success(success) => finish_authorization(c, success.authorization),
        enums::auth::SentCode::PaymentRequired(_) => fail_request(c,
            "Telegram requires a payment to send this code. CranGram does not support this purchase.".into(),
        ),
    }
}

impl PhoneChallenge {
    fn email_purpose(&self) -> enums::EmailVerifyPurpose {
        enums::EmailVerifyPurpose::LoginSetup(types::EmailVerifyPurposeLoginSetup {
            phone_number: self.phone.clone(),
            phone_code_hash: self.hash.to_string(),
        })
    }
}

pub(super) fn email_code(code: String) -> enums::EmailVerification {
    enums::EmailVerification::Code(types::EmailVerificationCode { code })
}

fn request(c: &mut TelegramClient, rpc: &impl TlFunction, kind: VerificationRpc) {
    if c.auth_busy || !c.link.is_ready() {
        return;
    }
    c.auth_busy = true;
    c.auth_error = None;
    send_auth_rpc(c, rpc, PendingRpc::Verification(kind));
    c.mark_dirty();
}

pub(in crate::client) fn resend(c: &mut TelegramClient) {
    let (
        AuthStage::EnterCode {
            resend: Some(option),
            delivery,
            ..
        },
        Some(challenge),
    ) = (&c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    if unix_time_ms() < option.available_at_ms {
        return;
    }
    let rpc = functions::auth::ResendCode {
        phone_number: challenge.phone.clone(),
        phone_code_hash: challenge.hash.to_string(),
        reason: matches!(delivery, CodeDelivery::Firebase)
            .then(|| "Device attestation unavailable".to_owned()),
    };
    request(c, &rpc, VerificationRpc::Resend);
}

pub(in crate::client) fn reset_email(
    c: &mut TelegramClient,
    confirmed: u64,
    offer: LoginEmailReset,
) {
    let (
        AuthStage::EnterCode {
            delivery: CodeDelivery::EmailWithReset { reset, .. },
            revision,
            ..
        },
        Some(challenge),
    ) = (&c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    if *revision != confirmed || *reset != offer || unix_time_ms() < reset.deadline() {
        return;
    }
    let rpc = functions::auth::ResetLoginEmail {
        phone_number: challenge.phone.clone(),
        phone_code_hash: challenge.hash.to_string(),
    };
    request(c, &rpc, VerificationRpc::ResetEmail);
}

pub(in crate::client) fn on_reset_error(
    c: &mut TelegramClient,
    error: &crangram_mtproto::RpcErrorInfo,
) {
    let message = match error.message.as_str() {
        "TASK_ALREADY_EXISTS" => {
            "Telegram already has a pending reset. Request a new sign-in code to see its status."
        }
        "EMAIL_INSTALL_MISSING" => "Telegram could not find a login email to reset.",
        _ => return super::on_auth_error(c, error),
    };
    // Retire this offer without invalidating the pending code or requesting another reset.
    if let AuthStage::EnterCode { delivery, .. } = &mut c.auth_stage
        && let CodeDelivery::EmailWithReset {
            pattern, length, ..
        } = delivery
    {
        *delivery = CodeDelivery::Email(std::mem::take(pattern), *length);
    }
    fail_request(c, message.into());
}

pub(in crate::client) fn submit_email(c: &mut TelegramClient, email: String) {
    let (
        AuthStage::EnterCode {
            delivery: CodeDelivery::SetUpEmail,
            ..
        },
        Some(challenge),
    ) = (&c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    if email.trim().is_empty() {
        return;
    }
    let rpc = functions::account::SendVerifyEmailCode {
        purpose: challenge.email_purpose(),
        email: email.trim().to_owned(),
    };
    request(c, &rpc, VerificationRpc::SendEmail);
}

pub(super) fn confirm_email(c: &mut TelegramClient, code: String) {
    let Some(challenge) = &c.phone_challenge else {
        return;
    };
    if code.trim().is_empty() {
        return;
    }
    let rpc = functions::account::VerifyEmail {
        purpose: challenge.email_purpose(),
        verification: email_code(code.trim().to_owned()),
    };
    request(c, &rpc, VerificationRpc::VerifyEmail);
}

pub(in crate::client) fn change_email(c: &mut TelegramClient) {
    if !c.auth_busy
        && let AuthStage::EnterCode {
            delivery, revision, ..
        } = &mut c.auth_stage
        && matches!(delivery, CodeDelivery::ConfirmEmail(..))
    {
        *delivery = CodeDelivery::SetUpEmail;
        *revision = next_revision(&mut c.next_challenge_revision);
        c.auth_error = None;
        c.mark_dirty();
    }
}

pub(in crate::client) fn on_verification(
    c: &mut TelegramClient,
    kind: VerificationRpc,
    body: &[u8],
) {
    c.auth_busy = false;
    let (
        AuthStage::EnterCode {
            delivery, revision, ..
        },
        Some(challenge),
    ) = (&mut c.auth_stage, &c.phone_challenge)
    else {
        return;
    };
    match kind {
        VerificationRpc::Resend | VerificationRpc::ResetEmail => {
            super::on_send_code(c, challenge.phone.clone(), body)
        }
        VerificationRpc::SendEmail => {
            let Ok(sent) = types::account::SentEmailCode::from_bytes(body) else {
                return fail_request(c, "Could not send an email code".into());
            };
            *delivery = CodeDelivery::ConfirmEmail(sent.email_pattern, sent.length);
            *revision = next_revision(&mut c.next_challenge_revision);
            c.auth_error = None;
            c.mark_dirty();
        }
        VerificationRpc::VerifyEmail => {
            let Ok(enums::account::EmailVerified::Login(login)) =
                enums::account::EmailVerified::from_bytes(body)
            else {
                return fail_request(c, "Unexpected email verification response".into());
            };
            apply(c, challenge.phone.clone(), login.sent_code);
        }
    }
}
