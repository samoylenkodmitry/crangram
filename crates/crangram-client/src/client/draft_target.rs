//! Local and cloud writes address the composer that produced the edit.

use std::{collections::HashMap, sync::Arc};

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, draft_reply, messaging};
use crate::{
    AuthStage, ChatId, ClientCommand, DirtySlices, DraftReply,
    storage::{
        DraftSync, save_draft_preview_prefs_for_session, save_drafts_for_session,
        save_topic_drafts_for_session,
    },
};

/// Link-preview placement preference attached to a synced draft (`M04`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DraftPreviewPreference {
    /// Let Telegram generate a default web preview below the message.
    #[default]
    Automatic,
    /// Suppress webpage preview (`messages.saveDraft.no_webpage = true`).
    Disabled,
    /// Render media / link preview above the message text (`messages.saveDraft.invert_media = true`).
    MediaAbove,
}

impl DraftPreviewPreference {
    pub(crate) const fn from_draft(draft: &types::DraftMessage) -> Self {
        if draft.message.is_empty() {
            Self::Automatic
        } else if draft.no_webpage {
            Self::Disabled
        } else if draft.invert_media {
            Self::MediaAbove
        } else {
            Self::Automatic
        }
    }

    /// Returns `true` when webpage previews are suppressed on this draft.
    #[must_use]
    pub const fn no_webpage(self) -> bool {
        matches!(self, Self::Disabled)
    }

    /// Returns `true` when media/preview should appear above text on this draft.
    #[must_use]
    pub const fn invert_media(self) -> bool {
        matches!(self, Self::MediaAbove)
    }

    pub(crate) const fn to_byte(self) -> u8 {
        match self {
            Self::Automatic => 0,
            Self::Disabled => 1,
            Self::MediaAbove => 2,
        }
    }

    pub(crate) const fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::Disabled,
            2 => Self::MediaAbove,
            _ => Self::Automatic,
        }
    }
}

// The server date orders updates from different devices. The edit revision
// orders this client's saves, including two writes in the same second.
#[derive(Default)]
pub(super) struct Version {
    sync: DraftSync,
    revision: u64,
}

/// A different Telegram copy received while this device has an unsaved edit.
/// Both copies stay together in the account cache until the sender chooses
/// a version or Telegram confirms a matching edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftConflict {
    /// The composer to which both drafts belong.
    pub target: DraftTarget,
    /// The remote Markdown, empty for a deletion or a reply without text.
    pub text: String,
    /// Reply header received from Telegram, if the source allows it.
    pub reply: Option<DraftReply>,
    /// Link preview position of the remote draft.
    pub preview: DraftPreviewPreference,
    /// Message effect to match against the active Telegram effects catalog.
    pub effect: Option<i64>,
    /// Server edit time in Unix seconds. Telegram can omit it on deletion.
    pub date: Option<i32>,
}

/// The copy selected after reviewing a draft conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftChoice {
    /// Save this device's draft on Telegram.
    Local,
    /// Use the copy already on Telegram without another network write.
    Telegram,
}

pub(crate) struct Write {
    target: DraftTarget,
    reviewed: Option<Arc<DraftConflict>>,
    revision: u64,
}

impl Write {
    pub(super) fn on_result(self, client: &mut TelegramClient, body: &[u8]) {
        if !matches!(bool::from_bytes(body), Ok(true)) {
            self.failed(client);
            return;
        }
        if self.target.conflict(client) == self.reviewed.as_ref()
            && let Some(version) = client.draft_versions.get_mut(&self.target)
            && version.revision == self.revision
            && version.sync.pending
        {
            version.sync.pending = false;
            self.target.persist(client);
        }
        // The last response can belong to an older revision.
        client.mark_dirty_slices(DirtySlices::MESSAGES);
    }

