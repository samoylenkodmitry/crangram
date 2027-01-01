//! Per-account contact import receipts. Telegram returns client IDs for the
//! numbers it could not process. Those rows remain eligible on the next change.

use std::collections::BTreeSet;

use cranpose_services::blob_store;

use crate::{
    AccountKey, AddressBookContact,
    storage::{CONTACT_RECEIPTS, STORE_NAMESPACE, account_blob_key},
};

type Digest = [u8; 32];

fn fingerprint(contact: &AddressBookContact) -> Digest {
    let mut bytes = Vec::new();
    for field in [
        contact.phone.trim_start_matches('+'),
        &contact.first_name,
        &contact.last_name,
    ] {
        bytes.extend_from_slice(&(field.len() as u64).to_le_bytes());
        bytes.extend_from_slice(field.as_bytes());
    }
    crangram_crypto::sha256(&bytes)
}

fn load(key: &str) -> BTreeSet<Digest> {
    let Ok(Some(bytes)) = blob_store().read(STORE_NAMESPACE, key) else {
        return BTreeSet::new();
    };
    let (records, partial) = bytes.as_chunks::<32>();
    if !partial.is_empty() {
        return BTreeSet::new();
    }
    records.iter().copied().collect()
}

pub(super) fn clear(owner: AccountKey) {
    let key = account_blob_key(owner, CONTACT_RECEIPTS);
    if let Err(error) = blob_store().remove(STORE_NAMESPACE, &key) {
        log::warn!("Failed to remove address book receipts: {error}");
    }
}

pub(in crate::client) struct Batch {
    owner: AccountKey,
    accepted: BTreeSet<Digest>,
    sent: Vec<Digest>,
}

impl Batch {
    pub(super) fn prepare(owner: AccountKey, contacts: &mut Vec<AddressBookContact>) -> Self {
        let previous = load(&account_blob_key(owner, CONTACT_RECEIPTS));
        let mut accepted = BTreeSet::new();
        let mut sent = Vec::new();
        // Only keep receipts for contacts still in this snapshot. Removing a
        // local contact never sends a deletion to Telegram.
        contacts.retain(|contact| {
            let digest = fingerprint(contact);
            let changed = !previous.contains(&digest);
            accepted.insert(digest);
            if changed {
                sent.push(digest);
            }
            changed
        });
        Self {
            owner,
            accepted,
            sent,
        }
    }

    pub(super) fn retry(&mut self, ids: &[i64]) {
        for &id in ids {
            if let Ok(number) = usize::try_from(id)
                && let Some(index) = number.checked_sub(1)
                && let Some(digest) = self.sent.get(index)
            {
                self.accepted.remove(digest);
            }
        }
    }

    pub(super) fn finish(self, account: Option<AccountKey>) {
        if account != Some(self.owner) {
            return;
        }
        let key = account_blob_key(self.owner, CONTACT_RECEIPTS);
        let records: Vec<_> = self.accepted.into_iter().collect();
        if let Err(error) = blob_store().write_cached(STORE_NAMESPACE, &key, records.as_flattened())
        {
            log::warn!("Failed to save address book receipts: {error}");
        }
    }
}
