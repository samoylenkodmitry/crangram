// Client RPC orchestration for inline rich documents (`messages.getRichMessage`),
// rich document Markdown sending & editing (`InputRichMessageMarkdown`), and
// editable message buttons (`replyInlineMarkup`) (`B07`).

use std::collections::{HashMap, VecDeque};

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, random_i64, sync};
use crate::{
    model::{ChatId, DirtySlices},
    rich_documents::{
        EditableMessageButton, RichDocumentComposer, RichDocumentDraft, RichDocumentReader,
        RichDocumentSummary, decode_editable_buttons, encode_editable_buttons,
    },
    rich_message::extract_rich_message_details,
    rich_text::{encode_entities_with_users, parse_markdown},
    updates::format_rpc_error,
};

const MAX_RICH_SUMMARIES: usize = 128;

#[derive(Clone, Debug, Default)]
pub(crate) struct RichDocumentsStore {
    summaries: HashMap<(i64, i64), RichDocumentSummary>,
    order: VecDeque<(i64, i64)>,
    pub(crate) open_reader: Option<RichDocumentReader>,
    pub(crate) composer: Option<RichDocumentComposer>,
    pub(crate) status_message: Option<String>,
    pub(crate) error: Option<String>,
}

impl RichDocumentsStore {
    fn put_summary(&mut self, chat_key: i64, summary: RichDocumentSummary) {
        let key = (chat_key, summary.message_id);
        if !self.summaries.contains_key(&key) {
            while self.order.len() >= MAX_RICH_SUMMARIES {
                if let Some(old) = self.order.pop_front() {
                    self.summaries.remove(&old);
                }
            }
            self.order.push_back(key);
        }
        self.summaries.insert(key, summary);
    }

    fn remove_summary(&mut self, chat_key: i64, message_id: i64) {
        let key = (chat_key, message_id);
        if self.summaries.remove(&key).is_some() {
            self.order.retain(|k| k != &key);
        }
    }

    pub(crate) fn snapshot_for(&self, active_chat: Option<ChatId>) -> crate::RichDocumentsState {
        let mut active_chat_summaries: Vec<RichDocumentSummary> =
            active_chat.map_or_default(|chat| {
                let key = chat.stable_key();
                self.summaries
                    .iter()
                    .filter(|((ck, _), _)| *ck == key)
                    .map(|(_, s)| s.clone())
                    .collect()
            });
        active_chat_summaries.sort_by_key(|s| s.message_id);
        crate::RichDocumentsState {
            active_chat_summaries,
            open_reader: self.open_reader.clone(),
            composer: self.composer.clone(),
            status_message: self.status_message.clone(),
            error: self.error.clone(),
        }
    }
}

pub(crate) fn ingest_message_rich_doc(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    rich: Option<&types::RichMessage>,
) {
    let key = chat.stable_key();
    let Some(rich) = rich else {
        c.rich_docs.remove_summary(key, message_id);
        return;
    };
    let extracted = extract_rich_message_details(rich);
    let summary = RichDocumentSummary {
        message_id,
        is_partial: rich.part,
        rtl: rich.rtl,
        block_count: extracted.block_count,
        photo_count: rich.photos.len(),
        document_count: rich.documents.len(),
        inline_buttons: extracted.inline_buttons,
    };
    c.rich_docs.put_summary(key, summary);
}

