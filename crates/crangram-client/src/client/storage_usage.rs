//! Media bytes on this device, grouped by conversation.

mod items;

use std::collections::{HashMap, HashSet};

use cranpose_services::{BlobStoreRef, MediaCache, blob_store};
pub use items::{CachedItem, StorageKind};
use items::{Catalog, Source};

use super::{
    TelegramClient,
    downloads::{self, DocumentId, FileState, unsent_files},
    messaging,
};
pub use crate::storage::FileCacheLimit;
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

/// The device cache of documents and streams. This is part of the total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCacheUsage {
    /// Current budget shared across all signed-in accounts.
    pub limit: FileCacheLimit,
    /// Stored parts, including protected and incomplete downloads.
    pub used_bytes: u64,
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
    /// Saved bytes still owned by a transfer, including paused and interrupted downloads.
    pub queued_bytes: u64,
    /// Individually removable copies, largest first. Their sizes are included in chat totals.
    pub items: Vec<CachedItem>,
    /// Stream and document cache, when the device can open it.
    pub files: Option<FileCacheUsage>,
    /// At least one store or size was unavailable.
    pub incomplete: bool,
}

impl StorageUsage {
    /// Indexed removable files in one conversation, in descending size order.
    /// The original indices let a selection refer to this exact scan.
    pub fn chat_items(&self, chat: ChatId) -> impl Iterator<Item = (usize, &CachedItem)> {
        self.items.iter().enumerate().filter(move |(_, item)| {
            !chat.is_secret() && self.account == Some(item.account) && item.chat == chat
        })
    }

    /// Known bytes on this device, including saved parts of incomplete downloads.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.chats.iter().map(|row| row.bytes).sum::<u64>()
            + self.other_bytes
            + self.queued_bytes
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
    queued: HashSet<String>,
    transfers: HashSet<DocumentId>,
    catalog: Catalog,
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
            queued: downloads::queued_files(client),
            transfers: downloads::queued_documents(client),
            catalog: Catalog::new(client),
            documents,
            dialogs,
        }
    }

    /// Saves the device limit before evicting unused files. Call on the I/O
    /// dispatcher. The report reflects the new sizes, including protected downloads.
    pub fn apply_file_limit(
        self,
        limit: FileCacheLimit,
    ) -> Result<StorageUsage, crate::ClientError> {
        let cache = self
            .cache
            .as_ref()
            .ok_or(crate::ClientError::InvalidState("file cache unavailable"))?;
        limit.save()?;
        cache.set_max_bytes(limit.bytes());
        Ok(self.measure())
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
        usage.items.sort_unstable_by(|left, right| {
            right
                .bytes
                .cmp(&left.bytes)
                .then_with(|| left.chat.cmp(&right.chat))
                .then_with(|| left.name().cmp(right.name()))
        });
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
        let mut owners = document_owners(self.documents.iter().copied());
        // A restored transfer can precede its dialog, message and download target.
        for id in &self.transfers {
            owners.entry(*id).or_insert(None);
        }
        let mut accounted = 0;
        for (id, owner) in owners {
            let uri = id.uri();
            let Some(bytes) = cache.stored_bytes(&uri) else {
                continue;
            };
            if self.transfers.contains(&id) {
                usage.queued_bytes += bytes;
                accounted += bytes;
                continue;
            }
            match owner.filter(|_| !id.shared_with_account(protected)) {
                Some(key) => {
                    let Some(row) = self.dialogs.get_mut(&key) else {
                        continue;
                    };
                    if !cache.contains(&uri) {
                        // A reader can leave a partial stream outside the transfer queue.
                        // Its saved parts are included in the unassigned cache total.
                        continue;
                    }
                    row.bytes += bytes;
                    if let Some(account) = self.account
                        && !row.chat.is_secret()
                        && let Some(item) = self.catalog.document(account, row.chat, id, bytes)
                    {
                        usage.items.push(item);
                    }
                }
                None => usage.shared_bytes += bytes,
            }
            accounted += bytes;
        }
        let stats = cache.stats();
        let total = stats.total_bytes;
        usage.files = FileCacheLimit::from_bytes(stats.max_bytes).map(|limit| FileCacheUsage {
            limit,
            used_bytes: total,
        });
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
            } else if self.queued.contains(&key) {
                usage.queued_bytes += bytes;
            } else if protected.blobs.contains(&key) {
                usage.shared_bytes += bytes;
            } else if let Some(row) = crate::storage::media_owner(media)
                .and_then(|id| self.dialogs.get_mut(&id.stable_key()))
            {
                row.bytes += bytes;
                if let Some(account) = self.account
                    && !row.chat.is_secret()
                    && let Some(item) = self.catalog.blob(account, row.chat, key, bytes)
                {
                    usage.items.push(item);
                }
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

enum Removal<'a> {
    Chat(ChatId),
    Items {
        documents: HashMap<DocumentId, &'a CachedItem>,
        blobs: HashMap<&'a str, &'a CachedItem>,
    },
}

