//! A storage row describes one physical copy. Its private key is never supplied by the UI.

use std::collections::HashMap;

use super::{DocumentId, TelegramClient};
use crate::{
    AccountKey, ChatId, ChatMessage, MessageAttachment, client::MediaObjectId,
    storage::MEDIA_KEY_PREFIX,
};

/// Buckets in the on-device storage browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageKind {
    /// Pictures, video clips, animations, voice notes and stickers.
    Media,
    /// Other downloaded documents.
    Files,
    /// Music and other audio tracks.
    Music,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Document(DocumentId),
    Blob {
        key: String,
        message_id: i64,
        object: Option<MediaObjectId>,
    },
}

/// A complete cloud copy offered for removal by a storage scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedItem {
    pub(super) account: AccountKey,
    pub(super) source: Source,
    pub(super) chat: ChatId,
    pub(super) bytes: u64,
    kind: StorageKind,
    name: String,
}

impl CachedItem {
    /// Conversation that owns the copy.
    #[must_use]
    pub fn chat(&self) -> ChatId {
        self.chat
    }

    /// Local payload size at the time of measurement.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Storage tab for this item.
    #[must_use]
    pub fn kind(&self) -> StorageKind {
        self.kind
    }

    /// Attachment name or media description without a message body.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

struct Label {
    kind: StorageKind,
    name: String,
    object: Option<MediaObjectId>,
}

impl Label {
    fn from_message(row: &ChatMessage, object: Option<MediaObjectId>) -> Option<Self> {
        use StorageKind::{Files, Media, Music};
        let (kind, fallback, title) = match row.attachment.as_ref()? {
            MessageAttachment::Photo { .. } => (Media, "Photo", None),
            MessageAttachment::LivePhoto { .. } => (Media, "Live photo", None),
            MessageAttachment::VoiceNote { .. } => (Media, "Voice message", None),
            MessageAttachment::Sticker { .. } => (Media, "Sticker", None),
            MessageAttachment::Video { file_name, .. } => (Media, "Video", Some(file_name)),
            MessageAttachment::Document { file_name, .. } => (Files, "File", Some(file_name)),
            MessageAttachment::Audio { title, .. } => (Music, "Audio", Some(title)),
            _ => return None,
        };
        let name = title
            .filter(|name| !row.protected && !name.trim().is_empty())
            .map_or_else(|| format!("{fallback} · {}", row.time_label), String::clone);
        Some(Self { kind, name, object })
    }
}

// Collect labels in one pass over loaded messages. The I/O dispatcher never needs message bodies.
#[derive(Default)]
pub(super) struct Catalog {
    messages: HashMap<(i64, i64), Label>,
    documents: HashMap<(i64, DocumentId), i64>,
}

impl Catalog {
    pub(super) fn new(client: &TelegramClient) -> Self {
        let mut catalog = Self::default();
        for (&owner, rows) in &client.messages {
            for row in rows {
                let key = (owner, row.id);
                let object = client.message_media_ids.get(&key).copied();
                if let Some(label) = Label::from_message(row, object) {
                    catalog.messages.insert(key, label);
                }
            }
        }
        for (&(owner, message), target) in &client.pending_doc_downloads {
            if let Some(document) = DocumentId::of(target) {
                catalog
                    .documents
                    .entry((owner, document))
                    .and_modify(|id| *id = (*id).max(message))
                    .or_insert(message);
            }
        }
        catalog
    }

    pub(super) fn document(
        &self,
        account: AccountKey,
        chat: ChatId,
        id: DocumentId,
        bytes: u64,
    ) -> Option<CachedItem> {
        let owner = chat.stable_key();
        let message = self.documents.get(&(owner, id))?;
        let label = self.messages.get(&(owner, *message))?;
        Some(CachedItem {
            account,
            chat,
            bytes,
            source: Source::Document(id),
            kind: label.kind,
            name: label.name.clone(),
        })
    }

    pub(super) fn blob(
        &self,
        account: AccountKey,
        chat: ChatId,
        key: String,
        bytes: u64,
    ) -> Option<CachedItem> {
        let media = key.strip_prefix(MEDIA_KEY_PREFIX)?;
        if media.starts_with("cloud_thumb_") {
            return None;
        }
        let (variant, remainder) = media.split_once('_')?;
        let (owner, tail) = remainder.split_once('_')?;
        if owner.parse::<i64>().ok()? != chat.stable_key() {
            return None;
        }
        let message_id = tail.split('_').next()?.parse::<i64>().ok()?;
        let label = self.messages.get(&(chat.stable_key(), message_id));
        let object = label.and_then(|label| label.object);
        let (kind, name) = match variant {
            "photo" | "motion" => {
                let title = if variant == "motion" {
                    "Motion clip".into()
                } else {
                    label.map_or_else(|| "Photo".into(), |entry| entry.name.clone())
                };
                (StorageKind::Media, title)
            }
            // Older primary keys can be reused on edits. Require a current object identity.
            "cloud" if object.is_some() => (label?.kind, label?.name.clone()),
            _ => return None,
        };
        Some(CachedItem {
            account,
            chat,
            bytes,
            kind,
            name,
            source: Source::Blob {
                key,
                message_id,
                object,
            },
        })
    }
}
