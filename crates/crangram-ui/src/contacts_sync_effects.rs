// Automatic device address-book synchronization backed by Cranpose's
// `rememberDeviceContacts` service (`README.md:674`).

use std::collections::HashSet;

use crangram_client::{AddressBookContact, ClientCommand, ConnectionStatus};
use cranpose::prelude::{LaunchedEffect, composable, key, rememberMutableStateOf};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{ContactsStatus, ContactsWatch, DeviceContact, rememberDeviceContacts};

use crate::data::AppServices;

#[composable]
pub(crate) fn ContactsSyncEffects(services: Handle<AppServices>) {
    let sync_state = services
        .get()
        .telegram
        .contacts_sync()
        .collectAsStateWithLifecycle()
        .get();
    if !sync_state.sync_enabled {
        return;
    }
    let Some(account) = services
        .get()
        .telegram
        .accounts()
        .collectAsStateWithLifecycle()
        .get()
        .active_account
    else {
        return;
    };
    let ready = !sync_state.busy
        && services
            .get()
            .telegram
            .connection()
            .collectAsStateWithLifecycle()
            .get()
            == ConnectionStatus::Connected;
    key(account, move || {
        ActiveDeviceContactsObserver(services, ready)
    });
}

#[composable]
fn ActiveDeviceContactsObserver(services: Handle<AppServices>, ready: bool) {
    let last_synced_revision = rememberMutableStateOf(|| 0u64);
    let snapshot = rememberDeviceContacts(ContactsWatch::Active).value();
    let status = snapshot.status;
    let revision = snapshot.revision;

    LaunchedEffect((status, revision, ready), async move |_| {
        if matches!(
            status,
            ContactsStatus::Denied | ContactsStatus::NeedsPermission
        ) {
            last_synced_revision.set(0);
            return;
        }
        if status != ContactsStatus::Ready || !ready || revision == 0 {
            return;
        }
        if revision == last_synced_revision.get_non_reactive() {
            return;
        }
        let entries = device_contacts_to_address_book(&snapshot.contacts);
        last_synced_revision.set(revision);
        if !entries.is_empty() {
            services
                .get()
                .telegram
                .dispatch(ClientCommand::ImportAddressBook(entries));
        }
    });
}

pub(crate) fn device_contacts_to_address_book(
    contacts: &[DeviceContact],
) -> Vec<AddressBookContact> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for contact in contacts {
        if !contact.is_valid() {
            continue;
        }
        let first = contact.first_name.trim();
        let last = contact.last_name.trim();
        let (first_name, last_name) = if first.is_empty() {
            (last.to_owned(), String::new())
        } else {
            (first.to_owned(), last.to_owned())
        };
        for raw_phone in &contact.phones {
            let phone = normalize_phone(raw_phone);
            if !phone.chars().any(|ch| ch.is_ascii_digit()) {
                continue;
            }
            if seen.insert((phone.clone(), first_name.clone(), last_name.clone())) {
                out.push(AddressBookContact {
                    phone,
                    first_name: first_name.clone(),
                    last_name: last_name.clone(),
                });
            }
        }
    }
    out
}

fn normalize_phone(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for (idx, ch) in raw.trim().chars().enumerate() {
        if ch.is_ascii_digit() || (ch == '+' && idx == 0) {
            out.push(ch);
        }
    }
    out
}