pub(super) fn open_reader(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    c.rich_docs.error = None;
    c.rich_docs.status_message = None;
    let existing = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
        .cloned();
    let summary = c
        .rich_docs
        .summaries
        .get(&(chat.stable_key(), message_id))
        .cloned();
    let editable = !chat.is_secret() && existing.as_ref().is_some_and(|m| m.outgoing);
    let (text, entities) = existing.as_ref().map_or_else(
        || (String::new(), Vec::new()),
        |m| (m.text.clone(), m.entities.clone()),
    );
    let is_partial = summary.as_ref().is_some_and(|s| s.is_partial);
    let should_fetch = !chat.is_secret() && i32::try_from(message_id).is_ok() && is_partial;
    c.rich_docs.open_reader = Some(RichDocumentReader {
        chat,
        message_id,
        editable,
        loading: should_fetch,
        is_partial,
        rtl: summary.as_ref().is_some_and(|s| s.rtl),
        text,
        entities,
        block_count: summary.as_ref().map_or(0, |s| s.block_count),
        photo_count: summary.as_ref().map_or(0, |s| s.photo_count),
        document_count: summary.as_ref().map_or(0, |s| s.document_count),
        inline_buttons: summary.map_or_else(Vec::new, |s| s.inline_buttons),
        error: None,
    });
    if should_fetch {
        if let (Some(peer), Ok(tl_id)) = (c.input_peer_for(chat), i32::try_from(message_id)) {
            let req = functions::messages::GetRichMessage { peer, id: tl_id };
            c.send_rpc_tracked(&req, PendingRpc::GetRichMessage { chat, message_id });
        } else if let Some(reader) = c.rich_docs.open_reader.as_mut() {
            reader.loading = false;
            reader.error = Some("Unable to resolve chat peer for inline document.".to_owned());
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn close_reader(c: &mut TelegramClient) {
    if c.rich_docs.open_reader.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn open_composer(c: &mut TelegramClient, chat: ChatId, edit_message_id: Option<i64>) {
    c.rich_docs.error = None;
    c.rich_docs.status_message = None;
    if chat.is_secret() {
        c.rich_docs.error =
            Some("Rich documents and inline buttons are not supported in secret chats.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let (initial_markdown, initial_rtl, initial_buttons) = if let Some(msg_id) = edit_message_id {
        let md = c
            .messages
            .get(&chat.stable_key())
            .and_then(|list| list.iter().find(|m| m.id == msg_id))
            .map_or_else(String::new, |m| {
                crate::format_mentions_as_markdown(&m.text, &m.entities)
            });
        let summary = c.rich_docs.summaries.get(&(chat.stable_key(), msg_id));
        let rtl = summary.is_some_and(|s| s.rtl);
        let mut buttons: Vec<EditableMessageButton> = c
            .bot_store
            .inline_keyboards
            .get(&(chat.stable_key(), msg_id))
            .map_or_else(Vec::new, decode_editable_buttons);
        if buttons.is_empty()
            && let Some(sum) = summary
        {
            buttons.clone_from(&sum.inline_buttons);
        }
        (md, rtl, buttons)
    } else {
        (String::new(), false, Vec::new())
    };
    c.rich_docs.composer = Some(RichDocumentComposer {
        chat,
        edit_message_id,
        initial_markdown,
        initial_rtl,
        initial_buttons,
        saving: false,
        error: None,
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn close_composer(c: &mut TelegramClient) {
    if c.rich_docs.composer.take().is_some() {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn send_rich_document(c: &mut TelegramClient, draft: RichDocumentDraft) {
    if draft.chat.is_secret() {
        set_composer_error(
            c,
            "Rich documents and inline buttons are not supported in secret chats.".to_owned(),
        );
        return;
    }
    let markdown = draft.markdown.trim().to_owned();
    if markdown.is_empty() {
        set_composer_error(c, "Enter Markdown content before sending.".to_owned());
        return;
    }
    let reply_markup = match encode_editable_buttons(&draft.buttons) {
        Ok(m) => m,
        Err(reason) => {
            set_composer_error(c, reason.to_owned());
            return;
        }
    };
    let Some(peer) = c.input_peer_for(draft.chat) else {
        set_composer_error(c, "Unable to resolve destination chat.".to_owned());
        return;
    };
    let parsed = parse_markdown(&markdown);
    let fallback_text = if parsed.text.trim().is_empty() {
        markdown.clone()
    } else {
        parsed.text.clone()
    };
    let tl_entities = encode_entities_with_users(&fallback_text, &parsed.entities, |uid| {
        c.input_user_for(uid)
    });
    let random_id = random_i64();
    let req = functions::messages::SendMessage {
        no_webpage: false,
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to: None,
        message: fallback_text,
        random_id,
        reply_markup,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: super::send_as::input_peer_for(c, draft.chat),
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
        rich_message: Some(enums::InputRichMessage::Markdown(
            types::InputRichMessageMarkdown {
                rtl: draft.rtl,
                noautolink: false,
                markdown,
                files: None,
            },
        )),
    };
    if let Some(comp) = c.rich_docs.composer.as_mut() {
        comp.saving = true;
        comp.error = None;
    }
    c.rich_docs.error = None;
    c.send_rpc_tracked(&req, PendingRpc::SendRichDocument);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn edit_rich_document(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    draft: RichDocumentDraft,
) {
    if chat.is_secret() {
        set_composer_error(
            c,
            "Rich documents and inline buttons are not supported in secret chats.".to_owned(),
        );
        return;
    }
    let markdown = draft.markdown.trim().to_owned();
    if markdown.is_empty() {
        set_composer_error(c, "Enter Markdown content before saving.".to_owned());
        return;
    }
    let reply_markup = match encode_editable_buttons(&draft.buttons) {
        Ok(m) => m,
        Err(reason) => {
            set_composer_error(c, reason.to_owned());
            return;
        }
    };
    let (Some(peer), Ok(tl_id)) = (c.input_peer_for(chat), i32::try_from(message_id)) else {
        set_composer_error(c, "Unable to resolve editable message.".to_owned());
        return;
    };
    let mut parsed = parse_markdown(&markdown);
    if let Some(original) = c
        .messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
    {
        parsed.preserve_dates(&original.text, &original.entities);
        parsed.preserve_custom_emoji(&original.text, &original.entities);
    }
    let fallback_text = if parsed.text.trim().is_empty() {
        markdown.clone()
    } else {
        parsed.text.clone()
    };
    let tl_entities = encode_entities_with_users(&fallback_text, &parsed.entities, |uid| {
        c.input_user_for(uid)
    });
    let req = functions::messages::EditMessage {
        no_webpage: false,
        invert_media: false,
        peer,
        id: tl_id,
        message: Some(fallback_text),
        media: None,
        reply_markup,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: Some(enums::InputRichMessage::Markdown(
            types::InputRichMessageMarkdown {
                rtl: draft.rtl,
                noautolink: false,
                markdown,
                files: None,
            },
        )),
    };
    if let Some(comp) = c.rich_docs.composer.as_mut() {
        comp.saving = true;
        comp.error = None;
    }
    c.rich_docs.error = None;
    c.send_rpc_tracked(&req, PendingRpc::EditRichDocument { chat, message_id });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_rich_message_loaded(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
) {
    let msgs = match enums::messages::Messages::from_bytes(body) {
        Ok(enums::messages::Messages::Messages(m)) => m.messages,
        Ok(enums::messages::Messages::Slice(m)) => m.messages,
        Ok(enums::messages::Messages::ChannelMessages(m)) => m.messages,
        Ok(enums::messages::Messages::NotModified(_)) => Vec::new(),
        Err(err) => {
            if let Some(reader) = c.rich_docs.open_reader.as_mut()
                && reader.chat == chat
                && reader.message_id == message_id
            {
                reader.loading = false;
                reader.error = Some(format!("Failed to decode rich document: {err}"));
            }
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    };
    let matched = msgs.into_iter().find_map(|msg| match msg {
        enums::Message::Message(m) if i64::from(m.id) == message_id => Some(m),
        _ => None,
    });
    if let Some(m) = matched {
        if let Some(rich) = m.rich_message.as_ref() {
            let extracted = extract_rich_message_details(rich);
            let text = if extracted.text.is_empty() {
                m.message.clone()
            } else {
                extracted.text
            };
            let entities = if extracted.entities.is_empty() {
                crate::updates::parse_entities(&text, m.entities.as_deref().unwrap_or(&[]))
            } else {
                extracted.entities
            };
            if let Some(list) = c.messages.get_mut(&chat.stable_key())
                && let Some(existing) = list.iter_mut().find(|item| item.id == message_id)
            {
                existing.text.clone_from(&text);
                existing.entities.clone_from(&entities);
            }
            let summary = RichDocumentSummary {
                message_id,
                is_partial: rich.part,
                rtl: rich.rtl,
                block_count: extracted.block_count,
                photo_count: rich.photos.len(),
                document_count: rich.documents.len(),
                inline_buttons: extracted.inline_buttons.clone(),
            };
            c.rich_docs.put_summary(chat.stable_key(), summary);
            if let Some(reader) = c.rich_docs.open_reader.as_mut()
                && reader.chat == chat
                && reader.message_id == message_id
            {
                reader.loading = false;
                reader.is_partial = rich.part;
                reader.rtl = rich.rtl;
                reader.text = text;
                reader.entities = entities;
                reader.block_count = extracted.block_count;
                reader.photo_count = rich.photos.len();
                reader.document_count = rich.documents.len();
                reader.inline_buttons = extracted.inline_buttons;
                reader.error = None;
            }
        }
        super::bot_interactions::ingest_message_markup(
            c,
            chat,
            message_id,
            m.reply_markup.as_ref(),
        );
    } else if let Some(reader) = c.rich_docs.open_reader.as_mut()
        && reader.chat == chat
        && reader.message_id == message_id
    {
        reader.loading = false;
        reader.is_partial = false;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_send_result(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    sync::handle_updates_bytes(c, body, now_ms);
    c.rich_docs.composer = None;
    c.rich_docs.error = None;
    c.rich_docs.status_message = Some("Rich document sent.".to_owned());
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_edit_result(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    c.rich_docs.composer = None;
    c.rich_docs.error = None;
    c.rich_docs.status_message = Some("Rich document updated.".to_owned());
    if let Some(reader) = c.rich_docs.open_reader.as_mut()
        && reader.chat == chat
        && reader.message_id == message_id
        && let Some(updated) = c
            .messages
            .get(&chat.stable_key())
            .and_then(|list| list.iter().find(|m| m.id == message_id))
    {
        reader.text.clone_from(&updated.text);
        reader.entities.clone_from(&updated.entities);
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, pending: &PendingRpc, error: &RpcErrorInfo) {
    let msg = format_rpc_error(error);
    match pending {
        PendingRpc::GetRichMessage { chat, message_id } => {
            if let Some(reader) = c.rich_docs.open_reader.as_mut()
                && reader.chat == *chat
                && reader.message_id == *message_id
            {
                reader.loading = false;
                reader.error = Some(msg);
            }
        }
        PendingRpc::SendRichDocument | PendingRpc::EditRichDocument { .. } => {
            set_composer_error(c, msg);
            return;
        }
        _ => {}
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let mut changed = false;
    if let Some(reader) = c.rich_docs.open_reader.as_mut()
        && reader.loading
    {
        reader.loading = false;
        changed = true;
    }
    if let Some(comp) = c.rich_docs.composer.as_mut()
        && comp.saving
    {
        comp.saving = false;
        changed = true;
    }
    if changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.rich_docs = RichDocumentsStore::default();
}

fn set_composer_error(c: &mut TelegramClient, msg: String) {
    if let Some(comp) = c.rich_docs.composer.as_mut() {
        comp.saving = false;
        comp.error = Some(msg.clone());
    }
    c.rich_docs.error = Some(msg);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
