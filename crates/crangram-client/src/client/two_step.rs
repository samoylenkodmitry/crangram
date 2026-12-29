//! Client orchestration for two-step verification password creation, changes, disabling,
//! recovery email management, and forgotten password sign-in recovery (`A03`).

use std::fmt;

use crangram_crypto::{SrpParams, compute_new_password_hash, compute_srp_proof};
use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::fill_random;
use zeroize::Zeroize;

use super::{PendingRpc, TelegramClient, auth, format_rpc_error, tracked_rpc};
use crate::{
    AuthStage, DirtySlices, SensitiveText, TwoStepPasswordDraft, TwoStepState,
    validate_new_password, validate_recovery_email,
};

#[derive(Clone)]
pub(crate) enum PendingTwoStepMutation {
    SavePassword(TwoStepPasswordDraft),
    DisablePassword {
        current_password: SensitiveText,
    },
    SetRecoveryEmail {
        current_password: Option<SensitiveText>,
        email: String,
    },
}

impl fmt::Debug for PendingTwoStepMutation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SavePassword(draft) => f.debug_tuple("SavePassword").field(draft).finish(),
            Self::DisablePassword { .. } => f
                .debug_struct("DisablePassword")
                .field("current_password", &"<redacted>")
                .finish(),
            Self::SetRecoveryEmail {
                current_password,
                email,
            } => f
                .debug_struct("SetRecoveryEmail")
                .field(
                    "current_password",
                    &current_password.as_ref().map(|_| "<redacted>"),
                )
                .field("email", email)
                .finish(),
        }
    }
}

