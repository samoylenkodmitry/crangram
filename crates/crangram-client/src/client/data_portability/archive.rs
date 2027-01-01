//! The platform receives only the archive. The client keeps its access checks private.

use std::{collections::HashMap, sync::Arc};

use crate::{ChatId, ChatMessage, MessageAttachment, TelegramClient};

#[derive(Clone, Debug, Default)]
pub(super) struct ArchiveIndex(HashMap<ChatId, Vec<i64>>);

fn visible(row: &ChatMessage) -> bool {
    !row.protected
        && row.ttl_seconds == 0
        && row.ttl_remaining_secs.is_none()
        && !matches!(row.attachment, Some(MessageAttachment::EphemeralMedia(_)))
}

pub(super) fn permitted_chat(client: &TelegramClient, key: i64) -> Option<ChatId> {
    let chat = client.dialogs.get(&key)?.id;
    let allowed = match chat {
        ChatId::User(_) => true,
        ChatId::Secret(_) => false,
        ChatId::Group(id) | ChatId::Channel(id) => client
            .chats
            .get(&id)
            .is_some_and(|record| !record.protected && !record.history_forbidden),
    };
    allowed.then_some(chat)
}

impl ArchiveIndex {
    pub(super) fn include<'a>(
        &'a mut self,
        chat: ChatId,
        rows: &'a [ChatMessage],
    ) -> impl Iterator<Item = &'a ChatMessage> {
        let ids = self.0.entry(chat).or_default();
        rows.iter()
            .filter(|row| visible(row))
            .inspect(move |row| ids.push(row.id))
    }

    pub(super) fn allowed(&self, client: &TelegramClient) -> bool {
        self.0.iter().all(|(chat, ids)| {
            if ids.is_empty() {
                return true;
            }
            let key = chat.stable_key();
            if permitted_chat(client, key) != Some(*chat) {
                return false;
            }
            let Some(history) = client.messages.get(&key) else {
                return false;
            };
            // Scan once. Unrelated arrivals must not invalidate a pending save.
            let mut rows = history.iter();
            ids.iter()
                .all(|id| rows.find(|row| row.id == *id).is_some_and(visible))
        })
    }
}

/// Identifies one account archive while the platform save dialog is open.
#[derive(Clone)]
pub struct ArchiveSave {
    index: Arc<ArchiveIndex>,
    grant: crate::app_lock::ContentAccess,
    preview: Option<crate::SharedBytes>,
}

impl ArchiveSave {
    pub(super) fn new(
        index: ArchiveIndex,
        grant: crate::app_lock::ContentAccess,
        preview: Option<crate::SharedBytes>,
    ) -> Self {
        Self {
            index: Arc::new(index),
            grant,
            preview,
        }
    }

    pub(super) fn into_preview(self) -> Option<crate::SharedBytes> {
        self.preview
    }

    pub(in crate::client) fn allowed(&self, client: &TelegramClient) -> bool {
        client.data_portability.saving.as_ref() == Some(self)
            && client.app_lock.content_access().as_ref() == Some(&self.grant)
            && self.index.allowed(client)
    }
}

impl std::fmt::Debug for ArchiveSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ArchiveSave")
    }
}

impl PartialEq for ArchiveSave {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.index, &other.index)
    }
}

impl Eq for ArchiveSave {}

/// Outcome from the platform save dialog or the final access check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveOutcome {
    /// The destination accepted the complete document.
    Saved,
    /// The user dismissed the dialog.
    Cancelled,
    /// Content access changed before writing.
    Blocked,
    /// The platform could not create or write the document.
    Failed,
}