    pub(super) fn failed(self, client: &mut TelegramClient) {
        client.mark_dirty_slices(DirtySlices::MESSAGES);
        if client
            .draft_versions
            .get(&self.target)
            .is_some_and(|version| version.revision == self.revision && version.sync.pending)
        {
            client.status_banner = Some("Telegram could not sync this draft.".into());
            client.mark_dirty_slices(DirtySlices::BANNER.union(DirtySlices::MESSAGES));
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

    /// A topic-less post in a forum goes to General. A selected topic survives
    /// navigation, so retries must check this target instead of the visible chat.
    pub(super) fn topic_restriction(self, c: &TelegramClient) -> Option<&'static str> {
        let ChatId::Channel(id) = self.chat else {
            return None;
        };
        let chat = c.chats.get(&id)?;
        if !chat.is_forum {
            return self
                .topic_id
                .is_some()
                .then_some("This chat no longer has forum topics.");
        }
        if !chat.can_post || chat.history_forbidden {
            return Some("You can no longer post in this forum.");
        }
        c.forum_topics
            .get(&self.chat.stable_key())?
            .posting_restriction(
                self.topic_id.unwrap_or(crate::TopicHistory::GENERAL),
                chat,
                c.session.user_id,
            )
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

    pub(super) fn thread_root(self) -> Option<i32> {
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

    pub(crate) fn valid(self) -> bool {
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
        self.cloud_request_with_options(peer, text, entities, DraftPreviewPreference::Automatic)
    }

    /// Builds a Telegram draft update with UTF-16 entities and link-preview preferences (`M04`).
    #[must_use]
    pub fn cloud_request_with_options(
        self,
        peer: enums::InputPeer,
        text: String,
        entities: Vec<enums::MessageEntity>,
        preview: DraftPreviewPreference,
    ) -> Option<functions::messages::SaveDraft> {
        if self.chat.is_secret() || !self.valid() {
            return None;
        }
        Some(functions::messages::SaveDraft {
            no_webpage: preview.no_webpage(),
            invert_media: preview.invert_media(),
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

    pub(crate) fn preview_preference(self, c: &TelegramClient) -> DraftPreviewPreference {
        c.draft_preview_prefs
            .get(&(self.chat.stable_key(), self.topic_id))
            .copied()
            .unwrap_or_default()
    }

    fn state(self, c: &TelegramClient) -> Option<&crate::storage::DraftState> {
        let key = self.chat.stable_key();
        match self.topic_id {
            Some(id) => c.topic_drafts.states.get(&(key, id)),
            None => c.drafts.states.get(&key),
        }
    }

    fn stored_sync(self, c: &TelegramClient) -> Option<DraftSync> {
        self.state(c)?.sync
    }

    pub(super) fn revision(self, c: &TelegramClient) -> u64 {
        c.draft_versions.get(&self).map_or(0, |v| v.revision)
    }

    fn version(self, c: &mut TelegramClient) -> &mut Version {
        let stored = self.stored_sync(c);
        c.draft_versions.entry(self).or_insert_with(|| Version {
            sync: stored.unwrap_or_default(),
            ..Version::default()
        })
    }

    // A list page can arrive after a live update or an unconfirmed local change.
    pub(super) fn seed_options(self, c: &mut TelegramClient, draft: Option<&enums::DraftMessage>) {
        let active = c.draft_versions.get(&self);
        let sync = active.map(|v| v.sync).or_else(|| self.stored_sync(c));
        if let Some(sync) = sync {
            if sync.pending {
                // A restart can lose the write receipt. Only an exact match confirms it.
                if let Some(incoming) = draft {
                    self.apply_cloud(c, incoming);
                }
                return;
            }
            // A page is the only source for changes made while the app was
            // closed. An absent draft or a tie cannot supersede a local edit.
            if let (Some(last), Some(incoming)) = (sync.date, draft)
                && let Some(date) = draft_date(incoming)
            {
                if date > last {
                    self.apply_cloud(c, incoming);
                }
                return;
            }
            if active.is_some() {
                return;
            }
        }
        // A restarted client may have the same text on disk without a reply header.
        let cached = self.cached_text(c);
        if cached.is_some() && cached != crate::updates::draft_text(draft).as_deref() {
            return;
        }
        let preserve_preview = cached.is_some();
        let preference = match draft {
            Some(enums::DraftMessage::DraftMessage(body)) => {
                let reply = draft_reply::incoming(self, c, body);
                self.version(c).sync.date = Some(body.date);
                self.store_reply(c, reply);
                DraftPreviewPreference::from_draft(body)
            }
            _ => DraftPreviewPreference::Automatic,
        };
        if !preserve_preview {
            self.change_preview(c, preference);
        }
        if let Some(draft) = draft
            && self.effect(c).is_none()
        {
            self.apply_effect(c, self.incoming_effect(draft));
        }
    }

    pub(super) fn reply(self, c: &TelegramClient) -> Option<&DraftReply> {
        self.state(c)?
            .reply
            .as_ref()
            .filter(|r| draft_reply::accepts(self, c, r))
    }

    fn state_mut(self, c: &mut TelegramClient) -> &mut crate::storage::DraftState {
        let key = self.chat.stable_key();
        match self.topic_id {
            Some(id) => c.topic_drafts.states.entry((key, id)).or_default(),
            None => c.drafts.states.entry(key).or_default(),
        }
    }

    fn store_reply(self, c: &mut TelegramClient, reply: Option<DraftReply>) -> bool {
        if self.state(c).and_then(|s| s.reply.as_ref()) == reply.as_ref() {
            return false;
        }
        self.state_mut(c).reply = reply;
        if self.is_active(c) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        true
    }

    pub(super) fn compose_quote(
        self,
        c: &mut TelegramClient,
        selection: crate::SelectedQuote,
    ) -> super::DispatchFeedback {
        use super::DispatchFeedback;
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || (c.active_chat != Some(selection.source)
                && !super::discussion::contains_quote(c, &selection))
        {
            return DispatchFeedback::rejected(
                c,
                "Open the original chat to compose a reply.".into(),
            );
        }
        if let Err(reason) = super::quoted_reply::validate(c, self.chat, &selection) {
            return DispatchFeedback::rejected(c, reason.into());
        }
        if super::contact_policy::reject(c, self.chat) {
            return DispatchFeedback::KeepDraft;
        }
        let reply = DraftReply::External(selection);
        if self
            .state(c)
            .and_then(|state| state.reply.as_ref())
            .is_some_and(|existing| existing != &reply)
        {
            return DispatchFeedback::rejected(
                c,
                "This chat already has a draft reply. Finish it or choose another chat.".into(),
            );
        }
        if let DraftReply::External(selection) = &reply {
            super::discussion::retain_quote(c, selection);
        }
        super::discussion::close(c);
        super::sync::handle_open_chat(c, Some(self.chat));
        self.set_reply(c, Some(reply));
        DispatchFeedback::Handled
    }

    pub(super) fn set_reply(self, c: &mut TelegramClient, reply: Option<DraftReply>) {
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || !self.valid()
            || self.chat.is_secret()
            || !self.is_active(c)
            || reply
                .as_ref()
                .is_some_and(|r| !draft_reply::accepts(self, c, r))
            || !self.store_reply(c, reply)
        {
            return;
        }
        let parsed = crate::parse_markdown(self.text(c).unwrap_or_default());
        self.send_cloud_draft(c, parsed);
    }

    fn attach_reply(
        self,
        c: &TelegramClient,
        header: &mut Option<enums::InputReplyTo>,
    ) -> Option<()> {
        if let Some(reply) = self.reply(c) {
            *header = match reply {
                DraftReply::Local(reply) => self.reply_header(Some(reply.message_id)),
                DraftReply::External(selection) => {
                    let source = super::quoted_reply::peer(c, selection.source)?;
                    super::quoted_reply::header(self, selection.message_id, source)
                }
            };
            if let Some(quote) = reply.quote() {
                quote
                    .clone()
                    .apply_with_users(header, |uid| c.input_user_for(uid));
            }
        }
        Some(())
    }

    fn effect(self, c: &TelegramClient) -> Option<i64> {
        if self.topic_id.is_some() {
            return None;
        }
        super::effects_dice_emoji::draft_effect(c, self.chat)
    }

    fn incoming_effect(self, draft: &enums::DraftMessage) -> Option<i64> {
        if self.topic_id.is_none()
            && matches!(self.chat, ChatId::User(_))
            && let enums::DraftMessage::DraftMessage(body) = draft
            && !body.message.is_empty()
        {
            return body.effect;
        }
        None
    }

    fn apply_effect(self, c: &mut TelegramClient, effect: Option<i64>) {
        if self.topic_id.is_none() {
            super::effects_dice_emoji::set_draft_effect(c, self.chat, effect);
        }
    }

    fn change_preview(self, c: &mut TelegramClient, preference: DraftPreviewPreference) -> bool {
        if self.preview_preference(c) == preference {
            return false;
        }
        let key = (self.chat.stable_key(), self.topic_id);
        if preference == DraftPreviewPreference::Automatic {
            c.draft_preview_prefs.remove(&key);
        } else {
            c.draft_preview_prefs.insert(key, preference);
        }
        if self.is_active(c) {
            c.mark_dirty_slices(DirtySlices::MESSAGES);
        }
        true
    }

    fn store_preview(self, c: &mut TelegramClient, preference: DraftPreviewPreference) -> bool {
        if !self.change_preview(c, preference) {
            return false;
        }
        if let Err(err) = save_draft_preview_prefs_for_session(&c.session, &c.draft_preview_prefs) {
            log::warn!("failed to persist draft preview preferences: {err}");
        }
        true
    }

    pub(super) fn set_preview_preference(
        self,
        c: &mut TelegramClient,
        preference: DraftPreviewPreference,
    ) {
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || !self.valid()
            || !self.store_preview(c, preference)
        {
            return;
        }
        self.sync_options(c);
    }

    pub(super) fn needs_sync(self, c: &TelegramClient) -> bool {
        !self.chat.is_secret()
            && self.is_active(c)
            && c.draft_versions
                .get(&self)
                .map(|version| version.sync)
                .or_else(|| self.stored_sync(c))
                .is_some_and(|state| state.pending)
            && !c
                .pending_rpcs
                .values()
                .any(|rpc| matches!(rpc,PendingRpc::SaveDraft(write) if write.target==self))
    }

    pub(super) fn conflict(self, c: &TelegramClient) -> Option<&Arc<DraftConflict>> {
        self.state(c)?.conflict.as_ref()
    }

    pub(super) fn resolve(
        c: &mut TelegramClient,
        draft: &Arc<DraftConflict>,
        current: &str,
        choice: DraftChoice,
    ) {
        let target = draft.target;
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || !target.needs_sync(c)
            || !c.app_lock.visible()
            || !target
                .conflict(c)
                .is_some_and(|pending| Arc::ptr_eq(pending, draft))
            || target.cached_text(c).unwrap_or_default() != current
        {
            return;
        }
        match choice {
            DraftChoice::Local => target.retry_current(c, current),
            DraftChoice::Telegram => {
                let version = target.version(c);
                version.revision += 1;
                version.sync.pending = false;
                target.store(c, &draft.text);
                let reply = draft
                    .reply
                    .as_ref()
                    .filter(|r| draft_reply::accepts(target, c, r));
                target.store_reply(c, reply.cloned());
                target.store_preview(c, draft.preview);
                target.apply_effect(c, draft.effect);
                target.persist(c);
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
        }
    }

    pub(super) fn retry(self, c: &mut TelegramClient, current: &str) {
        if self.conflict(c).is_none() {
            self.retry_current(c, current);
        }
    }

    fn retry_current(self, c: &mut TelegramClient, current: &str) {
        if !matches!(c.auth_stage, AuthStage::Authorized)
            || !self.needs_sync(c)
            || !c.app_lock.visible()
        {
            return;
        }
        if !c.link.is_ready() {
            c.status_banner = Some("Reconnect to sync this draft.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
        if self.cached_text(c).unwrap_or_default() != current {
            return;
        }
        if self.state(c).is_some_and(|s| s.reply.is_some()) && self.reply(c).is_none() {
            c.status_banner = Some("Review the quoted message before syncing.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
        self.write_cloud_draft(c, crate::parse_markdown(current));
        if self.needs_sync(c) {
            c.status_banner = Some(
                "The draft is still saved on this device. Check the conversation and reply.".into(),
            );
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }

    pub(super) fn sync_options(self, c: &mut TelegramClient) {
        if let Some(existing_text) = self.text(c)
            && !existing_text.is_empty()
            && !self.chat.is_secret()
        {
            let parsed = crate::parse_markdown(existing_text);
            self.send_cloud_draft(c, parsed);
        }
    }

    fn send_cloud_draft(self, c: &mut TelegramClient, parsed: crate::RichText) {
        if self.conflict(c).is_some() {
            self.version(c).revision += 1;
            self.persist(c);
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
        self.write_cloud_draft(c, parsed);
    }

    fn write_cloud_draft(self, c: &mut TelegramClient, parsed: crate::RichText) {
        // An options-only edit can start from a list page. Preserve the original
        // Markdown as well as the edit before the network can acknowledge it.
        if !parsed.text.is_empty()
            && self.cached_text(c).is_none()
            && let Some(text) = self.text(c).map(str::to_owned)
        {
            let key = self.chat.stable_key();
            if let Some(id) = self.topic_id {
                c.topic_drafts.texts.insert((key, id), text);
            } else {
                c.drafts.texts.insert(key, text);
            }
        }
        let version = self.version(c);
        version.revision += 1;
        version.sync.pending = true;
        let write = Write {
            target: self,
            revision: version.revision,
            reviewed: self.conflict(c).cloned(),
        };
        self.persist(c);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        if let Some(peer) = c.input_peer_for(self.chat) {
            let preference = self.preview_preference(c);
            let entities = crate::rich_text::encode_entities_with_users(
                &parsed.text,
                &parsed.entities,
                |uid| c.input_user_for(uid),
            );
            if let Some(mut req) =
                self.cloud_request_with_options(peer, parsed.text, entities, preference)
            {
                // Keep the edit locally pending until the source peer can be resolved.
                if self.attach_reply(c, &mut req.reply_to).is_none() {
                    return;
                }
                if !req.message.is_empty() {
                    req.effect = self.effect(c);
                }
                c.send_rpc_tracked(&req, PendingRpc::SaveDraft(write));
            }
        }
    }

    fn cached_text(self, c: &TelegramClient) -> Option<&str> {
        let key = self.chat.stable_key();
        match self.topic_id {
            Some(id) => c.topic_drafts.get(&(key, id)),
            None => c.drafts.get(&key),
        }
        .map(String::as_str)
    }

    pub(super) fn text(self, c: &TelegramClient) -> Option<&str> {
        let key = self.chat.stable_key();
        self.cached_text(c).or_else(|| match self.topic_id {
            Some(id) => c
                .forum_topics
                .get(&key)?
                .rows()
                .iter()
                .find(|t| t.id == id)?
                .draft
                .as_deref(),
            None => c.dialogs.get(&key)?.draft.as_deref(),
        })
    }

    pub(super) fn save(self, c: &mut TelegramClient, text: String) {
        // The old pane can dispose after logout or after opening another topic.
        if !matches!(c.auth_stage, AuthStage::Authorized) || !self.valid() {
            return;
        }
        if !self.store(c, &text) {
            return;
        }
        if text.is_empty() {
            self.apply_effect(c, None);
        }
        let parsed = crate::parse_markdown(&text);
        if self.preview_preference(c) != DraftPreviewPreference::Automatic
            && crate::preview_links(&parsed.text, &parsed.entities).is_empty()
        {
            self.store_preview(c, DraftPreviewPreference::Automatic);
        }
        if self.chat.is_secret() {
            self.persist(c);
        } else {
            self.send_cloud_draft(c, parsed);
        }
    }

    pub(super) fn clear(self, c: &mut TelegramClient) {
        let changed = self.store(c, "");
        self.store_reply(c, None);
        self.apply_effect(c, None);
        self.store_preview(c, DraftPreviewPreference::Automatic);
        if let Some(version) = c.draft_versions.get_mut(&self) {
            version.revision += 1;
            version.sync.pending = false;
        }
        if changed || self.stored_sync(c).is_some() {
            self.persist(c);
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
        target.apply_cloud(c, &update.draft);
    }

    fn apply_cloud(self, c: &mut TelegramClient, incoming: &enums::DraftMessage) {
        let date = draft_date(incoming);
        let (incoming_pref, reply) = match incoming {
            enums::DraftMessage::DraftMessage(draft) => (
                DraftPreviewPreference::from_draft(draft),
                draft_reply::incoming(self, c, draft),
            ),
            enums::DraftMessage::Empty(_) => (DraftPreviewPreference::Automatic, None),
        };
        let decoded = crate::updates::draft_text(Some(incoming));
        let text = decoded.as_deref().unwrap_or_default();
        // An existing local file may predate this session. A matching update
        // acknowledges it. An unrelated update cannot discard an offline edit.
        let cached = self.cached_text(c).is_some_and(|local| local != text);
        let effect = self.incoming_effect(incoming);
        let matching = self.text(c).unwrap_or_default() == text
            && self.reply(c) == reply.as_ref()
            && self.effect(c) == effect
            && self.preview_preference(c) == incoming_pref;
        let stored = self.stored_sync(c);
        let version = c.draft_versions.entry(self).or_insert_with(|| Version {
            sync: stored.unwrap_or(DraftSync {
                date: None,
                pending: cached,
            }),
            ..Version::default()
        });
        if date
            .zip(version.sync.date)
            .is_some_and(|(next, last)| next < last)
        {
            return;
        }
        if let Some(date) = date {
            version.sync.date = Some(date);
        }
        if matching || version.sync.pending {
            let confirmed = matching && version.sync.pending;
            if matching {
                version.sync.pending = false;
            }
            let sync = version.sync;
            let changed = if matching {
                self.conflict(c).is_some()
            } else {
                let alternative = DraftConflict {
                    target: self,
                    text: decoded.unwrap_or_default(),
                    reply,
                    effect,
                    preview: incoming_pref,
                    date,
                };
                if self.conflict(c).map(Arc::as_ref) == Some(&alternative) {
                    false
                } else {
                    self.state_mut(c).conflict = Some(Arc::new(alternative));
                    true
                }
            };
            if changed
                || (stored != Some(sync) && (stored.is_some() || self.cached_text(c).is_some()))
            {
                self.persist(c);
            }
            if confirmed || changed {
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            return;
        }
        // A cloud edit can change only a quote, formatting or an effect.
        version.revision += 1;
        self.store(c, text);
        self.store_reply(c, reply);
        self.store_preview(c, incoming_pref);
        self.apply_effect(c, effect);
        self.persist(c);
    }

    fn store(self, c: &mut TelegramClient, text: &str) -> bool {
        if self.text(c).unwrap_or_default() == text {
            return false;
        }
        let key = self.chat.stable_key();
        let draft = (!text.is_empty()).then(|| text.to_owned());
        match self.topic_id {
            Some(id) => {
                update(&mut c.topic_drafts.texts, (key, id), &draft);
                if let Some(topic) = c
                    .forum_topics
                    .get_mut(&key)
                    .and_then(|topics| topics.rows.iter_mut().find(|t| t.id == id))
                {
                    topic.draft = draft;
                }
                c.mark_dirty_slices(DirtySlices::MESSAGES);
            }
            None => {
                update(&mut c.drafts.texts, key, &draft);
                if let Some(dialog) = c.dialogs.get_mut(&key) {
                    dialog.draft = draft;
                }
                c.mark_dirty_slices(DirtySlices::DIALOGS);
            }
        }
        true
    }

    fn persist(self, c: &mut TelegramClient) {
        let key = self.chat.stable_key();
        let state = c.draft_versions.get(&self).map_or_default(|v| v.sync);
        let result = match self.topic_id {
            Some(id) => {
                c.topic_drafts.checkpoint((key, id), state);
                save_topic_drafts_for_session(&c.session, &c.topic_drafts)
            }
            None => {
                if !self.chat.is_secret() {
                    c.drafts.checkpoint(key, state);
                }
                save_drafts_for_session(&c.session, &c.drafts)
            }
        };
        report_write(c, result);
    }
}

pub(super) fn report_write(c: &mut TelegramClient, result: Result<(), crate::ClientError>) {
    if let Err(err) = result {
        log::warn!("failed to persist draft: {err}");
        c.status_banner = Some("Could not save this draft on this device.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
    }
}

fn draft_date(draft: &enums::DraftMessage) -> Option<i32> {
    match draft {
        enums::DraftMessage::DraftMessage(body) => Some(body.date),
        enums::DraftMessage::Empty(empty) => empty.date,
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
