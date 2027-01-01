//! Media bytes on this device, grouped by conversation.

use std::collections::{HashMap, HashSet};

use cranpose_services::{BlobStoreRef, MediaCache, blob_store};

use super::{
    TelegramClient,
    downloads::{self, DocumentId, FileState, unsent_files},
    messaging,
};
use crate::{
    model::ChatId,
    storage::{CacheReferences, MEDIA_KEY_PREFIX, STORE_NAMESPACE, media_blob_key},
};

/// Cached media attributed to a single conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatStorage {
    /// The conversation at the start of the scan.
    pub chat: ChatId,
    /// Display name of the conversation.
    pub title: String,
    /// Payload size of files unique to this conversation.
    pub bytes: u64,
}

/// Local media payload sizes. Each file contributes to one category only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageUsage {
    /// Account at the start of the scan. A confirmation belongs to this account only.
    pub account: Option<crate::AccountKey>,
    /// Conversations in descending order of size.
    pub chats: Vec<ChatStorage>,
    /// Media referenced by several conversations or another signed-in account.
    pub shared_bytes: u64,
    /// Media without a known conversation, including files from past sessions.
    pub other_bytes: u64,
    /// Outgoing files protected from cache clearing.
    pub unsent_bytes: u64,
    /// At least one store or size was unavailable.
    pub incomplete: bool,
}

impl StorageUsage {
    /// Known bytes on this device, including saved parts of incomplete downloads.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.chats.iter().map(|row| row.bytes).sum::<u64>()
            + self.other_bytes
            + self.unsent_bytes
            + self.shared_bytes
    }
}

/// Cache handles and message references for a measurement on the I/O dispatcher.
pub struct StorageScan {
    store: BlobStoreRef,
    account: Option<crate::AccountKey>,
    cache: Option<MediaCache>,
    unsent: HashSet<String>,
    documents: Vec<(i64, DocumentId)>,
    dialogs: HashMap<i64, ChatStorage>,
}

impl StorageScan {
    pub(super) fn new(client: &TelegramClient) -> Self {
        let mut dialogs: HashMap<_, _> = client
            .dialogs
            .values()
            .map(|dialog| {
                (
                    dialog.id.stable_key(),
                    ChatStorage {
                        chat: dialog.id,
                        title: dialog.title.clone(),
                        bytes: 0,
                    },
                )
            })
            .collect();
        if let Some(chat) = client.active_chat {
            dialogs
                .entry(chat.stable_key())
                .or_insert_with(|| ChatStorage {
                    chat,
                    title: messaging::dialog_title_for(client, chat),
                    bytes: 0,
                });
        }
        let documents = client
            .pending_doc_downloads
            .iter()
            .filter_map(|(&(key, _), target)| Some((key, DocumentId::of(target)?)))
            .collect();
        Self {
            store: blob_store(),
            account: client.session.account_key(),
            cache: client.media_cache.clone(),
            unsent: unsent_files(client),
            documents,
            dialogs,
        }
    }

    /// Reads only cache metadata. The client can continue receiving messages during the scan.
    #[must_use]
    pub fn measure(mut self) -> StorageUsage {
        let mut usage = StorageUsage {
            account: self.account,
            ..StorageUsage::default()
        };
        let Ok(keys) = self.store.list_keys(STORE_NAMESPACE) else {
            usage.incomplete = true;
            return usage;
        };
        let Ok(protected) = CacheReferences::load(self.account, &keys) else {
            // Do not suggest clearing a chat if its exclusive bytes are unknown.
            usage.incomplete = true;
            return usage;
        };
        self.measure_documents(&mut usage, &protected);
        self.measure_blobs(&mut usage, &protected, keys);
        usage.chats = self
            .dialogs
            .into_values()
            .filter(|row| row.bytes != 0)
            .collect();
        usage
            .chats
            .sort_unstable_by_key(|row| (std::cmp::Reverse(row.bytes), row.chat));
        usage
    }

