//! Media references that survive the cleanup of one conversation or account.

use std::collections::HashSet;

use super::{
    AccountKey, ClientError, MEDIA_TIMES_KEY, account_blob_key, downloads, media_blob_key,
    message_media_cache_key, outbox, read_media_times_at_key,
};

#[derive(Default)]
pub(crate) struct CacheReferences {
    pub(super) accounts: Vec<AccountKey>,
    pub(crate) blobs: HashSet<String>,
    pub(crate) unsent: HashSet<String>,
    pub(crate) documents: HashSet<i64>,
}

impl CacheReferences {
    // Read the indexes before removing anything. Missing data and unreadable data
    // have different consequences when the payload belongs to several accounts.
    pub(crate) fn load(active: Option<AccountKey>, keys: &[String]) -> Result<Self, ClientError> {
        let mut owners = Self {
            unsent: outbox::document::pinned(keys),
            ..Self::default()
        };
        let Some(registry) = crate::load_accounts_registry()? else {
            return Ok(owners);
        };
        for entry in registry.accounts {
            let account = entry.key;
            if Some(account) == active {
                continue;
            }
            owners.accounts.push(account);
            let index = account_blob_key(account, MEDIA_TIMES_KEY);
            owners
                .blobs
                .extend(read_media_times_at_key(&index)?.into_keys());
            for download in downloads::load_for_account(account)? {
                owners.documents.insert(download.document_id);
                owners.blobs.insert(media_blob_key(&message_media_cache_key(
                    download.chat,
                    download.message_id,
                )));
            }
        }
        Ok(owners)
    }
}

/// The active account's timestamp index for a single removal.
pub(crate) struct MediaIndex {
    key: String,
    times: std::collections::HashMap<String, u64>,
}

impl MediaIndex {
    pub(crate) fn load(session: &super::SessionRecord) -> Result<Self, ClientError> {
        let key = super::scoped_key_for_session(session, MEDIA_TIMES_KEY);
        let times = read_media_times_at_key(&key)?;
        Ok(Self { key, times })
    }

    pub(crate) fn forget(&mut self, deleted: &HashSet<String>) {
        let before = self.times.len();
        self.times.retain(|key, _| !deleted.contains(key));
        if self.times.len() != before {
            super::save_media_times_at_key(&self.key, &self.times);
        }
    }
}