fn accessible(c: &TelegramClient, chat: ChatId) -> bool {
    !chat.is_secret()
        && (c.active_chat == Some(chat)
            || c.dialogs
                .get(&chat.stable_key())
                .is_some_and(|row| row.id == chat))
}

pub(super) fn clear_chat(c: &mut TelegramClient, chat: ChatId) -> Result<bool, crate::ClientError> {
    if !accessible(c, chat) {
        return Ok(false);
    }
    remove(c, Removal::Chat(chat)).map(|count| count > 0)
}

pub(super) fn clear_items(
    c: &mut TelegramClient,
    items: &[CachedItem],
) -> Result<usize, crate::ClientError> {
    let mut documents = HashMap::new();
    let mut blobs = HashMap::new();
    for item in items {
        if c.session.account_key() != Some(item.account) || !accessible(c, item.chat) {
            continue;
        }
        match &item.source {
            Source::Document(id) => {
                documents.insert(*id, item);
            }
            Source::Blob {
                key,
                message_id,
                object,
            } => {
                // An edit can replace the contents under a message-keyed name.
                let current = c
                    .message_media_ids
                    .get(&(item.chat.stable_key(), *message_id));
                if current == object.as_ref() {
                    blobs.insert(key.as_str(), item);
                }
            }
        }
    }
    if documents.is_empty() && blobs.is_empty() {
        return Ok(0);
    }
    remove(c, Removal::Items { documents, blobs })
}

// Shared files, the durable outbox and the live queue can change while the dialog is open.
// Read their current ownership once per confirmation, regardless of the number of items.
fn remove(c: &mut TelegramClient, choice: Removal<'_>) -> Result<usize, crate::ClientError> {
    if !c.app_lock.admits_content() {
        return Ok(0);
    }
    let store = blob_store();
    let keys = store.list_keys(STORE_NAMESPACE)?;
    let protected = CacheReferences::load(c.session.account_key(), &keys)?;
    let mut index = crate::storage::MediaIndex::load(&c.session)?;
    let retained = downloads::retained_files(c);
    let mut selected = Vec::new();
    for blob in keys {
        let Some(owner) = blob
            .strip_prefix(MEDIA_KEY_PREFIX)
            .and_then(crate::storage::media_owner)
        else {
            continue;
        };
        if retained.contains(&blob)
            || protected.unsent.contains(&blob)
            || protected.blobs.contains(&blob)
        {
            continue;
        }
        match &choice {
            Removal::Chat(chat) if *chat == owner => {}
            Removal::Items { blobs, .. } => {
                let Some(item) = blobs.get(blob.as_str()) else {
                    continue;
                };
                if item.chat != owner
                    || store.stored_bytes(STORE_NAMESPACE, &blob)? != Some(item.bytes)
                {
                    continue;
                }
            }
            _ => continue,
        }
        selected.push(blob);
    }

    let mut removed = HashSet::new();
    if let Some(cache) = &c.media_cache {
        let owners = document_owners(
            c.pending_doc_downloads
                .iter()
                .filter_map(|(&(owner, _), target)| Some((owner, DocumentId::of(target)?))),
        );
        let queued = downloads::queued_documents(c);
        for (document, owner) in owners {
            let Some(owner) = owner else { continue };
            if queued.contains(&document) || document.shared_with_account(&protected) {
                continue;
            }
            let uri = document.uri();
            match &choice {
                Removal::Chat(chat) if chat.stable_key() == owner => {}
                Removal::Items { documents, .. } => {
                    let Some(item) = documents.get(&document) else {
                        continue;
                    };
                    if item.chat.stable_key() != owner
                        || cache.stored_bytes(&uri) != Some(item.bytes)
                    {
                        continue;
                    }
                }
                _ => continue,
            }
            if cache.contains(&uri) {
                cache.remove(&uri);
                removed.insert(document);
            }
        }
    }

    let mut deleted = HashSet::new();
    let mut result = Ok(());
    for blob in selected {
        if let Err(error) = store.remove(STORE_NAMESPACE, &blob) {
            result = Err(crate::ClientError::from(error));
            break;
        }
        c.cached_media_keys.remove(&blob);
        deleted.insert(blob);
    }
    if !deleted.is_empty() {
        index.forget(&deleted);
    }
    let affected: Vec<_> = c
        .pending_doc_downloads
        .iter()
        .filter_map(|(&(owner, message), target)| {
            let chat = crate::storage::cloud_chat(owner)?;
            let removed_document = DocumentId::of(target).is_some_and(|id| removed.contains(&id));
            let removed_blob = !deleted.is_empty()
                && (target
                    .motion_cache_key()
                    .is_some_and(|motion| deleted.contains(&media_blob_key(&motion)))
                    || deleted.contains(&media_blob_key(
                        &crate::storage::message_media_cache_key(chat, message),
                    )));
            (removed_document || removed_blob).then_some((chat, message))
        })
        .collect();
    for (chat, id) in affected {
        downloads::mark(c, chat, id, FileState::Remote);
    }
    if !deleted.is_empty() {
        store.flush()?;
    }
    result?;
    Ok(deleted.len() + removed.len())
}
