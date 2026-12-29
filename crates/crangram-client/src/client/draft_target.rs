//! Local and cloud writes address the composer that produced the edit.

use std::collections::HashMap;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, messaging};
use crate::{
    AuthStage, ChatId, ClientCommand, DirtySlices,
    storage::{save_drafts_for_session, save_topic_drafts_for_session},
};

// The server date orders updates from different devices. The edit revision
// orders this client's saves, including two writes in the same second.
#[derive(Default)]
pub(super) struct Version {
    date: Option<i32>,
    revision: u64,
    unsynced: bool,
}

pub(crate) struct Write {
    target: DraftTarget,
    revision: u64,
}

impl Write {
    pub(super) fn on_result(self, client: &mut TelegramClient, body: &[u8]) {
        if !matches!(bool::from_bytes(body), Ok(true)) {
            self.failed(client);
        } else if let Some(version) = client.draft_versions.get_mut(&self.target)
            && version.revision == self.revision
        {
            version.unsynced = false;
        }
    }

    pub(super) fn failed(self, client: &mut TelegramClient) {
        if client
            .draft_versions
            .get(&self.target)
            .is_some_and(|version| version.revision == self.revision && version.unsynced)
        {
            client.status_banner = Some("Telegram could not sync this draft.".into());
            client.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

/// A chat composer or a specific forum topic within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DraftTarget {
    /// Chat that owns this draft.
    pub chat: ChatId,
    /// Root message of a forum topic. The main composer has no topic.
    pub topic_id: Option<i32>,
}

impl DraftTarget {
    pub(super) fn active(c: &TelegramClient, chat: ChatId) -> Self {
        let topic_id = c.topic_id().filter(|_| c.active_chat == Some(chat));
        Self { chat, topic_id }
    }

    pub(super) fn is_active(self, c: &TelegramClient) -> bool {
        c.active_chat == Some(self.chat) && c.topic_id() == self.topic_id
    }

    /// Builds a save or clear command that survives a change in the selected topic.
    #[must_use]
    pub fn command(self, text: String) -> ClientCommand {
        let chat = self.chat;
        match self.topic_id {
            Some(topic_id) => ClientCommand::SaveTopicDraft {
                chat,
                topic_id,
                text,
            },
            None => ClientCommand::SaveDraft { chat, text },
        }
    }

    fn thread_root(self) -> Option<i32> {
        self.topic_id
            .filter(|&id| id > crate::TopicHistory::GENERAL)
    }

    /// Captures the addressed message and optional thread root for a pending upload.
    #[must_use]
    pub fn upload_reply_ids(self, parent: Option<i64>) -> (Option<i64>, Option<i32>) {
        messaging::reply_ids(self.thread_root(), parent)
    }

    /// Addresses a message or a quote within the selected forum topic.
    #[must_use]
    pub fn reply_header(self, parent: Option<i64>) -> Option<enums::InputReplyTo> {
        let (reply, root) = self.upload_reply_ids(parent);
        messaging::reply_header(reply.and_then(|id| i32::try_from(id).ok()), root)
    }

    fn valid(self) -> bool {
        self.topic_id
            .is_none_or(|id| id > 0 && matches!(self.chat, ChatId::Channel(_)))
    }

    /// Builds a Telegram draft update. Secret drafts never leave this device.
    #[must_use]
    pub fn cloud_request(
        self,
        peer: enums::InputPeer,
        text: String,
    ) -> Option<functions::messages::SaveDraft> {
        self.cloud_request_with_entities(peer, text, Vec::new())
    }

    /// Builds a Telegram draft update with optional UTF-16 message entities.
    #[must_use]
    pub fn cloud_request_with_entities(
        self,
        peer: enums::InputPeer,
        text: String,
        entities: Vec<enums::MessageEntity>,
    ) -> Option<functions::messages::SaveDraft> {
        if self.chat.is_secret() || !self.valid() {
            return None;
        }
        Some(functions::messages::SaveDraft {
            no_webpage: false,
            invert_media: false,
            reply_to: messaging::reply_header(None, self.thread_root()),
            peer,
            message: text,
            entities: (!entities.is_empty()).then_some(entities),
            media: None,
            effect: None,
            suggested_post: None,
            rich_message: None,
        })
    }

    pub(super) fn text(self, c: &TelegramClient) -> Option<&str> {
        let key = self.chat.stable_key();
        match self.topic_id {
            Some(id) => c
                .topic_drafts
                .get(&(key, id))
                .map(String::as_str)
                .or_else(|| {
                    c.forum_topics
                        .get(&key)?
                        .rows()
                        .iter()
                        .find(|t| t.id == id)?
                        .draft
                        .as_deref()
                }),
            None => c
                .drafts
                .get(&key)
                .map(String::as_str)
                .or_else(|| c.dialogs.get(&key)?.draft.as_deref()),
        }
    }

    pub(super) fn save(self, c: &mut TelegramClient, text: String) {
        // The old pane can dispose after logout or after opening another topic.
        if !matches!(c.auth_stage, AuthStage::Authorized) || !self.valid() {
            return;
        }
        if !self.store(c, &text) {
            return;
        }
        if self.chat.is_secret() {
            return;
        }
        let version = c.draft_versions.entry(self).or_default();
        version.revision += 1;
        version.unsynced = true;
        let write = Write {
            target: self,
            revision: version.revision,
        };
        if let Some(peer) = c.input_peer_for(self.chat) {
            let parsed = crate::parse_markdown(&text);
            let entities = crate::rich_text::encode_entities_with_users(
                &parsed.text,
                &parsed.entities,
                |uid| c.input_user_for(uid),
            );
            if let Some(req) = self.cloud_request_with_entities(peer, parsed.text, entities) {
                c.send_rpc_tracked(&req, PendingRpc::SaveDraft(write));
            }
        }
    }

    pub(super) fn clear(self, c: &mut TelegramClient) {
        self.store(c, "");
        if let Some(version) = c.draft_versions.get_mut(&self) {
            version.revision += 1;
            version.unsynced = false;
        }
    }

    pub(super) fn receive(c: &mut TelegramClient, update: &types::UpdateDraftMessage) {
        if update.saved_peer_id.is_some() || !matches!(c.auth_stage, AuthStage::Authorized) {
            return;
        }
        let target = Self {
            chat: crate::updates::peer_to_chat_id(&update.peer),
            topic_id: update.top_msg_id,
        };
        if !target.valid() {
            return;
        }
        let date = match &update.draft {
            enums::DraftMessage::DraftMessage(draft) => Some(draft.date),
            enums::DraftMessage::Empty(empty) => empty.date,
        };
        let decoded = crate::updates::draft_text(Some(&update.draft));
        let text = decoded.as_deref().unwrap_or_default();
        let key = target.chat.stable_key();
        // An existing local file may predate this session. A matching update
        // acknowledges it. An unrelated update cannot discard an offline edit.
        let cached = match target.topic_id {
            Some(id) => c.topic_drafts.contains_key(&(key, id)),
            None => c.drafts.contains_key(&key),
        };
        let matching = target.text(c).unwrap_or_default() == text;
        let version = c.draft_versions.entry(target).or_insert_with(|| Version {
            unsynced: cached,
            ..Version::default()
        });
        if date
            .zip(version.date)
            .is_some_and(|(next, last)| next < last)
        {
            return;
        }
        if let Some(date) = date {
            version.date = Some(date);
        }
        if matching {
            version.unsynced = false;
        } else if !version.unsynced {
            target.store(c, text);
        }
    }

    fn store(self, c: &mut TelegramClient, text: &str) -> bool {
        if self.text(c).unwrap_or_default() == text {
            return false;
        }
        let key = self.chat.stable_key();
        let draft = (!text.is_empty()).then(|| text.to_owned());
        let result = match self.topic_id {
            Some(id) => {
                update(&mut c.topic_drafts, (key, id), &draft);
                if let Some(topic) = c
                    .forum_topics
                    .get_mut(&key)
                    .and_then(|topics| topics.rows.iter_mut().find(|t| t.id == id))
                {
                    topic.draft = draft;
                }
                c.mark_dirty_slices(DirtySlices::MESSAGES);
                save_topic_drafts_for_session(&c.session, &c.topic_drafts)
            }
            None => {
                update(&mut c.drafts, key, &draft);
                if let Some(dialog) = c.dialogs.get_mut(&key) {
                    dialog.draft = draft;
                }
                c.mark_dirty_slices(DirtySlices::DIALOGS);
                save_drafts_for_session(&c.session, &c.drafts)
            }
        };
        if let Err(err) = result {
            log::warn!("failed to persist draft: {err}");
            c.status_banner = Some("Could not save this draft on this device.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
        true
    }
}

fn update<K: Eq + core::hash::Hash>(
    drafts: &mut HashMap<K, String>,
    key: K,
    draft: &Option<String>,
) {
    match draft {
        Some(text) => {
            drafts.insert(key, text.clone());
        }
        None => {
            drafts.remove(&key);
        }
    }
}
