//! Client orchestration for Telegram Passport secure identity vault
//! (`account.getAllSecureValues`, `account.saveSecureValue`, `account.deleteSecureValue`)
//! and third-party bot request review (`account.getAuthorizationForm`,
//! `account.acceptAuthorization`) (`README.md:1137`).

use crangram_crypto::{
    decrypt_passport_value, encrypt_passport_credentials, encrypt_passport_value,
    normalize_passport_secret, passport_secret_id, pbkdf2_hmac_sha512,
};
use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize, TlReader,
    api::{enums, functions, types},
};
use cranpose_services::fill_random;
use zeroize::Zeroize;

use super::{PendingRpc, TelegramClient, sync};
use crate::{
    DirtySlices, PassportAuthFormView, PassportAuthRequest, PassportFieldValues,
    PassportRequiredItem, PassportValueKind, PassportVaultEntry, build_credentials_json,
    updates::format_rpc_error,
};

pub(super) fn handle_open(c: &mut TelegramClient) {
    c.passport.open = true;
    c.passport.error = None;
    c.passport.status_message = None;
    if c.link.is_ready() {
        c.passport.busy = true;
        c.send_rpc_tracked(
            &functions::account::GetAllSecureValues,
            PendingRpc::GetAllSecureValues,
        );
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_close(c: &mut TelegramClient) {
    c.passport.open = false;
    c.passport.auth_form = None;
    c.passport.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_unlock(c: &mut TelegramClient, password: String) {
    let trimmed = password.trim();
    if trimmed.is_empty() {
        c.passport.error = Some("Enter your Telegram Passport password.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let user_salt = format!("crangram-passport:{}", c.session.user_id.unwrap_or(0));
    let mut derived = pbkdf2_hmac_sha512(trimmed.as_bytes(), user_salt.as_bytes(), 100_000);
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&derived[..32]);
    derived.zeroize();
    let master = normalize_passport_secret(raw);
    raw.zeroize();

    c.passport_master_secret = Some(master);
    c.passport.unlocked = true;
    c.passport.error = None;
    c.passport.status_message = Some("Passport vault unlocked.".to_owned());
    rebuild_entries_from_raw(c);
    refresh_auth_form_presence(c);

    if c.link.is_ready() {
        c.passport.busy = true;
        c.send_rpc_tracked(
            &functions::account::GetAllSecureValues,
            PendingRpc::GetAllSecureValues,
        );
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_save_value(
    c: &mut TelegramClient,
    kind: PassportValueKind,
    fields: PassportFieldValues,
) {
    if !c.link.is_ready() {
        c.passport.error = Some("Reconnect before saving Passport records.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    if kind.is_plain_contact() {
        let contact = fields.contact_value.trim().to_owned();
        if contact.is_empty() {
            c.passport.error = Some(format!("Enter a valid {} first.", kind.label()));
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
        let plain_data = match kind {
            PassportValueKind::Phone => {
                enums::SecurePlainData::SecurePlainPhone(types::SecurePlainPhone { phone: contact })
            }
            PassportValueKind::Email => {
                enums::SecurePlainData::SecurePlainEmail(types::SecurePlainEmail { email: contact })
            }
            _ => return,
        };
        let secure_secret_id = c
            .passport_master_secret
            .as_ref()
            .map_or(0, passport_secret_id);
        let req = functions::account::SaveSecureValue {
            value: types::InputSecureValue {
                r#type: kind.to_tl(),
                data: None,
                front_side: None,
                reverse_side: None,
                selfie: None,
                translation: None,
                files: None,
                plain_data: Some(plain_data),
            },
            secure_secret_id,
        };
        c.passport.busy = true;
        c.passport.error = None;
        c.passport.status_message = None;
        c.send_rpc_tracked(
            &req,
            PendingRpc::SaveSecureValue {
                kind,
                fields: Box::new(fields),
                value_secret: None,
            },
        );
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    let Some(master) = c.passport_master_secret else {
        c.passport.error = Some("Unlock your Passport vault before saving documents.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };

    let json = fields.to_passport_json();
    if json == "{}" {
        c.passport.error = Some("Fill in at least one identity field before saving.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    let mut raw_secret = [0u8; 32];
    let mut pad_rand = [0u8; 48];
    if fill_random(&mut raw_secret).is_err() || fill_random(&mut pad_rand).is_err() {
        c.passport.error = Some("Platform entropy unavailable for Passport encryption.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let normalized_val_secret = normalize_passport_secret(raw_secret);
    let encrypted = match encrypt_passport_value(json.as_bytes(), &master, raw_secret, &pad_rand) {
        Ok(enc) => enc,
        Err(err) => {
            raw_secret.zeroize();
            pad_rand.zeroize();
            c.passport.error = Some(format!("Passport encryption failed: {err}"));
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };
    raw_secret.zeroize();
    pad_rand.zeroize();

    let req = functions::account::SaveSecureValue {
        value: types::InputSecureValue {
            r#type: kind.to_tl(),
            data: Some(types::SecureData {
                data: encrypted.data,
                data_hash: encrypted.data_hash.to_vec(),
                secret: encrypted.secret,
            }),
            front_side: None,
            reverse_side: None,
            selfie: None,
            translation: None,
            files: None,
            plain_data: None,
        },
        secure_secret_id: passport_secret_id(&master),
    };
    c.passport.busy = true;
    c.passport.error = None;
    c.passport.status_message = None;
    c.send_rpc_tracked(
        &req,
        PendingRpc::SaveSecureValue {
            kind,
            fields: Box::new(fields),
            value_secret: Some(normalized_val_secret),
        },
    );
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_delete_value(c: &mut TelegramClient, kind: PassportValueKind) {
    if !c.link.is_ready() {
        c.passport.error = Some("Reconnect before deleting Passport records.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.passport.busy = true;
    c.passport.error = None;
    c.passport.status_message = None;
    let req = functions::account::DeleteSecureValue {
        types: vec![kind.to_tl()],
    };
    c.send_rpc_tracked(&req, PendingRpc::DeleteSecureValue { kind });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn handle_open_auth_request(c: &mut TelegramClient, request: PassportAuthRequest) {
    c.passport.open = true;
    c.passport.error = None;
    c.passport.status_message = None;
    if !c.link.is_ready() {
        c.passport.error = Some("Reconnect before opening a Telegram Passport request.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    c.passport.busy = true;
    let req = functions::account::GetAuthorizationForm {
        bot_id: request.bot_id,
        scope: request.scope.clone(),
        public_key: request.public_key.clone(),
    };
    c.send_rpc_tracked(&req, PendingRpc::GetPassportAuthForm(Box::new(request)));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_accept_authorization(c: &mut TelegramClient) {
    let Some(form) = c.passport.auth_form.clone() else {
        return;
    };
    if !c.link.is_ready() {
        c.passport.error = Some("Reconnect before authorizing Telegram Passport.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    let mut missing: Vec<&'static str> = Vec::new();
    let mut value_hashes: Vec<types::SecureValueHash> = Vec::new();
    let mut cred_items: Vec<(PassportValueKind, [u8; 32], [u8; 32])> = Vec::new();

    for req_item in &form.required_items {
        let Some(entry) = c.passport.entries.iter().find(|e| e.kind == req_item.kind) else {
            missing.push(req_item.kind.label());
            continue;
        };
        value_hashes.push(types::SecureValueHash {
            r#type: entry.kind.to_tl(),
            hash: entry.value_hash.clone(),
        });
        if !entry.kind.is_plain_contact() {
            let Ok(data_hash): Result<[u8; 32], _> = entry.data_hash.as_slice().try_into() else {
                missing.push(req_item.kind.label());
                continue;
            };
            let Some(&val_secret) = c.passport_value_secrets.get(&entry.kind) else {
                c.passport.error = Some(
                    "Unlock your Passport vault first so credentials can be encrypted for the bot."
                        .to_owned(),
                );
                c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
                return;
            };
            cred_items.push((entry.kind, data_hash, val_secret));
        }
    }

    if !missing.is_empty() {
        c.passport.error = Some(format!(
            "Add required documents to your Passport vault first: {}.",
            missing.join(", ")
        ));
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }

    let creds_json = build_credentials_json(&cred_items, &form.request.nonce);
    let mut raw_secret = [0u8; 32];
    let mut pad_rand = [0u8; 48];
    let mut oaep_seed = [0u8; 20];
    if fill_random(&mut raw_secret).is_err()
        || fill_random(&mut pad_rand).is_err()
        || fill_random(&mut oaep_seed).is_err()
    {
        c.passport.error = Some("Entropy unavailable for Passport authorization.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    }
    let encrypted = match encrypt_passport_credentials(
        creds_json.as_bytes(),
        &form.request.public_key,
        raw_secret,
        &pad_rand,
        &oaep_seed,
    ) {
        Ok(enc) => enc,
        Err(err) => {
            raw_secret.zeroize();
            pad_rand.zeroize();
            oaep_seed.zeroize();
            c.passport.error = Some(format!("Failed to encrypt bot credentials: {err}"));
            c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
            return;
        }
    };
    raw_secret.zeroize();
    pad_rand.zeroize();
    oaep_seed.zeroize();

    let rpc = functions::account::AcceptAuthorization {
        bot_id: form.request.bot_id,
        scope: form.request.scope,
        public_key: form.request.public_key,
        value_hashes,
        credentials: types::SecureCredentialsEncrypted {
            data: encrypted.data,
            hash: encrypted.data_hash.to_vec(),
            secret: encrypted.secret,
        },
    };
    c.passport.busy = true;
    c.passport.error = None;
    c.passport.status_message = None;
    c.send_rpc_tracked(&rpc, PendingRpc::AcceptPassportAuthorization);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn handle_dismiss_auth_form(c: &mut TelegramClient) {
    c.passport.auth_form = None;
    c.passport.error = None;
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_all_secure_values(c: &mut TelegramClient, body: &[u8]) {
    c.passport.busy = false;
    let mut reader = TlReader::new(body);
    match reader.read_vector::<types::SecureValue>() {
        Ok(values) => {
            c.passport_raw_values = values;
            rebuild_entries_from_raw(c);
            refresh_auth_form_presence(c);
        }
        Err(err) => {
            c.passport.error = Some(format!("Failed to decode Passport vault: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_secure_value_saved(
    c: &mut TelegramClient,
    kind: PassportValueKind,
    fields: PassportFieldValues,
    value_secret: Option<[u8; 32]>,
    body: &[u8],
) {
    c.passport.busy = false;
    match types::SecureValue::from_bytes(body) {
        Ok(saved) => {
            if let Some(secret) = value_secret {
                c.passport_value_secrets.insert(kind, secret);
            }
            c.passport_raw_values
                .retain(|v| PassportValueKind::from_tl(&v.r#type) != Some(kind));
            c.passport_raw_values.push(saved.clone());

            let entry = PassportVaultEntry {
                kind,
                fields,
                value_hash: saved.hash,
                data_hash: saved.data.map_or_else(Vec::new, |d| d.data_hash),
                decrypted: true,
            };
            c.passport.entries.retain(|e| e.kind != kind);
            c.passport.entries.push(entry);
            c.passport.status_message = Some(format!("{} saved to Passport vault.", kind.label()));
            refresh_auth_form_presence(c);
        }
        Err(err) => {
            c.passport.error = Some(format!("Failed to confirm saved Passport value: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_secure_value_deleted(
    c: &mut TelegramClient,
    kind: PassportValueKind,
    _body: &[u8],
) {
    c.passport.busy = false;
    c.passport_raw_values
        .retain(|v| PassportValueKind::from_tl(&v.r#type) != Some(kind));
    c.passport_value_secrets.remove(&kind);
    c.passport.entries.retain(|e| e.kind != kind);
    c.passport.status_message = Some(format!("{} removed from Passport vault.", kind.label()));
    refresh_auth_form_presence(c);
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_authorization_form(
    c: &mut TelegramClient,
    request: PassportAuthRequest,
    body: &[u8],
) {
    c.passport.busy = false;
    let Ok(form) = types::account::AuthorizationForm::from_bytes(body) else {
        c.passport.error =
            Some("Failed to decode Telegram Passport authorization form.".to_owned());
        c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
        return;
    };
    sync::ingest_users_chats(c, &form.users, &[]);
    if !form.values.is_empty() {
        c.passport_raw_values = form.values;
        rebuild_entries_from_raw(c);
    }

    let bot_name = c.users.get(&request.bot_id).map_or_else(
        || format!("Bot #{}", request.bot_id),
        crate::updates::UserRecord::display_name,
    );

    let mut required_kinds = Vec::new();
    for req in &form.required_types {
        collect_required_kinds(req, &mut required_kinds);
    }
    let required_items: Vec<PassportRequiredItem> = required_kinds
        .into_iter()
        .map(|kind| {
            let present_in_vault = c.passport.entries.iter().any(|e| e.kind == kind);
            let error_message = form
                .errors
                .iter()
                .find_map(|err| extract_error_for_kind(err, kind));
            PassportRequiredItem {
                kind,
                present_in_vault,
                error_message,
            }
        })
        .collect();

    c.passport.auth_form = Some(PassportAuthFormView {
        request,
        bot_name,
        privacy_policy_url: form.privacy_policy_url,
        required_items,
        accepted: false,
    });
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_authorization_accepted(c: &mut TelegramClient, _body: &[u8]) {
    c.passport.busy = false;
    if let Some(ref mut form) = c.passport.auth_form {
        form.accepted = true;
    }
    c.passport.status_message = Some("Passport documents securely shared.".to_owned());
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, error: &RpcErrorInfo) {
    c.passport.busy = false;
    c.passport.error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::ACCOUNT_SETTINGS);
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    if let Some(ref mut secret) = c.passport_master_secret {
        secret.zeroize();
    }
    c.passport_master_secret = None;
    for secret in c.passport_value_secrets.values_mut() {
        secret.zeroize();
    }
    c.passport_value_secrets.clear();
    c.passport_raw_values.clear();
    c.passport = crate::PassportState::default();
}

fn rebuild_entries_from_raw(c: &mut TelegramClient) {
    let mut entries = Vec::with_capacity(c.passport_raw_values.len());
    for raw in &c.passport_raw_values {
        let Some(kind) = PassportValueKind::from_tl(&raw.r#type) else {
            continue;
        };
        let mut fields = PassportFieldValues::default();
        let mut decrypted = false;
        let mut data_hash = Vec::new();

        if let Some(plain) = &raw.plain_data {
            match plain {
                enums::SecurePlainData::SecurePlainPhone(p) => {
                    fields.contact_value.clone_from(&p.phone);
                }
                enums::SecurePlainData::SecurePlainEmail(e) => {
                    fields.contact_value.clone_from(&e.email);
                }
            }
            decrypted = true;
        } else if let Some(data) = &raw.data {
            data_hash.clone_from(&data.data_hash);
            if let Some(master) = c.passport_master_secret.as_ref()
                && let Ok(hash_arr) = <[u8; 32]>::try_from(data.data_hash.as_slice())
                && let Ok((plain_bytes, val_secret)) =
                    decrypt_passport_value(&data.data, &hash_arr, &data.secret, master)
                && let Ok(json_str) = core::str::from_utf8(&plain_bytes)
            {
                fields = PassportFieldValues::from_passport_json(json_str);
                c.passport_value_secrets.insert(kind, val_secret);
                decrypted = true;
            }
        }

        entries.push(PassportVaultEntry {
            kind,
            fields,
            value_hash: raw.hash.clone(),
            data_hash,
            decrypted,
        });
    }
    c.passport.entries = entries;
}

fn refresh_auth_form_presence(c: &mut TelegramClient) {
    let Some(ref mut form) = c.passport.auth_form else {
        return;
    };
    for item in &mut form.required_items {
        item.present_in_vault = c.passport.entries.iter().any(|e| e.kind == item.kind);
    }
}

fn collect_required_kinds(req: &enums::SecureRequiredType, out: &mut Vec<PassportValueKind>) {
    match req {
        enums::SecureRequiredType::SecureRequiredType(single) => {
            if let Some(kind) = PassportValueKind::from_tl(&single.r#type)
                && !out.contains(&kind)
            {
                out.push(kind);
            }
        }
        enums::SecureRequiredType::OneOf(group) => {
            if let Some(first) = group.types.first() {
                collect_required_kinds(first, out);
            }
        }
    }
}

fn extract_error_for_kind(
    err: &enums::SecureValueError,
    kind: PassportValueKind,
) -> Option<String> {
    let (ty, text) = match err {
        enums::SecureValueError::Data(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::FrontSide(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::ReverseSide(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::Selfie(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::File(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::Files(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::SecureValueError(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::TranslationFile(d) => (&d.r#type, d.text.as_str()),
        enums::SecureValueError::TranslationFiles(d) => (&d.r#type, d.text.as_str()),
    };
    (PassportValueKind::from_tl(ty) == Some(kind)).then(|| text.to_owned())
}