    fn measure_documents(&mut self, usage: &mut StorageUsage, protected: &CacheReferences) {
        let Some(cache) = &self.cache else {
            usage.incomplete = true;
            return;
        };
        let owners = document_owners(self.documents.iter().copied());
        let mut accounted = 0;
        for (id, owner) in owners {
            let Some(bytes) = cache.stored_bytes(&id.uri()) else {
                continue;
            };
            match owner.filter(|_| !id.shared_with_account(protected)) {
                Some(key) => {
                    let Some(row) = self.dialogs.get_mut(&key) else {
                        continue;
                    };
                    row.bytes += bytes;
                }
                None => usage.shared_bytes += bytes,
            }
            accounted += bytes;
        }
        let total = cache.stats().total_bytes;
        usage.incomplete |= accounted > total;
        usage.other_bytes += total.saturating_sub(accounted);
    }

    fn measure_blobs(
        &mut self,
        usage: &mut StorageUsage,
        protected: &CacheReferences,
        keys: Vec<String>,
    ) {
        for key in keys {
            let Some(media) = key.strip_prefix(MEDIA_KEY_PREFIX) else {
                continue;
            };
            let bytes = match self.store.stored_bytes(STORE_NAMESPACE, &key) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(_) => {
                    usage.incomplete = true;
                    continue;
                }
            };
            if self.unsent.contains(&key) || protected.unsent.contains(&key) {
                usage.unsent_bytes += bytes;
            } else if protected.blobs.contains(&key) {
                usage.shared_bytes += bytes;
            } else if let Some(row) = crate::storage::media_owner(media)
                .and_then(|id| self.dialogs.get_mut(&id.stable_key()))
            {
                row.bytes += bytes;
            } else {
                usage.other_bytes += bytes;
            }
        }
    }
}

fn document_owners(
    documents: impl Iterator<Item = (i64, DocumentId)>,
) -> HashMap<DocumentId, Option<i64>> {
    let mut owners = HashMap::new();
    // A second conversation shares this URI. Neither chat can evict it alone.
    for (key, document) in documents {
        let owner = owners.entry(document).or_insert(Some(key));
        if *owner != Some(key) {
            *owner = None;
        }
    }
    owners
}

pub(super) fn clear_chat(
    c: &mut TelegramClient,
    chat: ChatId,
) -> Result<bool, crate::error::ClientError> {
    let key = chat.stable_key();
    if chat.is_secret()
        || !(c.active_chat == Some(chat) || c.dialogs.get(&key).is_some_and(|row| row.id == chat))
    {
        return Ok(false);
    }
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    let protected = CacheReferences::load(c.session.account_key(), &keys)?;
    let mut index = crate::storage::MediaIndex::load(&c.session)?;
    let documents = document_owners(
        c.pending_doc_downloads
            .iter()
            .filter_map(|(&(owner, _), target)| Some((owner, DocumentId::of(target)?))),
    );
    let mut removed = HashSet::new();
    if let Some(cache) = &c.media_cache {
        for (document, owner) in documents {
            if owner == Some(key)
                && !document.queued(c)
                && !document.shared_with_account(&protected)
                && cache.contains(&document.uri())
            {
                cache.remove(&document.uri());
                removed.insert(document);
            }
        }
    }
    let affected: Vec<_> = c
        .pending_doc_downloads
        .iter()
        .filter_map(|(&(owner, message), target)| {
            (owner == key && removed.contains(&DocumentId::of(target)?)).then_some(message)
        })
        .collect();
    for id in affected {
        downloads::mark(c, chat, id, FileState::Remote);
    }
    let retained = downloads::retained_files(c);
    let mut deleted = HashSet::new();
    for blob in keys {
        if blob
            .strip_prefix(MEDIA_KEY_PREFIX)
            .and_then(crate::storage::media_owner)
            != Some(chat)
            || retained.contains(&blob)
            || protected.unsent.contains(&blob)
            || protected.blobs.contains(&blob)
        {
            continue;
        }
        store.remove(STORE_NAMESPACE, &blob)?;
        c.cached_media_keys.remove(&blob);
        deleted.insert(blob);
    }
    if !deleted.is_empty() {
        index.forget(&deleted);
        let motion: Vec<_> = c
            .pending_doc_downloads
            .iter()
            .filter_map(|(&(owner, id), target)| {
                if owner != key {
                    return None;
                }
                let motion = target.motion_cache_key()?;
                deleted.contains(&media_blob_key(&motion)).then_some(id)
            })
            .collect();
        for id in motion {
            downloads::mark(c, chat, id, FileState::Remote);
        }
        store.flush()?;
    }
    Ok(!deleted.is_empty() || !removed.is_empty())
}
