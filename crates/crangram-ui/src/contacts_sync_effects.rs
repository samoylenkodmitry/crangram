// Automatic device address-book synchronization backed by Cranpose's
// `rememberDeviceContacts` service.

use std::collections::HashSet;

use crangram_client::{
    AccountKey, AddressBookContact, ClientCommand, ConnectionStatus, normalize_phone,
};
use cranpose::prelude::{LaunchedEffect, composable, key, rememberMutableStateOf};
use cranpose_coroflow::{Handle, StateFlowCollect};
use cranpose_services::{
    ContactsPermission, ContactsStatus, ContactsWatch, DeviceContact, contacts_permission,
    rememberDeviceContacts,
};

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
    let connected = services
        .get()
        .telegram
        .connection()
        .collectAsStateWithLifecycle()
        .get()
        == ConnectionStatus::Connected;
    key(account, move || {
        ActiveDeviceContactsObserver(
            services,
            account,
            connected,
            !sync_state.busy && !sync_state.loading_saved,
        )
    });
}

#[composable]
fn ActiveDeviceContactsObserver(
    services: Handle<AppServices>,
    account: AccountKey,
    connected: bool,
    idle: bool,
) {
    let last_attempt = rememberMutableStateOf(|| None::<u64>);
    let snapshot = rememberDeviceContacts(ContactsWatch::Active).value();
    let status = snapshot.status;
    let revision = snapshot.revision;

    LaunchedEffect((status, revision, connected, idle), async move |_| {
        if !connected || status != ContactsStatus::Ready {
            last_attempt.set(None);
            return;
        }
        if !idle || last_attempt.get_non_reactive() == Some(revision) {
            return;
        }
        let app = services.get();
        let repo = &app.telegram;
        if repo.accounts().value().active_account != Some(account)
            || !repo.contacts_sync().value().sync_enabled
            || contacts_permission() != ContactsPermission::Granted
        {
            return;
        }
        let entries = device_contacts_to_address_book(&snapshot.contacts);
        last_attempt.set(Some(revision));
        repo.dispatch(ClientCommand::AddressBook {
            account,
            action: crangram_client::AddressBookAction::SyncDevice(entries),
        });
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
            if seen.insert(phone.trim_start_matches('+').to_owned()) {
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
