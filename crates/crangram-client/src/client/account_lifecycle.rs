//! Client orchestration for `A10`: phone number changes (`account.sendChangePhoneCode`,
//! `auth.resendCode`, `auth.cancelCode`, `account.changePhone`) and explicit immediate account
//! deletion (`account.deleteAccount` with SRP 2FA verification).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use zeroize::Zeroizing;

use super::{PendingRpc, TelegramClient, auth, format_rpc_error, two_step};
use crate::{
    AccountLifecycleState, DirtySlices, PhoneChangeStage, SensitiveText,
    is_delete_confirmation_valid, updates::extract_user_record, validate_change_phone_number,
};

pub(crate) struct PendingAccountDelete {
    pub(crate) reason: String,
    pub(crate) password: Option<SensitiveText>,
}

#[derive(Default)]
pub(crate) struct AccountLifecycleStore {
    pub(crate) state: AccountLifecycleState,
    phone_challenge_number: Option<String>,
    phone_code_hash: Option<Zeroizing<String>>,
    pub(crate) phone_seq: u64,
    pub(crate) delete_seq: u64,
}

impl AccountLifecycleStore {
    pub(crate) fn clear(&mut self) {
        self.state = AccountLifecycleState::default();
        self.phone_challenge_number = None;
        self.phone_code_hash = None;
        self.phone_seq = self.phone_seq.wrapping_add(1);
        self.delete_seq = self.delete_seq.wrapping_add(1);
    }

