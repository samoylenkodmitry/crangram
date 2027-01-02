//! Confirmation belongs to one account and one unlocked visit.
use std::sync::Arc;

use crangram_client::{AccountKey, AddressBookAction, ClientCommand, ContactSummary};

use super::{PickerAccess, SettingsViewModel};

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ContactReview {
    access: PickerAccess,
    contacts: Arc<[ContactSummary]>,
    indices: Arc<[usize]>,
}

impl ContactReview {
    pub(crate) fn len(&self) -> usize {
        self.indices.len()
    }

    pub(crate) fn row(&self, index: usize) -> &ContactSummary {
        &self.contacts[self.indices[index]]
    }
}

impl SettingsViewModel {
    pub(crate) fn on_address_book(&self, account: AccountKey, action: AddressBookAction) {
        if self.contacts_access(account).is_none() {
            return;
        }
        self.contacts_import_error.set(None);
        self.telegram
            .dispatch(ClientCommand::AddressBook { account, action });
    }

    pub(crate) fn contacts_access(&self, account: AccountKey) -> Option<PickerAccess> {
        PickerAccess::capture(&self.telegram).filter(|access| access.account() == Some(account))
    }

    pub(crate) fn on_review_contacts(&self, account: AccountKey) -> Option<ContactReview> {
        let access = self.contacts_access(account)?;
        let contacts = self.telegram.dialogs().value().contacts;
        let indices: Arc<[usize]> = contacts
            .iter()
            .enumerate()
            .filter_map(|(index, row)| (row.user_id != account.user_id).then_some(index))
            .collect();
        if indices.is_empty() {
            self.on_contacts_import_status(Some(
                "No Telegram contacts to review. You can still remove saved numbers.".into(),
            ));
            return None;
        }
        self.on_contacts_import_status(None);
        Some(ContactReview {
            access,
            contacts,
            indices,
        })
    }

    pub(crate) fn on_remove_saved_numbers(&self, access: &PickerAccess) {
        self.remove_contacts(access, AddressBookAction::RemoveSavedNumbers);
    }

    pub(crate) fn on_remove_reviewed(&self, review: ContactReview) {
        let reviewed = (0..review.len())
            .map(|index| review.row(index).user_id)
            .collect();
        self.remove_contacts(&review.access, AddressBookAction::RemoveAll { reviewed });
    }

    fn remove_contacts(&self, access: &PickerAccess, action: AddressBookAction) {
        let state = self.telegram.contacts_sync().value();
        if !state.busy
            && !state.loading_saved
            && access.current(&self.telegram)
            && let Some(account) = access.account()
        {
            self.on_address_book(account, action);
        }
    }
}