impl PendingTwoStepMutation {
    pub(crate) fn zeroize_secrets(&mut self) {
        match self {
            Self::SavePassword(draft) => zeroize_draft(draft),
            Self::DisablePassword { current_password } => {
                current_password.zeroize_in_place();
            }
            Self::SetRecoveryEmail {
                current_password, ..
            } => {
                if let Some(cur) = current_password.as_mut() {
                    cur.zeroize_in_place();
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum TwoStepApplySummary {
    Created {
        hint: String,
        email_pending: Option<String>,
    },
    Changed {
        hint: String,
        email_pending: Option<String>,
    },
    Disabled,
    RecoveryEmailSet {
        email: String,
    },
}

pub(crate) fn handle_request_login_recovery(c: &mut TelegramClient) {
    let AuthStage::EnterPassword { hint, has_recovery } = c.auth_stage.clone() else {
        return;
    };
    if c.auth_busy {
        return;
    }
    if !has_recovery {
        c.auth_error = Some("No recovery email is configured for this account".into());
        c.mark_dirty();
        return;
    }
    if !c.link.is_ready() {
        c.auth_error = Some("Reconnect to request a recovery code".into());
        c.mark_dirty();
        return;
    }
    c.auth_busy = true;
    c.auth_error = None;
    let req = functions::auth::RequestPasswordRecovery;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RequestPasswordRecovery { hint },
    ) {
        c.auth_busy = false;
        c.auth_error = Some(reason);
    }
    c.mark_dirty();
}

pub(crate) fn on_request_login_recovery_result(c: &mut TelegramClient, hint: String, body: &[u8]) {
    c.auth_busy = false;
    let Ok(resp) = types::auth::PasswordRecovery::from_bytes(body) else {
        c.auth_error = Some("Unexpected password recovery reply from Telegram".into());
        c.mark_dirty();
        return;
    };
    c.auth_error = None;
    c.auth_stage = AuthStage::RecoverPassword {
        hint,
        email_pattern: resp.email_pattern,
    };
    c.mark_dirty();
}

pub(crate) fn on_request_login_recovery_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.auth_busy = false;
    c.auth_error = Some(format_rpc_error(err));
    c.mark_dirty();
}

pub(crate) fn handle_submit_recovery_code(c: &mut TelegramClient, code: SensitiveText) {
    if !matches!(c.auth_stage, AuthStage::RecoverPassword { .. }) || c.auth_busy {
        return;
    }
    let trimmed = code.as_str().trim().to_owned();
    if trimmed.is_empty() {
        c.auth_error = Some("Enter the recovery code from your email".into());
        c.mark_dirty();
        return;
    }
    if !c.link.is_ready() {
        c.auth_error = Some("Reconnect to recover your account".into());
        c.mark_dirty();
        return;
    }
    c.auth_busy = true;
    c.auth_error = None;
    let req = functions::auth::RecoverPassword {
        code: trimmed,
        new_settings: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::RecoverPassword,
    ) {
        c.auth_busy = false;
        c.auth_error = Some(reason);
    }
    c.mark_dirty();
}

pub(crate) fn on_recover_password_result(c: &mut TelegramClient, body: &[u8]) {
    c.auth_busy = false;
    match enums::auth::Authorization::from_bytes(body) {
        Ok(authorization) => auth::finish_recovered_authorization(c, authorization),
        Err(_) => {
            c.auth_error = Some("Unexpected password recovery authorization reply".into());
            c.mark_dirty();
        }
    }
}

pub(crate) fn on_recover_password_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.auth_busy = false;
    c.auth_error = Some(format_rpc_error(err));
    c.mark_dirty();
}

pub(crate) fn handle_cancel_login_recovery(c: &mut TelegramClient) {
    if c.auth_busy {
        return;
    }
    if let AuthStage::RecoverPassword { hint, .. } = c.auth_stage.clone() {
        c.auth_error = None;
        c.auth_stage = AuthStage::EnterPassword {
            hint,
            has_recovery: true,
        };
        c.mark_dirty();
    }
}

pub(crate) fn handle_load_settings(c: &mut TelegramClient) {
    if c.two_step.loading {
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to load two-step verification settings");
        return;
    }
    c.two_step_seq = c.two_step_seq.wrapping_add(1);
    let seq = c.two_step_seq;
    c.two_step.loading = true;
    c.two_step.error = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetPassword,
        PendingRpc::GetTwoStepSettings { seq },
    ) {
        c.two_step.loading = false;
        c.two_step.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_settings_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.two_step_seq {
        return;
    }
    c.two_step.loading = false;
    let Ok(pwd) = types::account::Password::from_bytes(body) else {
        c.two_step.error = Some("Unexpected two-step settings reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_password_snapshot(&mut c.two_step, &pwd);
    c.two_step.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_load_settings_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.two_step_seq {
        return;
    }
    c.two_step.loading = false;
    c.two_step.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_save_password(c: &mut TelegramClient, mut draft: TwoStepPasswordDraft) {
    if !guard_mutation_ready(c) {
        zeroize_draft(&mut draft);
        return;
    }
    if c.two_step.has_password && draft.current_password.as_deref().is_none_or(str::is_empty) {
        zeroize_draft(&mut draft);
        set_error(c, "Enter your current two-step password");
        return;
    }
    if let Err(reason) = validate_new_password(&draft.new_password, &draft.hint) {
        zeroize_draft(&mut draft);
        set_error(c, reason);
        return;
    }
    if let Some(email) = draft.recovery_email.as_deref() {
        let trimmed = email.trim();
        if trimmed.is_empty() {
            draft.recovery_email = None;
        } else {
            match validate_recovery_email(trimmed) {
                Ok(valid) => draft.recovery_email = Some(valid),
                Err(reason) => {
                    zeroize_draft(&mut draft);
                    set_error(c, reason);
                    return;
                }
            }
        }
    }
    begin_challenged_mutation(c, PendingTwoStepMutation::SavePassword(draft));
}

pub(crate) fn handle_disable_password(c: &mut TelegramClient, mut current_password: SensitiveText) {
    if !guard_mutation_ready(c) {
        current_password.zeroize_in_place();
        return;
    }
    if !c.two_step.has_password {
        current_password.zeroize_in_place();
        set_error(c, "Two-step verification is already off");
        return;
    }
    if current_password.is_empty() {
        set_error(
            c,
            "Enter your current password to turn off two-step verification",
        );
        return;
    }
    begin_challenged_mutation(
        c,
        PendingTwoStepMutation::DisablePassword { current_password },
    );
}

pub(crate) fn handle_update_recovery_email(
    c: &mut TelegramClient,
    mut current_password: Option<SensitiveText>,
    email: String,
) {
    if !guard_mutation_ready(c) {
        if let Some(p) = current_password.as_mut() {
            p.zeroize_in_place();
        }
        return;
    }
    let valid_email = match validate_recovery_email(&email) {
        Ok(valid) => valid,
        Err(reason) => {
            if let Some(p) = current_password.as_mut() {
                p.zeroize_in_place();
            }
            set_error(c, reason);
            return;
        }
    };
    if c.two_step.has_password && current_password.as_deref().is_none_or(str::is_empty) {
        if let Some(p) = current_password.as_mut() {
            p.zeroize_in_place();
        }
        set_error(
            c,
            "Enter your current password to change the recovery email",
        );
        return;
    }
    begin_challenged_mutation(
        c,
        PendingTwoStepMutation::SetRecoveryEmail {
            current_password,
            email: valid_email,
        },
    );
}

fn begin_challenged_mutation(c: &mut TelegramClient, mut mutation: PendingTwoStepMutation) {
    if !c.link.is_ready() {
        mutation.zeroize_secrets();
        set_error(c, "Reconnect to update two-step verification");
        return;
    }
    c.two_step.busy = true;
    c.two_step.error = None;
    c.two_step.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::GetPassword,
        PendingRpc::GetPasswordForTwoStepMutation(Box::new(mutation)),
    ) {
        c.two_step.busy = false;
        c.two_step.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_mutation_challenge_result(
    c: &mut TelegramClient,
    mut mutation: PendingTwoStepMutation,
    body: &[u8],
) {
    let Ok(pwd) = types::account::Password::from_bytes(body) else {
        mutation.zeroize_secrets();
        c.two_step.busy = false;
        c.two_step.error = Some("Unexpected password challenge reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    apply_password_snapshot(&mut c.two_step, &pwd);

    let result = build_update_request(&pwd, &mutation);
    mutation.zeroize_secrets();
    let (req, summary) = match result {
        Ok(pair) => pair,
        Err(reason) => {
            c.two_step.busy = false;
            c.two_step.error = Some(reason);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };

    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::UpdateTwoStepSettings(Box::new(summary)),
    ) {
        c.two_step.busy = false;
        c.two_step.error = Some(reason);
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn on_mutation_challenge_error(
    c: &mut TelegramClient,
    mut mutation: PendingTwoStepMutation,
    err: &RpcErrorInfo,
) {
    mutation.zeroize_secrets();
    c.two_step.busy = false;
    c.two_step.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_settings_result(
    c: &mut TelegramClient,
    summary: TwoStepApplySummary,
    body: &[u8],
) {
    c.two_step.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.two_step.error = Some("Telegram declined updating two-step verification".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    match summary {
        TwoStepApplySummary::Created {
            hint,
            email_pending,
        } => {
            c.two_step.has_password = true;
            c.two_step.hint = hint;
            if email_pending.is_some() {
                c.two_step.email_unconfirmed_pattern = email_pending;
            }
            c.two_step.status_message = Some("Two-step verification password enabled".into());
        }
        TwoStepApplySummary::Changed {
            hint,
            email_pending,
        } => {
            c.two_step.has_password = true;
            c.two_step.hint = hint;
            if email_pending.is_some() {
                c.two_step.email_unconfirmed_pattern = email_pending;
            }
            c.two_step.status_message = Some("Two-step verification password updated".into());
        }
        TwoStepApplySummary::Disabled => {
            c.two_step.has_password = false;
            c.two_step.has_recovery = false;
            c.two_step.hint.clear();
            c.two_step.email_unconfirmed_pattern = None;
            c.two_step.status_message = Some("Two-step verification turned off".into());
        }
        TwoStepApplySummary::RecoveryEmailSet { email } => {
            c.two_step.email_unconfirmed_pattern = Some(email);
            c.two_step.status_message =
                Some("Verification code sent to your recovery email".into());
        }
    }
    c.two_step.completed_seq = c.two_step.completed_seq.wrapping_add(1);
    c.two_step.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_update_settings_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.two_step.busy = false;
    c.two_step.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_confirm_email(c: &mut TelegramClient, code: SensitiveText) {
    if !guard_mutation_ready(c) {
        return;
    }
    let trimmed = code.as_str().trim().to_owned();
    if trimmed.is_empty() {
        set_error(c, "Enter the email confirmation code");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to confirm recovery email");
        return;
    }
    c.two_step.busy = true;
    c.two_step.error = None;
    c.two_step.status_message = None;
    let req = functions::account::ConfirmPasswordEmail { code: trimmed };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ConfirmTwoStepEmail,
    ) {
        c.two_step.busy = false;
        c.two_step.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_confirm_email_result(c: &mut TelegramClient, body: &[u8]) {
    c.two_step.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.two_step.error = Some("Telegram declined confirming the recovery email".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.two_step.has_recovery = true;
    c.two_step.email_unconfirmed_pattern = None;
    c.two_step.completed_seq = c.two_step.completed_seq.wrapping_add(1);
    c.two_step.error = None;
    c.two_step.status_message = Some("Recovery email confirmed".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_resend_email(c: &mut TelegramClient) {
    if !guard_mutation_ready(c) {
        return;
    }
    if c.two_step.email_unconfirmed_pattern.is_none() {
        set_error(c, "No unconfirmed recovery email is pending");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to resend confirmation email");
        return;
    }
    c.two_step.busy = true;
    c.two_step.error = None;
    c.two_step.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::ResendPasswordEmail,
        PendingRpc::ResendTwoStepEmail,
    ) {
        c.two_step.busy = false;
        c.two_step.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_resend_email_result(c: &mut TelegramClient, body: &[u8]) {
    c.two_step.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.two_step.error = Some("Telegram declined resending the confirmation code".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.two_step.error = None;
    c.two_step.status_message = Some("Confirmation code resent".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_cancel_email(c: &mut TelegramClient) {
    if !guard_mutation_ready(c) {
        return;
    }
    if c.two_step.email_unconfirmed_pattern.is_none() {
        set_error(c, "No pending recovery email to cancel");
        return;
    }
    if !c.link.is_ready() {
        set_error(c, "Reconnect to cancel pending recovery email");
        return;
    }
    c.two_step.busy = true;
    c.two_step.error = None;
    c.two_step.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::account::CancelPasswordEmail,
        PendingRpc::CancelTwoStepEmail,
    ) {
        c.two_step.busy = false;
        c.two_step.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_cancel_email_result(c: &mut TelegramClient, body: &[u8]) {
    c.two_step.busy = false;
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.two_step.error = Some("Telegram declined cancelling the pending email".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.two_step.email_unconfirmed_pattern = None;
    c.two_step.completed_seq = c.two_step.completed_seq.wrapping_add(1);
    c.two_step.error = None;
    c.two_step.status_message = Some("Pending recovery email cancelled".into());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_email_action_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.two_step.busy = false;
    c.two_step.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    for rpc in c.pending_rpcs.values_mut() {
        if let PendingRpc::GetPasswordForTwoStepMutation(mutation) = rpc {
            mutation.zeroize_secrets();
        }
    }
    if c.two_step.loading || c.two_step.busy {
        c.two_step.loading = false;
        c.two_step.busy = false;
        c.two_step.error = Some("Disconnected from Telegram".into());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.two_step_seq = c.two_step_seq.wrapping_add(1);
    c.two_step = TwoStepState::default();
}

fn build_update_request(
    pwd: &types::account::Password,
    mutation: &PendingTwoStepMutation,
) -> Result<
    (
        functions::account::UpdatePasswordSettings,
        TwoStepApplySummary,
    ),
    String,
> {
    let current_check = match mutation {
        PendingTwoStepMutation::SavePassword(draft) => {
            build_current_password_check(pwd, draft.current_password.as_deref())?
        }
        PendingTwoStepMutation::DisablePassword { current_password } => {
            build_current_password_check(pwd, Some(current_password.as_str()))?
        }
        PendingTwoStepMutation::SetRecoveryEmail {
            current_password, ..
        } => build_current_password_check(pwd, current_password.as_deref())?,
    };

    match mutation {
        PendingTwoStepMutation::SavePassword(draft) => {
            let (new_algo, new_hash) =
                compute_new_kdf_and_hash(&pwd.new_algo, &draft.new_password)?;
            let hint = draft.hint.trim().to_owned();
            let email = draft.recovery_email.clone();
            let req = functions::account::UpdatePasswordSettings {
                password: current_check,
                new_settings: types::account::PasswordInputSettings {
                    new_algo: Some(new_algo),
                    new_password_hash: Some(new_hash),
                    hint: Some(hint.clone()),
                    email: email.clone(),
                    new_secure_settings: None,
                },
            };
            let summary = if pwd.has_password {
                TwoStepApplySummary::Changed {
                    hint,
                    email_pending: email,
                }
            } else {
                TwoStepApplySummary::Created {
                    hint,
                    email_pending: email,
                }
            };
            Ok((req, summary))
        }
        PendingTwoStepMutation::DisablePassword { .. } => {
            let req = functions::account::UpdatePasswordSettings {
                password: current_check,
                new_settings: types::account::PasswordInputSettings {
                    new_algo: Some(enums::PasswordKdfAlgo::Unknown(
                        types::PasswordKdfAlgoUnknown,
                    )),
                    new_password_hash: Some(Vec::new()),
                    hint: Some(String::new()),
                    email: Some(String::new()),
                    new_secure_settings: None,
                },
            };
            Ok((req, TwoStepApplySummary::Disabled))
        }
        PendingTwoStepMutation::SetRecoveryEmail { email, .. } => {
            let req = functions::account::UpdatePasswordSettings {
                password: current_check,
                new_settings: types::account::PasswordInputSettings {
                    new_algo: None,
                    new_password_hash: None,
                    hint: None,
                    email: Some(email.clone()),
                    new_secure_settings: None,
                },
            };
            Ok((
                req,
                TwoStepApplySummary::RecoveryEmailSet {
                    email: email.clone(),
                },
            ))
        }
    }
}

pub(super) fn build_current_password_check(
    pwd: &types::account::Password,
    current_password: Option<&str>,
) -> Result<enums::InputCheckPasswordSrp, String> {
    if !pwd.has_password {
        return Ok(enums::InputCheckPasswordSrp::InputCheckPasswordEmpty(
            types::InputCheckPasswordEmpty,
        ));
    }
    let Some(password) = current_password.filter(|p| !p.is_empty()) else {
        return Err("Enter your current two-step password".into());
    };
    let Some(enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(algo)) =
        pwd.current_algo.as_ref()
    else {
        return Err("Unsupported current 2FA KDF algorithm".into());
    };
    let (Some(srp_b), Some(srp_id)) = (pwd.srp_b.as_ref(), pwd.srp_id) else {
        return Err("Missing SRP challenge parameters".into());
    };
    let mut random_a = [0u8; 256];
    if fill_random(&mut random_a).is_err() {
        return Err("System entropy unavailable for SRP proof".into());
    }
    let params = SrpParams {
        salt1: algo.salt1.clone(),
        salt2: algo.salt2.clone(),
        g: algo.g,
        p: algo.p.clone(),
        srp_b: srp_b.clone(),
        srp_id,
    };
    let proof_res = compute_srp_proof(&params, password.as_bytes(), &random_a);
    random_a.zeroize();
    let proof = proof_res.map_err(|err| err.to_string())?;
    Ok(enums::InputCheckPasswordSrp::InputCheckPasswordSrp(
        types::InputCheckPasswordSrp {
            srp_id,
            a: proof.a.to_vec(),
            m1: proof.m1.to_vec(),
        },
    ))
}

fn compute_new_kdf_and_hash(
    server_new_algo: &enums::PasswordKdfAlgo,
    new_password: &str,
) -> Result<(enums::PasswordKdfAlgo, Vec<u8>), String> {
    let enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(algo) =
        server_new_algo
    else {
        return Err("Unsupported new 2FA KDF algorithm".into());
    };
    let mut extra_salt = [0u8; 32];
    if fill_random(&mut extra_salt).is_err() {
        return Err("System entropy unavailable for password salt".into());
    }
    let mut salt1 = algo.salt1.clone();
    salt1.extend_from_slice(&extra_salt);
    extra_salt.zeroize();

    let hash = compute_new_password_hash(
        &salt1,
        &algo.salt2,
        algo.g,
        &algo.p,
        new_password.as_bytes(),
    )
    .map_err(|err| err.to_string())?;
    let next_algo =
        enums::PasswordKdfAlgo::Sha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow(Box::new(
            types::PasswordKdfAlgoSha256Sha256Pbkdf2Hmacsha512iter100000Sha256ModPow {
                salt1,
                salt2: algo.salt2.clone(),
                g: algo.g,
                p: algo.p.clone(),
            },
        ));
    Ok((next_algo, hash.to_vec()))
}

fn apply_password_snapshot(state: &mut TwoStepState, pwd: &types::account::Password) {
    state.loaded = true;
    state.has_password = pwd.has_password;
    state.has_recovery = pwd.has_recovery;
    state.hint = pwd.hint.clone().unwrap_or_default();
    state.email_unconfirmed_pattern = pwd
        .email_unconfirmed_pattern
        .clone()
        .filter(|s| !s.is_empty());
    state.login_email_pattern = pwd.login_email_pattern.clone().filter(|s| !s.is_empty());
    state.pending_reset_date = pwd.pending_reset_date;
}

fn guard_mutation_ready(c: &mut TelegramClient) -> bool {
    if !c.two_step.loaded {
        set_error(c, "Load two-step verification settings first");
        return false;
    }
    !c.two_step.busy
}

fn zeroize_draft(draft: &mut TwoStepPasswordDraft) {
    if let Some(cur) = draft.current_password.as_mut() {
        cur.zeroize_in_place();
    }
    draft.new_password.zeroize_in_place();
}

fn set_error(c: &mut TelegramClient, msg: &str) {
    c.two_step.error = Some(msg.to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}