    fn clear_phone_challenge(&mut self) {
        self.phone_challenge_number = None;
        self.phone_code_hash = None;
        self.state.phone_stage = PhoneChangeStage::EnterPhone;
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if c.account_lifecycle.state.phone_busy {
        c.account_lifecycle.state.phone_busy = false;
        c.account_lifecycle.state.phone_error =
            Some("Disconnected before phone change completed".to_owned());
        c.account_lifecycle.phone_seq = c.account_lifecycle.phone_seq.wrapping_add(1);
        changed = true;
    }
    if c.account_lifecycle.state.delete_busy {
        c.account_lifecycle.state.delete_busy = false;
        c.account_lifecycle.state.delete_error =
            Some("Disconnected before account deletion completed".to_owned());
        c.account_lifecycle.delete_seq = c.account_lifecycle.delete_seq.wrapping_add(1);
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
    }
}

pub(crate) fn handle_send_change_phone_code(c: &mut TelegramClient, raw_phone: String) {
    if c.account_lifecycle.state.phone_busy {
        return;
    }
    let phone = match validate_change_phone_number(&raw_phone) {
        Ok(p) => p,
        Err(msg) => {
            c.account_lifecycle.state.phone_error = Some(msg.to_owned());
            c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
            return;
        }
    };
    if !c.link.is_ready() {
        c.account_lifecycle.state.phone_error =
            Some("Reconnect before changing your phone number".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }

    c.account_lifecycle.phone_seq = c.account_lifecycle.phone_seq.wrapping_add(1);
    let seq = c.account_lifecycle.phone_seq;
    c.account_lifecycle.state.phone_busy = true;
    c.account_lifecycle.state.phone_error = None;
    c.account_lifecycle.state.phone_status = None;

    let req = functions::account::SendChangePhoneCode {
        phone_number: phone.clone(),
        settings: code_settings(),
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::SendChangePhoneCode {
            phone_number: phone,
            seq,
        },
    );
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn on_change_phone_code_sent(
    c: &mut TelegramClient,
    phone_number: String,
    seq: u64,
    body: &[u8],
) {
    if seq != c.account_lifecycle.phone_seq {
        return;
    }
    c.account_lifecycle.state.phone_busy = false;
    let Ok(sent) = enums::auth::SentCode::from_bytes(body) else {
        c.account_lifecycle.state.phone_error =
            Some("Unexpected response while sending phone verification code".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    };
    match sent {
        enums::auth::SentCode::SentCode(sc) => {
            let delivery_label = sent_code_delivery_label(&sc.r#type);
            c.account_lifecycle.phone_challenge_number = Some(phone_number.clone());
            c.account_lifecycle.phone_code_hash = Some(Zeroizing::new(sc.phone_code_hash));
            c.account_lifecycle.state.phone_stage = PhoneChangeStage::VerifyCode {
                phone_number,
                delivery_label,
                timeout_secs: sc.timeout,
            };
            c.account_lifecycle.state.phone_error = None;
        }
        enums::auth::SentCode::PaymentRequired(_) => {
            c.account_lifecycle.state.phone_error = Some(
                "Telegram requires a payment to send this verification code. CranGram does not authorize paid verification.".to_owned(),
            );
        }
        enums::auth::SentCode::Success(_) => {
            c.account_lifecycle.clear_phone_challenge();
            c.account_lifecycle.state.phone_status = Some("Phone verification accepted".to_owned());
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn handle_resend_change_phone_code(c: &mut TelegramClient) {
    if c.account_lifecycle.state.phone_busy {
        return;
    }
    let (Some(phone_number), Some(hash)) = (
        c.account_lifecycle.phone_challenge_number.clone(),
        c.account_lifecycle
            .phone_code_hash
            .as_ref()
            .map(|h| h.to_string()),
    ) else {
        c.account_lifecycle.state.phone_error =
            Some("Request a verification code first".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    };
    if !c.link.is_ready() {
        c.account_lifecycle.state.phone_error =
            Some("Reconnect before resending the code".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }

    c.account_lifecycle.phone_seq = c.account_lifecycle.phone_seq.wrapping_add(1);
    let seq = c.account_lifecycle.phone_seq;
    c.account_lifecycle.state.phone_busy = true;
    c.account_lifecycle.state.phone_error = None;

    let req = functions::auth::ResendCode {
        phone_number: phone_number.clone(),
        phone_code_hash: hash,
        reason: None,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::ResendChangePhoneCode { phone_number, seq },
    );
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn handle_cancel_change_phone_code(c: &mut TelegramClient) {
    let phone_opt = c.account_lifecycle.phone_challenge_number.take();
    let hash_opt = c.account_lifecycle.phone_code_hash.take();
    c.account_lifecycle.phone_seq = c.account_lifecycle.phone_seq.wrapping_add(1);
    c.account_lifecycle.state.phone_busy = false;
    c.account_lifecycle.state.phone_error = None;
    c.account_lifecycle.state.phone_stage = PhoneChangeStage::EnterPhone;

    if let (Some(phone_number), Some(hash)) = (phone_opt, hash_opt)
        && c.link.is_ready()
    {
        let req = functions::auth::CancelCode {
            phone_number,
            phone_code_hash: hash.to_string(),
        };
        c.send_rpc_tracked(&req, PendingRpc::CancelChangePhoneCode);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn handle_confirm_change_phone(c: &mut TelegramClient, code: SensitiveText) {
    if c.account_lifecycle.state.phone_busy {
        return;
    }
    let trimmed_code = code.as_str().trim().to_owned();
    if trimmed_code.is_empty() {
        c.account_lifecycle.state.phone_error = Some("Enter the verification code".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }
    let (Some(phone_number), Some(hash)) = (
        c.account_lifecycle.phone_challenge_number.clone(),
        c.account_lifecycle
            .phone_code_hash
            .as_ref()
            .map(|h| h.to_string()),
    ) else {
        c.account_lifecycle.state.phone_error =
            Some("Verification challenge expired — request a new code".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    };
    if !c.link.is_ready() {
        c.account_lifecycle.state.phone_error =
            Some("Reconnect before confirming the phone change".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }

    c.account_lifecycle.phone_seq = c.account_lifecycle.phone_seq.wrapping_add(1);
    let seq = c.account_lifecycle.phone_seq;
    c.account_lifecycle.state.phone_busy = true;
    c.account_lifecycle.state.phone_error = None;

    let req = functions::account::ChangePhone {
        phone_number: phone_number.clone(),
        phone_code_hash: hash,
        phone_code: trimmed_code,
    };
    c.send_rpc_tracked(&req, PendingRpc::ConfirmChangePhone { phone_number, seq });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn on_change_phone_confirmed(
    c: &mut TelegramClient,
    requested_phone: String,
    seq: u64,
    body: &[u8],
) {
    if seq != c.account_lifecycle.phone_seq {
        return;
    }
    c.account_lifecycle.state.phone_busy = false;
    let Ok(user) = enums::User::from_bytes(body) else {
        c.account_lifecycle.state.phone_error =
            Some("Unexpected response confirming phone number change".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    };

    let updated_phone = match &user {
        enums::User::User(u) => {
            if let Some(mut rec) = extract_user_record(&user, 0) {
                let phone = u
                    .phone
                    .clone()
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| requested_phone.clone());
                rec.phone = Some(phone.clone());
                c.users.insert(rec.id, rec);
                phone
            } else {
                requested_phone
            }
        }
        enums::User::Empty(_) => {
            if let Some(uid) = c.session.user_id
                && let Some(rec) = c.users.get_mut(&uid)
            {
                rec.phone = Some(requested_phone.clone());
            }
            requested_phone
        }
    };

    c.account_lifecycle.clear_phone_challenge();
    c.account_lifecycle.state.phone_error = None;
    c.account_lifecycle.state.phone_completed_seq = c
        .account_lifecycle
        .state
        .phone_completed_seq
        .wrapping_add(1);
    c.account_lifecycle.state.phone_status =
        Some(format!("Phone number updated to {updated_phone}"));
    c.mark_dirty_slices(DirtySlices::PROFILE.union(DirtySlices::ACCOUNT_LIFECYCLE));
}

pub(crate) fn on_phone_change_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.account_lifecycle.phone_seq {
        return;
    }
    c.account_lifecycle.state.phone_busy = false;
    c.account_lifecycle.state.phone_error = Some(friendly_phone_error(error));
    if error.message == "PHONE_CODE_EXPIRED" {
        c.account_lifecycle.clear_phone_challenge();
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn handle_delete_account(
    c: &mut TelegramClient,
    confirmation_phrase: String,
    reason: String,
    password: Option<SensitiveText>,
) {
    if c.account_lifecycle.state.delete_busy {
        return;
    }
    if !is_delete_confirmation_valid(&confirmation_phrase) {
        c.account_lifecycle.state.delete_error =
            Some("Type DELETE to confirm permanent account deletion".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }
    if !c.link.is_ready() {
        c.account_lifecycle.state.delete_error =
            Some("Reconnect before deleting your account".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    }

    c.account_lifecycle.delete_seq = c.account_lifecycle.delete_seq.wrapping_add(1);
    let seq = c.account_lifecycle.delete_seq;
    c.account_lifecycle.state.delete_busy = true;
    c.account_lifecycle.state.delete_error = None;

    let pending = PendingAccountDelete {
        reason: reason.trim().to_owned(),
        password,
    };
    c.send_rpc_tracked(
        &functions::account::GetPassword,
        PendingRpc::GetPasswordForAccountDelete {
            seq,
            pending: Box::new(pending),
        },
    );
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn on_delete_password_params(
    c: &mut TelegramClient,
    seq: u64,
    pending: PendingAccountDelete,
    body: &[u8],
) {
    if seq != c.account_lifecycle.delete_seq {
        return;
    }
    let Ok(pwd) = types::account::Password::from_bytes(body) else {
        c.account_lifecycle.state.delete_busy = false;
        c.account_lifecycle.state.delete_error =
            Some("Unable to verify account two-step status".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
        return;
    };

    c.account_lifecycle.state.delete_requires_password = pwd.has_password;
    c.account_lifecycle.state.delete_password_hint = pwd.hint.clone().filter(|h| !h.is_empty());

    let srp_password = if pwd.has_password {
        let Some(ref secret) = pending.password else {
            c.account_lifecycle.state.delete_busy = false;
            c.account_lifecycle.state.delete_error =
                Some("Enter your two-step verification password to delete this account".to_owned());
            c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
            return;
        };
        match two_step::build_current_password_check(&pwd, Some(secret.as_str())) {
            Ok(check) => Some(check),
            Err(err) => {
                c.account_lifecycle.state.delete_busy = false;
                c.account_lifecycle.state.delete_error = Some(err);
                c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
                return;
            }
        }
    } else {
        None
    };

    let req = functions::account::DeleteAccount {
        reason: pending.reason,
        password: srp_password,
    };
    c.send_rpc_tracked(&req, PendingRpc::DeleteAccount { seq });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn on_delete_account_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.account_lifecycle.delete_seq {
        return;
    }
    if matches!(bool::from_bytes(body), Ok(true)) {
        if let Some(account) = c.session.account_key()
            && crate::storage::giveaway::forget_account(account).is_err()
        {
            log::warn!("Could not remove giveaway reminders on account deletion");
        }
        auth::clear_local_auth_state(c);
        c.status_banner = Some("Telegram account permanently deleted".to_owned());
        c.mark_dirty();
        return;
    }
    c.account_lifecycle.state.delete_busy = false;
    c.account_lifecycle.state.delete_error =
        Some("Telegram declined the account deletion request".to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

pub(crate) fn on_delete_account_error(c: &mut TelegramClient, seq: u64, error: &RpcErrorInfo) {
    if seq != c.account_lifecycle.delete_seq {
        return;
    }
    c.account_lifecycle.state.delete_busy = false;
    if error.message == "SESSION_PASSWORD_NEEDED" {
        c.account_lifecycle.state.delete_requires_password = true;
    }
    c.account_lifecycle.state.delete_error = Some(friendly_delete_error(error));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_LIFECYCLE);
}

fn code_settings() -> types::CodeSettings {
    types::CodeSettings {
        allow_flashcall: false,
        current_number: false,
        allow_app_hash: false,
        allow_missed_call: false,
        allow_firebase: false,
        unknown_number: false,
        logout_tokens: None,
        token: None,
        app_sandbox: None,
    }
}

fn sent_code_delivery_label(kind: &enums::auth::SentCodeType) -> String {
    match kind {
        enums::auth::SentCodeType::App(_) => "Telegram app".to_owned(),
        enums::auth::SentCodeType::Sms(_)
        | enums::auth::SentCodeType::SmsWord(_)
        | enums::auth::SentCodeType::SmsPhrase(_)
        | enums::auth::SentCodeType::FirebaseSms(_) => "SMS".to_owned(),
        enums::auth::SentCodeType::Call(_) => "Phone call".to_owned(),
        enums::auth::SentCodeType::FlashCall(_) | enums::auth::SentCodeType::MissedCall(_) => {
            "Missed call".to_owned()
        }
        enums::auth::SentCodeType::FragmentSms(_) => "Fragment".to_owned(),
        enums::auth::SentCodeType::EmailCode(_) => "Email".to_owned(),
        enums::auth::SentCodeType::SetUpEmailRequired(_) => "Email setup required".to_owned(),
    }
}

fn friendly_phone_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "PHONE_NUMBER_OCCUPIED" => "That phone number is already registered on Telegram".to_owned(),
        "PHONE_NUMBER_INVALID" => "Invalid phone number format".to_owned(),
        "PHONE_CODE_INVALID" => "Incorrect verification code".to_owned(),
        "PHONE_CODE_EXPIRED" => "Verification code expired — request a new code".to_owned(),
        "FRESH_CHANGE_PHONE_FORBIDDEN" => {
            "Wait until this session is trusted before changing your phone number".to_owned()
        }
        _ => format_rpc_error(error),
    }
}

fn friendly_delete_error(error: &RpcErrorInfo) -> String {
    match error.message.as_str() {
        "SESSION_PASSWORD_NEEDED" => {
            "Enter your two-step verification password to confirm account deletion".to_owned()
        }
        "PASSWORD_HASH_INVALID" => "Incorrect two-step verification password".to_owned(),
        msg if msg.starts_with("2FA_CONFIRM_WAIT_") => {
            "Telegram requires a waiting period before deleting a two-step protected account"
                .to_owned()
        }
        _ => format_rpc_error(error),
    }
}
