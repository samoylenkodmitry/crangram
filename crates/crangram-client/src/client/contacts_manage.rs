//! Client orchestration for contact creation, renaming, deletion, opt-in address-book
//! syncing (`contacts.addContact`, `contacts.deleteContacts`, `contacts.importContacts`,
//! `contacts.getSaved`, `contacts.resetSaved`) (`D05`).

mod receipts;
pub(super) mod saved;

use std::collections::HashSet;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::blob_store;
pub(super) use receipts::Batch;

use super::{PendingRpc, TelegramClient, format_rpc_error, sync, tracked_rpc};
use crate::{
    AddressBookContact, ChatId, ContactsSyncState, DirtySlices, SavedPhoneContact,
    contacts_manage::normalize_phone, storage::STORE_NAMESPACE, updates::extract_contact_summary,
};

const SYNC_OPT_IN_BLOB_KEY: &str = "contacts_sync_opt_in";
const MAX_IMPORT_BATCH: usize = 100;

#[derive(Clone, Debug)]
pub(crate) struct SaveContactPending {
    pub(crate) user_id: i64,
    pub(crate) first_name: String,
    pub(crate) last_name: String,
    pub(crate) phone: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportOrigin {
    SingleManual,
    AddressBookSync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyncOptIn {
    Enabled,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhonePrivacyShare {
    KeepPrivate,
    SharePhone,
}

pub(crate) fn load_persisted_sync_opt_in_for_session(
    session: &crate::storage::SessionRecord,
) -> bool {
    let key = crate::storage::scoped_key_for_session(session, SYNC_OPT_IN_BLOB_KEY);
    blob_store()
        .read(STORE_NAMESPACE, &key)
        .ok()
        .flatten()
        .is_some_and(|bytes| bytes == b"1")
}

fn persist_sync(c: &mut TelegramClient, enabled: bool) -> bool {
    let Some(owner) = c.session.account_key() else {
        return false;
    };
    let key = crate::storage::account_blob_key(owner, SYNC_OPT_IN_BLOB_KEY);
    let store = blob_store();
    let saved = store
        .write(STORE_NAMESPACE, &key, if enabled { b"1" } else { b"0" })
        .and_then(|()| store.flush());
    if !enabled {
        c.contacts_sync.sync_enabled = false;
        c.contact_import = None;
        receipts::clear(owner);
    }
    if saved.is_err() {
        c.contacts_sync.status_message = None;
        c.contacts_sync.error = Some("Could not save the sync preference. Check local storage and try again before restarting.".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return false;
    }
    c.contacts_sync.sync_enabled = enabled;
    true
}

pub(crate) fn handle_set_sync_enabled(c: &mut TelegramClient, opt_in: SyncOptIn) {
    let enabled = opt_in == SyncOptIn::Enabled;
    if (enabled && has_pending_mutations(c)) || !persist_sync(c, enabled) {
        return;
    }
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = Some(if enabled {
        "Address-book sync enabled. Device contacts sync when access is granted.".into()
    } else {
        "Address-book sync disabled. Existing synced contacts stay until deleted.".into()
    });
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_create_contact_by_phone(
    c: &mut TelegramClient,
    phone: String,
    first_name: String,
    last_name: String,
) {
    let first_name = first_name.trim().to_owned();
    let last_name = last_name.trim().to_owned();
    let normalized = normalize_phone(&phone);
    if first_name.is_empty() {
        c.contacts_sync.error = Some("Enter a first name for the contact".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if normalized.chars().filter(char::is_ascii_digit).count() < 5 {
        c.contacts_sync.error = Some("Enter a valid phone number".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    dispatch_import(
        c,
        vec![AddressBookContact {
            phone: normalized,
            first_name,
            last_name,
        }],
        ImportOrigin::SingleManual,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Book {
    Device,
    File,
}

pub(super) fn handle_import_address_book(
    c: &mut TelegramClient,
    contacts: Vec<AddressBookContact>,
    book: Book,
) {
    if !c.contacts_sync.sync_enabled {
        c.contacts_sync.error =
            Some("Enable address-book sync first before importing contacts".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let Some(owner) = c.session.account_key() else {
        return;
    };
    if has_pending_mutations(c) || c.contacts_sync.loading_saved {
        c.contacts_sync.error = Some("Finish the current contact update before importing.".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let empty = contacts.is_empty();
    let mut seen_phones = HashSet::new();
    let mut clean = Vec::new();
    for entry in contacts {
        let first_name = entry.first_name.trim().to_owned();
        let last_name = entry.last_name.trim().to_owned();
        let phone = normalize_phone(&entry.phone);
        if first_name.is_empty()
            || phone.chars().filter(char::is_ascii_digit).count() < 5
            || !seen_phones.insert(phone.trim_start_matches('+').to_owned())
        {
            continue;
        }
        clean.push(AddressBookContact {
            phone,
            first_name,
            last_name,
        });
    }
    if clean.is_empty() && (!empty || book == Book::File) {
        c.contacts_sync.error =
            Some("No valid contacts with a name and phone number to import".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if book == Book::Device {
        let batch = Batch::prepare(owner, &mut clean);
        if clean.is_empty() {
            batch.finish(Some(owner));
            c.contacts_sync.status_message = Some("Device contacts are up to date.".into());
            c.contacts_sync.error = None;
            c.mark_dirty_slices(DirtySlices::DIALOGS);
            return;
        }
        c.contact_import = Some(batch);
    }
    dispatch_import(c, clean, ImportOrigin::AddressBookSync);
}

fn dispatch_import(
    c: &mut TelegramClient,
    contacts: Vec<AddressBookContact>,
    origin: ImportOrigin,
) {
    if c.pending_rpcs.values().any(|rpc| {
        matches!(
            rpc,
            PendingRpc::ImportContacts { .. } | PendingRpc::ResetSavedContacts
        )
    }) {
        return;
    }
    if !c.link.is_ready() {
        c.contact_import = None;
        c.contacts_sync.error = Some("Reconnect to import contacts".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.contacts_sync.busy = true;
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = None;
    c.contacts_sync.last_imported_count = 0;
    c.contacts_sync.last_retry_count = 0;

    let mut sent = 0usize;
    let mut first_error: Option<String> = None;
    for (chunk_idx, chunk) in contacts.chunks(MAX_IMPORT_BATCH).enumerate() {
        let tl_contacts: Vec<types::InputPhoneContact> = chunk
            .iter()
            .enumerate()
            .map(|(i, entry)| types::InputPhoneContact {
                client_id: ((chunk_idx * MAX_IMPORT_BATCH + i) as i64) + 1,
                phone: entry.phone.clone(),
                first_name: entry.first_name.clone(),
                last_name: entry.last_name.clone(),
                note: None,
            })
            .collect();
        let req = functions::contacts::ImportContacts {
            contacts: tl_contacts,
        };
        match tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::ImportContacts { origin },
        ) {
            Ok(_) => sent += 1,
            Err(reason) => {
                first_error.get_or_insert(reason);
            }
        }
    }
    if let Some(error) = first_error {
        c.contact_import = None;
        c.contacts_sync.error = Some(error);
    }
    if sent == 0 {
        c.contacts_sync.busy = has_pending_mutations(c);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_import_contacts_result(c: &mut TelegramClient, origin: ImportOrigin, body: &[u8]) {
    let Ok(data) = types::contacts::ImportedContacts::from_bytes(body) else {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contact_import = None;
        c.contacts_sync.error = Some("Unexpected contact import reply from Telegram".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };

    sync::ingest_users_chats(c, &data.users, &[]);
    for entry in &data.imported {
        if let Some(user) = c.users.get(&entry.user_id) {
            upsert_contact(c, extract_contact_summary(user));
        }
    }

    if let Some(batch) = &mut c.contact_import {
        batch.retry(&data.retry_contacts);
    }
    c.contacts_sync.last_imported_count += data.imported.len();
    c.contacts_sync.last_retry_count += data.retry_contacts.len();
    let still_pending = has_pending_mutations(c);
    c.contacts_sync.busy = still_pending;
    let more_batches = c
        .pending_rpcs
        .values()
        .any(|rpc| matches!(rpc, PendingRpc::ImportContacts { .. }));
    if !more_batches && let Some(batch) = c.contact_import.take() {
        batch.finish(c.session.account_key());
    }
    if !still_pending && c.contacts_sync.error.is_none() {
        let imported = c.contacts_sync.last_imported_count;
        let retries = c.contacts_sync.last_retry_count;
        match (origin, imported, retries) {
            (ImportOrigin::SingleManual, 0, r) if r > 0 => {
                c.contacts_sync.error =
                    Some("Telegram asked to retry importing this contact later".into());
                c.contacts_sync.status_message = None;
            }
            (ImportOrigin::AddressBookSync, 0, r) if r > 0 => {
                c.contacts_sync.error = Some(format!(
                    "Telegram asked to retry {r} contact{} later",
                    if r == 1 { "" } else { "s" }
                ));
                c.contacts_sync.status_message = None;
            }
            (ImportOrigin::SingleManual, 0, 0) => {
                c.contacts_sync.error = None;
                c.contacts_sync.status_message =
                    Some("Phone number is not registered on Telegram yet".into());
                c.status_banner = c.contacts_sync.status_message.clone();
                refresh_contacts_and_saved(c);
            }
            (ImportOrigin::SingleManual, _, _) => {
                c.contacts_sync.error = None;
                c.contacts_sync.status_message = Some("Contact added".into());
                c.status_banner = c.contacts_sync.status_message.clone();
                refresh_contacts_and_saved(c);
            }
            (ImportOrigin::AddressBookSync, n, 0) => {
                c.contacts_sync.error = None;
                c.contacts_sync.status_message = Some(format!(
                    "Synced {n} Telegram contact{}",
                    if n == 1 { "" } else { "s" }
                ));
                c.status_banner = c.contacts_sync.status_message.clone();
                refresh_contacts_and_saved(c);
            }
            (ImportOrigin::AddressBookSync, n, r) => {
                c.contacts_sync.error = None;
                c.contacts_sync.status_message =
                    Some(format!("Synced {n} contacts ({r} need retry)"));
                c.status_banner = c.contacts_sync.status_message.clone();
                refresh_contacts_and_saved(c);
            }
        }
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_import_contacts_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.contact_import = None;
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_save_contact(
    c: &mut TelegramClient,
    user_id: i64,
    access_hash: i64,
    first_name: String,
    last_name: String,
    phone: String,
    share_phone: PhonePrivacyShare,
) {
    let first_name = first_name.trim().to_owned();
    let last_name = last_name.trim().to_owned();
    let phone = normalize_phone(&phone);
    if first_name.is_empty() {
        c.contacts_sync.error = Some("Enter a first name for the contact".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    if !c.link.is_ready() {
        c.contacts_sync.error = Some("Reconnect to save contact changes".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let Some(input_user) = resolve_input_user(c, user_id, access_hash) else {
        c.contacts_sync.error =
            Some("Contact identity is unavailable — open the chat first".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };
    c.contacts_sync.busy = true;
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = None;

    let req = functions::contacts::AddContact {
        add_phone_privacy_exception: share_phone == PhonePrivacyShare::SharePhone,
        id: input_user,
        first_name: first_name.clone(),
        last_name: last_name.clone(),
        phone: phone.clone(),
        note: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SaveContact(Box::new(SaveContactPending {
            user_id,
            first_name,
            last_name,
            phone,
        })),
    ) {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contacts_sync.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_save_contact_result(
    c: &mut TelegramClient,
    pending: SaveContactPending,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contacts_sync.error = Some("Unexpected contact update reply from Telegram".into());
        c.contacts_sync.status_message = None;
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    let display = format!("{} {}", pending.first_name, pending.last_name)
        .trim()
        .to_owned();
    if let Some(user) = c.users.get_mut(&pending.user_id) {
        user.first_name = pending.first_name;
        user.last_name = pending.last_name;
        if !pending.phone.is_empty() {
            user.phone = Some(pending.phone);
        }
        let summary = extract_contact_summary(user);
        upsert_contact(c, summary);
    } else if let Some(contact) = c
        .contacts
        .iter_mut()
        .find(|ct| ct.user_id == pending.user_id)
    {
        contact.name.clone_from(&display);
        if !pending.phone.is_empty() {
            contact.phone = Some(pending.phone);
        }
    }
    let key = ChatId::User(pending.user_id).stable_key();
    if let Some(dialog) = c.dialogs.get_mut(&key) {
        dialog.title.clone_from(&display);
    }
    if let Some(info) = c.chat_info.as_mut()
        && info.chat == ChatId::User(pending.user_id)
    {
        info.title = display;
    }
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = Some("Contact saved".into());
    c.status_banner = Some("Contact saved".into());
    c.mark_dirty_slices(
        DirtySlices::DIALOGS
            .union(DirtySlices::CHAT_INFO)
            .union(DirtySlices::BANNER),
    );
}

pub(crate) fn on_save_contact_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_delete_contact(c: &mut TelegramClient, user_id: i64) {
    if !c.link.is_ready() {
        c.contacts_sync.error = Some("Reconnect to delete a contact".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    let Some(input_user) = resolve_input_user(c, user_id, 0) else {
        c.contacts_sync.error = Some("Contact identity is unavailable for deletion".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    };
    c.contacts_sync.busy = true;
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = None;

    let req = functions::contacts::DeleteContacts {
        id: vec![input_user],
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteContact { user_id },
    ) {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contacts_sync.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_delete_contact_result(
    c: &mut TelegramClient,
    user_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contacts_sync.error = Some("Unexpected contact deletion reply from Telegram".into());
        c.contacts_sync.status_message = None;
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
    c.contacts.retain(|ct| ct.user_id != user_id);
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = Some("Contact deleted".into());
    c.status_banner = Some("Contact deleted".into());
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_delete_contact_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn handle_delete_synced_contacts(c: &mut TelegramClient) {
    if has_pending_mutations(c) || c.contacts_sync.loading_saved {
        return;
    }
    // Stop the observer before clearing the remote copy.
    if !persist_sync(c, false) {
        return;
    }
    c.contacts_sync.status_message = None;
    if !c.link.is_ready() {
        c.contacts_sync.error = Some("Sync is off. Reconnect to remove saved numbers.".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.contacts_sync.busy = true;
    c.contacts_sync.error = None;
    c.contacts_sync.status_message = None;
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::contacts::ResetSaved,
        PendingRpc::ResetSavedContacts,
    ) {
        c.contacts_sync.busy = has_pending_mutations(c);
        c.contacts_sync.error = Some(reason);
    }
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_reset_saved_result(c: &mut TelegramClient, body: &[u8]) {
    c.contacts_sync.busy = has_pending_mutations(c);
    if !matches!(bool::from_bytes(body), Ok(true)) {
        c.contacts_sync.error = Some("Telegram declined deleting synced contacts".into());
        c.mark_dirty_slices(DirtySlices::DIALOGS);
        return;
    }
    c.contacts_sync.saved_contacts.clear();
    c.contacts_sync.saved_checked = false;
    c.contacts_sync.last_imported_count = 0;
    c.contacts_sync.last_retry_count = 0;
    c.contacts_sync.error = None;
    c.contacts_sync.status_message =
        Some("Sync is off. Telegram removed saved numbers without Telegram accounts.".into());
    c.status_banner = c.contacts_sync.status_message.clone();
    c.send_rpc_tracked(
        &functions::contacts::GetContacts { hash: 0 },
        PendingRpc::GetContacts,
    );
    c.mark_dirty_slices(DirtySlices::DIALOGS.union(DirtySlices::BANNER));
}

pub(crate) fn on_reset_saved_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.contacts_sync.busy = has_pending_mutations(c);
    c.contacts_sync.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::DIALOGS);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    c.contact_import = None;
    let mut dirty = false;
    if c.contacts_sync.loading_saved {
        c.contacts_sync.loading_saved = false;
        dirty = true;
    }
    if c.contacts_sync.busy {
        c.contacts_sync.busy = false;
        c.contacts_sync.error = Some("Disconnected from Telegram".into());
        dirty = true;
    }
    if dirty {
        c.mark_dirty_slices(DirtySlices::DIALOGS);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.contact_import = None;
    c.contacts_sync = ContactsSyncState::default();
}

fn has_pending_mutations(c: &TelegramClient) -> bool {
    c.pending_rpcs.values().any(|p| {
        matches!(
            p,
            PendingRpc::SaveContact(_)
                | PendingRpc::DeleteContact { .. }
                | PendingRpc::ImportContacts { .. }
                | PendingRpc::ResetSavedContacts
        )
    })
}

fn resolve_input_user(
    c: &TelegramClient,
    user_id: i64,
    hint_access_hash: i64,
) -> Option<enums::InputUser> {
    if c.session.user_id == Some(user_id) {
        return Some(enums::InputUser::Self_(types::InputUserSelf));
    }
    let access_hash = c
        .users
        .get(&user_id)
        .map(|u| u.access_hash)
        .filter(|&h| h != 0)
        .or_else(|| {
            c.contacts
                .iter()
                .find(|ct| ct.user_id == user_id)
                .map(|ct| ct.access_hash)
                .filter(|&h| h != 0)
        })
        .or_else(|| (hint_access_hash != 0).then_some(hint_access_hash))?;
    Some(enums::InputUser::InputUser(types::InputUser {
        user_id,
        access_hash,
    }))
}

fn upsert_contact(c: &mut TelegramClient, summary: crate::ContactSummary) {
    if let Some(existing) = c
        .contacts
        .iter_mut()
        .find(|ct| ct.user_id == summary.user_id)
    {
        *existing = summary;
    } else {
        c.contacts.push(summary);
    }
    c.contacts.sort_by_cached_key(|ct| ct.name.to_lowercase());
}

fn refresh_contacts_and_saved(c: &mut TelegramClient) {
    c.send_rpc_tracked(
        &functions::contacts::GetContacts { hash: 0 },
        PendingRpc::GetContacts,
    );
    c.contacts_sync.saved_checked = false;
    c.contacts_sync.saved_contacts.clear();
    saved::refresh(c);
}
