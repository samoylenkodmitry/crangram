// Telegram Passkey sign-in (`auth.initPasskeyLogin`, `auth.finishPasskeyLogin`) and
// account passkey management (`account.getPasskeys`, `account.initPasskeyRegistration`,
// `account.registerPasskey`, `account.deletePasskey`) (`A04`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient,
    auth::{self, PendingAuthRetry},
};
use crate::{
    model::{AuthStage, DirtySlices},
    passkeys::{
        PasskeyEntry, PasskeyLoginAssertion, PasskeyRegistrationCredential, parse_passkey_challenge,
    },
    updates::format_rpc_error,
};

pub(super) fn load_passkeys(c: &mut TelegramClient) {
    c.passkeys.loading = true;
    c.passkeys.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    c.send_rpc_tracked(&functions::account::GetPasskeys, PendingRpc::LoadPasskeys);
}

pub(super) fn init_registration(c: &mut TelegramClient) {
    c.passkeys.busy = true;
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    c.send_rpc_tracked(
        &functions::account::InitPasskeyRegistration,
        PendingRpc::InitPasskeyRegistration,
    );
}

pub(super) fn register_passkey(c: &mut TelegramClient, credential: PasskeyRegistrationCredential) {
    let id = credential.id.trim().to_owned();
    let raw_id = credential.raw_id.trim().to_owned();
    let client_data_json = credential.client_data_json.trim().to_owned();
    if id.is_empty()
        || raw_id.is_empty()
        || client_data_json.is_empty()
        || credential.attestation_data.is_empty()
    {
        c.passkeys.error = Some(
            "Provide credential ID, raw ID, client data JSON, and attestation data.".to_owned(),
        );
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.passkeys.busy = true;
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::account::RegisterPasskey {
        credential: types::InputPasskeyCredentialPublicKey {
            id,
            raw_id,
            response: enums::InputPasskeyResponse::Register(types::InputPasskeyResponseRegister {
                client_data: types::DataJson {
                    data: client_data_json,
                },
                attestation_data: credential.attestation_data,
            }),
        },
    };
    c.send_rpc_tracked(&req, PendingRpc::RegisterPasskey);
}

pub(super) fn cancel_registration(c: &mut TelegramClient) {
    c.passkeys.pending_registration = None;
    c.passkeys.busy = false;
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn delete_passkey(c: &mut TelegramClient, id: String) {
    let trimmed = id.trim().to_owned();
    if trimmed.is_empty() {
        return;
    }
    c.passkeys.deleting_id = Some(trimmed.clone());
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
    let req = functions::account::DeletePasskey {
        id: trimmed.clone(),
    };
    c.send_rpc_tracked(&req, PendingRpc::DeletePasskey { id: trimmed });
}

pub(super) fn init_login(c: &mut TelegramClient) {
    if !matches!(c.auth_stage, AuthStage::EnterPhone { .. }) {
        return;
    }
    if c.session.api_id <= 0 || c.session.api_hash.trim().is_empty() {
        let msg = "Configure valid API credentials before signing in with a passkey.".to_owned();
        c.passkeys.error = Some(msg.clone());
        c.auth_error = Some(msg);
        c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
        return;
    }
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.auth_error = None;
    c.passkeys.busy = true;
    c.auth_busy = true;
    if !c.link.is_ready() {
        c.pending_auth_retry = Some(PendingAuthRetry::InitPasskeyLogin);
        c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
        return;
    }
    send_init_login_rpc(c);
}

pub(crate) fn send_init_login_rpc(c: &mut TelegramClient) {
    c.passkeys.busy = true;
    c.auth_busy = true;
    c.passkeys.error = None;
    c.auth_error = None;
    c.pending_auth_retry = Some(PendingAuthRetry::InitPasskeyLogin);
    let req = functions::auth::InitPasskeyLogin {
        api_id: c.session.api_id,
        api_hash: c.session.api_hash.clone(),
    };
    if let Err(reason) = super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::InitPasskeyLogin,
    ) {
        fail_login(c, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
}

pub(super) fn finish_login(c: &mut TelegramClient, assertion: PasskeyLoginAssertion) {
    if !matches!(c.auth_stage, AuthStage::EnterPhone { .. }) {
        return;
    }
    if assertion.id.trim().is_empty()
        || assertion.raw_id.trim().is_empty()
        || assertion.client_data_json.trim().is_empty()
        || assertion.authenticator_data.is_empty()
        || assertion.signature.is_empty()
        || assertion.user_handle.trim().is_empty()
    {
        fail_login(
            c,
            "Provide credential ID, raw ID, client data, authenticator data, signature, and user handle."
                .to_owned(),
        );
        return;
    }
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.auth_error = None;
    c.passkeys.busy = true;
    c.auth_busy = true;
    if !c.link.is_ready() {
        c.pending_auth_retry = Some(PendingAuthRetry::FinishPasskeyLogin {
            assertion: Box::new(assertion),
        });
        c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
        return;
    }
    send_finish_login_rpc(c, assertion);
}

pub(crate) fn send_finish_login_rpc(c: &mut TelegramClient, assertion: PasskeyLoginAssertion) {
    c.passkeys.busy = true;
    c.auth_busy = true;
    c.passkeys.error = None;
    c.auth_error = None;
    let (from_dc_id, from_auth_key_id) = match assertion.migration_origin {
        Some((dc_id, auth_key_id)) => (Some(dc_id), Some(auth_key_id)),
        None => (None, None),
    };
    let req = functions::auth::FinishPasskeyLogin {
        credential: types::InputPasskeyCredentialPublicKey {
            id: assertion.id.trim().to_owned(),
            raw_id: assertion.raw_id.trim().to_owned(),
            response: enums::InputPasskeyResponse::Login(Box::new(
                types::InputPasskeyResponseLogin {
                    client_data: types::DataJson {
                        data: assertion.client_data_json.trim().to_owned(),
                    },
                    authenticator_data: assertion.authenticator_data.clone(),
                    signature: assertion.signature.clone(),
                    user_handle: assertion.user_handle.trim().to_owned(),
                },
            )),
        },
        from_dc_id,
        from_auth_key_id,
    };
    if let Err(reason) = super::tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::FinishPasskeyLogin {
            assertion: Box::new(assertion),
        },
    ) {
        fail_login(c, reason);
        return;
    }
    c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
}

pub(super) fn cancel_login(c: &mut TelegramClient) {
    c.passkeys.pending_login = None;
    c.passkeys.busy = false;
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    if matches!(
        c.pending_auth_retry,
        Some(PendingAuthRetry::InitPasskeyLogin | PendingAuthRetry::FinishPasskeyLogin { .. })
    ) {
        c.pending_auth_retry = None;
    }
    c.pending_rpcs.retain(|_, rpc| {
        !matches!(
            rpc,
            PendingRpc::InitPasskeyLogin | PendingRpc::FinishPasskeyLogin { .. }
        )
    });
    if matches!(c.auth_stage, AuthStage::EnterPhone { .. }) {
        c.auth_busy = false;
        c.auth_error = None;
    }
    c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
}

pub(super) fn on_passkeys_loaded(c: &mut TelegramClient, body: &[u8]) {
    c.passkeys.loading = false;
    match types::account::Passkeys::from_bytes(body) {
        Ok(list) => {
            c.passkeys.loaded = true;
            c.passkeys.passkeys = list.passkeys.into_iter().map(map_passkey).collect();
            c.passkeys.error = None;
        }
        Err(err) => {
            c.passkeys.error = Some(format!("Failed to decode passkeys: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_registration_options(c: &mut TelegramClient, body: &[u8]) {
    c.passkeys.busy = false;
    match types::account::PasskeyRegistrationOptions::from_bytes(body) {
        Ok(opts) => {
            c.passkeys.pending_registration = Some(parse_passkey_challenge(opts.options.data));
            c.passkeys.error = None;
            c.passkeys.status_message = Some(
                "Passkey registration challenge ready. Complete with authenticator.".to_owned(),
            );
        }
        Err(err) => {
            c.passkeys.error = Some(format!(
                "Failed to decode passkey registration options: {err}"
            ));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_passkey_registered(c: &mut TelegramClient, body: &[u8]) {
    c.passkeys.busy = false;
    match types::Passkey::from_bytes(body) {
        Ok(pk) => {
            let entry = map_passkey(pk);
            let name = entry.name.clone();
            if let Some(existing) = c.passkeys.passkeys.iter_mut().find(|p| p.id == entry.id) {
                *existing = entry;
            } else {
                c.passkeys.passkeys.push(entry);
            }
            c.passkeys.loaded = true;
            c.passkeys.pending_registration = None;
            c.passkeys.error = None;
            c.passkeys.status_message = Some(format!("Passkey \"{name}\" registered."));
        }
        Err(err) => {
            c.passkeys.error = Some(format!("Failed to decode registered passkey: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_passkey_deleted(c: &mut TelegramClient, id: String, body: &[u8]) {
    if c.passkeys.deleting_id.as_deref() == Some(id.as_str()) {
        c.passkeys.deleting_id = None;
    }
    if matches!(bool::from_bytes(body), Ok(true)) {
        c.passkeys.passkeys.retain(|p| p.id != id);
        c.passkeys.error = None;
        c.passkeys.status_message = Some("Passkey removed.".to_owned());
    } else {
        c.passkeys.error = Some("Telegram did not confirm passkey removal.".to_owned());
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_login_options(c: &mut TelegramClient, body: &[u8]) {
    c.passkeys.busy = false;
    c.auth_busy = false;
    c.pending_auth_retry = None;
    match types::auth::PasskeyLoginOptions::from_bytes(body) {
        Ok(opts) => {
            c.passkeys.pending_login = Some(parse_passkey_challenge(opts.options.data));
            c.passkeys.error = None;
            c.auth_error = None;
            c.passkeys.status_message =
                Some("Passkey sign-in challenge ready. Complete with authenticator.".to_owned());
        }
        Err(err) => {
            fail_login(
                c,
                format!("Failed to decode passkey sign-in options: {err}"),
            );
            return;
        }
    }
    c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
}

pub(super) fn on_login_finished(c: &mut TelegramClient, body: &[u8]) {
    c.passkeys.busy = false;
    c.passkeys.pending_login = None;
    c.passkeys.error = None;
    c.passkeys.status_message = None;
    c.auth_busy = false;
    c.pending_auth_retry = None;
    match enums::auth::Authorization::from_bytes(body) {
        Ok(auth_res) => auth::finish_recovered_authorization(c, auth_res),
        Err(err) => fail_login(
            c,
            format!("Unexpected passkey authorization response: {err}"),
        ),
    }
}

pub(super) fn on_password_needed_for_login(c: &mut TelegramClient) {
    c.passkeys.busy = false;
    c.passkeys.pending_login = None;
    c.passkeys.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, pending: &PendingRpc, error: &RpcErrorInfo) {
    let msg = format_rpc_error(error);
    match pending {
        PendingRpc::LoadPasskeys => {
            c.passkeys.loading = false;
            c.passkeys.error = Some(msg);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
        PendingRpc::InitPasskeyRegistration | PendingRpc::RegisterPasskey => {
            c.passkeys.busy = false;
            c.passkeys.error = Some(msg);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
        PendingRpc::DeletePasskey { id } => {
            if c.passkeys.deleting_id.as_deref() == Some(id.as_str()) {
                c.passkeys.deleting_id = None;
            }
            c.passkeys.error = Some(msg);
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        }
        PendingRpc::InitPasskeyLogin | PendingRpc::FinishPasskeyLogin { .. } => {
            fail_login(c, msg);
        }
        _ => {}
    }
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let retrying_passkey = matches!(
        c.pending_auth_retry,
        Some(PendingAuthRetry::InitPasskeyLogin | PendingAuthRetry::FinishPasskeyLogin { .. })
    );
    let changed = c.passkeys.loading
        || (c.passkeys.busy && !retrying_passkey)
        || c.passkeys.deleting_id.is_some();
    c.passkeys.loading = false;
    if !retrying_passkey {
        c.passkeys.busy = false;
    }
    c.passkeys.deleting_id = None;
    if changed {
        c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.passkeys = Default::default();
}

fn fail_login(c: &mut TelegramClient, msg: String) {
    c.passkeys.busy = false;
    c.passkeys.error = Some(msg.clone());
    c.auth_busy = false;
    c.pending_auth_retry = None;
    c.auth_error = Some(msg);
    c.mark_dirty_slices(DirtySlices::AUTH.union(DirtySlices::ACCOUNT_SETTINGS));
}

fn map_passkey(raw: types::Passkey) -> PasskeyEntry {
    PasskeyEntry {
        id: raw.id,
        name: raw.name,
        created_at: raw.date,
        software_emoji_id: raw.software_emoji_id,
        last_used_at: raw.last_usage_date,
    }
}
