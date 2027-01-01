// Client RPC orchestration for group welcome messages, temporary ephemeral posts,
// live ephemeral updates, and interactive ephemeral callback buttons (`G12`).

use std::collections::HashMap;

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{PendingRpc, TelegramClient, random_i64, sync};
use crate::{
    group_ephemeral::{
        EphemeralButton, EphemeralButtonAction, EphemeralCallbackFeedback, EphemeralMessageRole,
        EphemeralPostDraft, EphemeralPostItem, GroupEphemeralState, MAX_EPHEMERAL_BUTTONS,
    },
    model::{ChatId, DirtySlices},
    rich_text::{encode_entities_with_users, parse_markdown},
    updates::{format_rpc_error, peer_to_chat_id},
};

const MAX_POSTS_PER_CHAT: usize = 32;
const DEFAULT_EPHEMERAL_TTL_SECS: i64 = 120;

#[derive(Clone, Debug, Default)]
pub(crate) struct GroupEphemeralStore {
    pub(crate) open_chat: Option<ChatId>,
    pub(crate) open_chat_title: String,
    pub(crate) can_manage_welcome: bool,
    pub(crate) loading_welcome: bool,
    pub(crate) saving: bool,
    pub(crate) callback_in_flight: Option<i32>,
    pub(crate) callback_feedback: Option<EphemeralCallbackFeedback>,
    pub(crate) status_message: Option<String>,
    pub(crate) error: Option<String>,
    welcome_hashes: HashMap<i64, i64>,
    welcome_by_chat: HashMap<i64, Vec<EphemeralPostItem>>,
    temporary_by_chat: HashMap<i64, Vec<EphemeralPostItem>>,
}

impl GroupEphemeralStore {
    pub(crate) fn snapshot_for(
        &self,
        active_chat: Option<ChatId>,
        self_user_id: Option<i64>,
        now_secs: i64,
    ) -> GroupEphemeralState {
        let welcome_messages = self
            .open_chat
            .and_then(|c| self.welcome_by_chat.get(&c.stable_key()))
            .cloned()
            .unwrap_or_default();
        let posts_chat = self.open_chat.or(active_chat);
        let temporary_posts = posts_chat
            .and_then(|c| self.temporary_by_chat.get(&c.stable_key()))
            .map_or_default(|list| {
                list.iter()
                    .filter(|item| {
                        item.is_visible_to(self_user_id) && !item.is_expired_at(now_secs)
                    })
                    .cloned()
                    .collect()
            });
        GroupEphemeralState {
            open_chat: self.open_chat,
            open_chat_title: self.open_chat_title.clone(),
            can_manage_welcome: self.can_manage_welcome,
            loading_welcome: self.loading_welcome,
            welcome_messages,
            temporary_posts,
            saving: self.saving,
            callback_in_flight: self.callback_in_flight,
            callback_feedback: self.callback_feedback.clone(),
            status_message: self.status_message.clone(),
            error: self.error.clone(),
        }
    }

    fn upsert_item(&mut self, item: EphemeralPostItem) {
        let key = item.chat.stable_key();
        let map = match item.role {
            EphemeralMessageRole::WelcomeTemplate => &mut self.welcome_by_chat,
            EphemeralMessageRole::TemporaryPost => &mut self.temporary_by_chat,
        };
        let list = map.entry(key).or_default();
        if let Some(existing) = list.iter_mut().find(|m| m.id == item.id) {
            *existing = item;
        } else {
            list.push(item);
            if list.len() > MAX_POSTS_PER_CHAT {
                let excess = list.len() - MAX_POSTS_PER_CHAT;
                list.drain(0..excess);
            }
        }
        list.sort_by_key(|m| m.id);
    }

    fn delete_ids(&mut self, chat: ChatId, ids: &[i32]) {
        let key = chat.stable_key();
        if let Some(list) = self.welcome_by_chat.get_mut(&key) {
            list.retain(|m| !ids.contains(&m.id));
        }
        if let Some(list) = self.temporary_by_chat.get_mut(&key) {
            list.retain(|m| !ids.contains(&m.id));
        }
    }

    pub(super) fn next_expiry(&self) -> Option<u64> {
        self.temporary_by_chat
            .values()
            .flatten()
            .filter_map(|item| item.expires_at_secs)
            .min()
            .map(|at| at.max(0) as u64)
    }

    pub(crate) fn prune_expired(&mut self, now_secs: i64) -> bool {
        let mut removed = false;
        for list in self.temporary_by_chat.values_mut() {
            let before = list.len();
            list.retain(|item| !item.is_expired_at(now_secs));
            if list.len() != before {
                removed = true;
            }
        }
        removed
    }
}

pub(super) fn open_panel(c: &mut TelegramClient, chat: ChatId) {
    c.group_ephemeral.error = None;
    c.group_ephemeral.status_message = None;
    c.group_ephemeral.callback_feedback = None;
    if !matches!(chat, ChatId::Group(_) | ChatId::Channel(_)) {
        c.group_ephemeral.error = Some(
            "Welcome and ephemeral posts are only supported in groups and channels.".to_owned(),
        );
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let (ChatId::Group(chat_id_raw) | ChatId::Channel(chat_id_raw)) = chat else {
        return;
    };
    let rec = c.chats.get(&chat_id_raw);
    c.group_ephemeral.open_chat = Some(chat);
    c.group_ephemeral.open_chat_title =
        rec.map_or_else(|| format!("Group {chat_id_raw}"), |r| r.title.clone());
    c.group_ephemeral.can_manage_welcome =
        rec.is_some_and(|r| r.can_manage_welcome || r.is_creator);
    c.group_ephemeral.loading_welcome = true;

    let Some(peer) = c.input_peer_for(chat) else {
        c.group_ephemeral.loading_welcome = false;
        c.group_ephemeral.error = Some("Unable to resolve group peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let hash = c
        .group_ephemeral
        .welcome_hashes
        .get(&chat.stable_key())
        .copied()
        .unwrap_or(0);
    let req = functions::ephemeral::GetWelcomeMessages { peer, hash };
    c.send_rpc_tracked(&req, PendingRpc::GetWelcomeMessages { chat });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn close_panel(c: &mut TelegramClient) {
    if c.group_ephemeral.open_chat.take().is_some() {
        c.group_ephemeral.loading_welcome = false;
        c.group_ephemeral.error = None;
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(super) fn send_post(c: &mut TelegramClient, draft: EphemeralPostDraft) {
    if !matches!(draft.chat, ChatId::Group(_) | ChatId::Channel(_)) {
        c.group_ephemeral.error =
            Some("Welcome and ephemeral posts require a group or channel.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let trimmed = draft.text.trim();
    if trimmed.is_empty() {
        c.group_ephemeral.error = Some("Enter message text before sending.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let reply_markup = match encode_buttons(&draft.buttons) {
        Ok(m) => m,
        Err(reason) => {
            c.group_ephemeral.error = Some(reason.to_owned());
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    };
    let Some(peer) = c.input_peer_for(draft.chat) else {
        c.group_ephemeral.error = Some("Unable to resolve destination group.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let receiver_id = resolve_receiver(c, draft.receiver_user_id);
    let parsed = parse_markdown(trimmed);
    let tl_entities =
        encode_entities_with_users(&parsed.text, &parsed.entities, |uid| c.input_user_for(uid));
    let req = functions::ephemeral::SendMessage {
        invert_media: false,
        welcome: draft.role == EphemeralMessageRole::WelcomeTemplate,
        anchor: false,
        noforwards: false,
        peer: Some(peer),
        receiver_id,
        query_id: None,
        message: parsed.text,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        media: None,
        reply_markup,
        rich_message: None,
        random_id: random_i64(),
        reply_to: None,
    };
    c.group_ephemeral.saving = true;
    c.group_ephemeral.error = None;
    c.group_ephemeral.status_message = None;
    c.send_rpc_tracked(&req, PendingRpc::SendEphemeralMessage { role: draft.role });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn edit_post(c: &mut TelegramClient, msg_id: i32, draft: EphemeralPostDraft) {
    let trimmed = draft.text.trim();
    if trimmed.is_empty() {
        c.group_ephemeral.error = Some("Enter updated text before saving.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    let reply_markup = match encode_buttons(&draft.buttons) {
        Ok(m) => m,
        Err(reason) => {
            c.group_ephemeral.error = Some(reason.to_owned());
            c.mark_dirty_slices(DirtySlices::MESSAGES);
            return;
        }
    };
    let Some(peer) = c.input_peer_for(draft.chat) else {
        c.group_ephemeral.error = Some("Unable to resolve destination group.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let receiver_id = resolve_receiver(c, draft.receiver_user_id);
    let parsed = parse_markdown(trimmed);
    let tl_entities =
        encode_entities_with_users(&parsed.text, &parsed.entities, |uid| c.input_user_for(uid));
    let req = functions::ephemeral::EditMessage {
        invert_media: false,
        welcome: draft.role == EphemeralMessageRole::WelcomeTemplate,
        peer: Some(peer),
        receiver_id,
        id: msg_id,
        message: Some(parsed.text),
        media: None,
        entities: (!tl_entities.is_empty()).then_some(tl_entities),
        reply_markup,
        rich_message: None,
    };
    c.group_ephemeral.saving = true;
    c.group_ephemeral.error = None;
    c.group_ephemeral.status_message = None;
    c.send_rpc_tracked(&req, PendingRpc::EditEphemeralMessage { role: draft.role });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn delete_welcome_message(c: &mut TelegramClient, chat: ChatId, msg_id: i32) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.group_ephemeral.error = Some("Unable to resolve group peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.group_ephemeral.saving = true;
    c.group_ephemeral.error = None;
    let req = functions::ephemeral::DeleteWelcomeMessage { peer, id: msg_id };
    c.send_rpc_tracked(&req, PendingRpc::DeleteWelcomeMessage { chat, msg_id });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn delete_all_welcome_messages(c: &mut TelegramClient, chat: ChatId) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.group_ephemeral.error = Some("Unable to resolve group peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.group_ephemeral.saving = true;
    c.group_ephemeral.error = None;
    let req = functions::ephemeral::DeleteAllWelcomeMessages { peer };
    c.send_rpc_tracked(&req, PendingRpc::DeleteAllWelcomeMessages { chat });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn delete_temporary_post(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    receiver_user_id: Option<i64>,
) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.group_ephemeral.error = Some("Unable to resolve group peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.group_ephemeral.saving = true;
    c.group_ephemeral.error = None;
    let req = functions::ephemeral::DeleteMessage {
        peer: Some(peer),
        receiver_id: resolve_receiver(c, receiver_user_id),
        id: msg_id,
    };
    c.send_rpc_tracked(&req, PendingRpc::DeleteEphemeralMessage { chat, msg_id });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn invoke_callback(c: &mut TelegramClient, chat: ChatId, msg_id: i32, data: Vec<u8>) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.group_ephemeral.error = Some("Unable to resolve group peer.".to_owned());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    c.group_ephemeral.callback_in_flight = Some(msg_id);
    c.group_ephemeral.error = None;
    let req = functions::ephemeral::GetCallbackAnswer {
        peer,
        id: msg_id,
        data: (!data.is_empty()).then_some(data),
    };
    c.send_rpc_tracked(&req, PendingRpc::EphemeralCallbackAnswer { msg_id });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_welcome_loaded(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    c.group_ephemeral.loading_welcome = false;
    match enums::ephemeral::WelcomeMessages::from_bytes(body) {
        Ok(enums::ephemeral::WelcomeMessages::WelcomeMessages(w)) => {
            c.group_ephemeral
                .welcome_hashes
                .insert(chat.stable_key(), w.hash);
            let items: Vec<EphemeralPostItem> = w
                .messages
                .iter()
                .map(|m| decode_ephemeral_message(m, chat))
                .collect();
            c.group_ephemeral
                .welcome_by_chat
                .insert(chat.stable_key(), items);
            c.group_ephemeral.error = None;
        }
        Ok(enums::ephemeral::WelcomeMessages::NotModified(_)) => {
            c.group_ephemeral.error = None;
        }
        Err(err) => {
            c.group_ephemeral.error =
                Some(format!("Failed to decode group welcome messages: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EphemeralWriteKind {
    Created,
    Updated,
}

pub(super) fn on_send_or_edit_result(
    c: &mut TelegramClient,
    role: EphemeralMessageRole,
    write_kind: EphemeralWriteKind,
    body: &[u8],
    now_ms: u64,
) {
    sync::handle_updates_bytes(c, body, now_ms);
    c.group_ephemeral.saving = false;
    c.group_ephemeral.error = None;
    c.group_ephemeral.status_message = Some(match (role, write_kind) {
        (EphemeralMessageRole::WelcomeTemplate, EphemeralWriteKind::Created) => {
            "Welcome message created.".to_owned()
        }
        (EphemeralMessageRole::WelcomeTemplate, EphemeralWriteKind::Updated) => {
            "Welcome message updated.".to_owned()
        }
        (EphemeralMessageRole::TemporaryPost, EphemeralWriteKind::Created) => {
            "Temporary group post sent.".to_owned()
        }
        (EphemeralMessageRole::TemporaryPost, EphemeralWriteKind::Updated) => {
            "Temporary group post updated.".to_owned()
        }
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_delete_single_result(
    c: &mut TelegramClient,
    chat: ChatId,
    msg_id: i32,
    body: &[u8],
) {
    c.group_ephemeral.saving = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        c.group_ephemeral.delete_ids(chat, &[msg_id]);
        c.group_ephemeral.error = None;
        c.group_ephemeral.status_message = Some("Message removed.".to_owned());
    } else {
        c.group_ephemeral.error = Some("Telegram did not confirm message deletion.".to_owned());
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_delete_all_welcome_result(c: &mut TelegramClient, chat: ChatId, body: &[u8]) {
    c.group_ephemeral.saving = false;
    if matches!(bool::from_bytes(body), Ok(true)) {
        c.group_ephemeral.welcome_by_chat.remove(&chat.stable_key());
        c.group_ephemeral.welcome_hashes.remove(&chat.stable_key());
        c.group_ephemeral.error = None;
        c.group_ephemeral.status_message = Some("All welcome messages cleared.".to_owned());
    } else {
        c.group_ephemeral.error =
            Some("Telegram did not confirm clearing welcome messages.".to_owned());
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_callback_answer(c: &mut TelegramClient, msg_id: i32, body: &[u8]) {
    if c.group_ephemeral.callback_in_flight == Some(msg_id) {
        c.group_ephemeral.callback_in_flight = None;
    }
    match types::messages::BotCallbackAnswer::from_bytes(body) {
        Ok(ans) => {
            c.group_ephemeral.callback_feedback = Some(EphemeralCallbackFeedback {
                message_id: msg_id,
                message: ans.message.filter(|s| !s.trim().is_empty()),
                alert: ans.alert,
                url: ans.url.filter(|s| !s.trim().is_empty()),
            });
            c.group_ephemeral.error = None;
        }
        Err(err) => {
            c.group_ephemeral.error = Some(format!("Failed to decode callback answer: {err}"));
        }
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_new_or_edit_update(c: &mut TelegramClient, msg: &types::EphemeralMessage) {
    let chat = msg
        .peer_id
        .as_ref()
        .map_or_else(|| peer_to_chat_id(&msg.from_id), peer_to_chat_id);
    let item = decode_ephemeral_message(msg, chat);
    c.group_ephemeral.upsert_item(item);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_delete_update(c: &mut TelegramClient, u: &types::UpdateDeleteEphemeralMessages) {
    let chat = peer_to_chat_id(&u.peer);
    c.group_ephemeral.delete_ids(chat, &u.ids);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(super) fn on_rpc_error(c: &mut TelegramClient, pending: &PendingRpc, error: &RpcErrorInfo) {
    match pending {
        PendingRpc::GetWelcomeMessages { .. } => c.group_ephemeral.loading_welcome = false,
        PendingRpc::SendEphemeralMessage { .. }
        | PendingRpc::EditEphemeralMessage { .. }
        | PendingRpc::DeleteWelcomeMessage { .. }
        | PendingRpc::DeleteAllWelcomeMessages { .. }
        | PendingRpc::DeleteEphemeralMessage { .. } => c.group_ephemeral.saving = false,
        PendingRpc::EphemeralCallbackAnswer { msg_id }
            if c.group_ephemeral.callback_in_flight == Some(*msg_id) =>
        {
            c.group_ephemeral.callback_in_flight = None;
        }
        _ => {}
    }
    c.group_ephemeral.error = Some(format_rpc_error(error));
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    let changed = c.group_ephemeral.loading_welcome
        || c.group_ephemeral.saving
        || c.group_ephemeral.callback_in_flight.is_some();
    c.group_ephemeral.loading_welcome = false;
    c.group_ephemeral.saving = false;
    c.group_ephemeral.callback_in_flight = None;
    if changed {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.group_ephemeral = GroupEphemeralStore::default();
}

fn resolve_receiver(c: &TelegramClient, receiver_user_id: Option<i64>) -> enums::InputUser {
    match receiver_user_id {
        Some(uid) if Some(uid) != c.session.user_id => c
            .input_user_for(uid)
            .unwrap_or(enums::InputUser::Self_(types::InputUserSelf)),
        _ => enums::InputUser::Self_(types::InputUserSelf),
    }
}

fn decode_ephemeral_message(
    msg: &types::EphemeralMessage,
    fallback_chat: ChatId,
) -> EphemeralPostItem {
    let chat = msg.peer_id.as_ref().map_or(fallback_chat, peer_to_chat_id);
    let from = peer_to_chat_id(&msg.from_id);
    let text = if msg.message.trim().is_empty()
        && let Some(rich) = msg.rich_message.as_ref()
    {
        crate::rich_message::extract_rich_message_text(rich).0
    } else {
        msg.message.clone()
    };
    let buttons = decode_buttons(msg.reply_markup.as_ref());
    let role = if msg.welcome_template {
        EphemeralMessageRole::WelcomeTemplate
    } else {
        EphemeralMessageRole::TemporaryPost
    };
    let now_secs = cranpose_services::unix_time_secs() as i64;
    let expires_at_secs = (role == EphemeralMessageRole::TemporaryPost).then(|| {
        i64::from(msg.date)
            .max(now_secs)
            .saturating_add(DEFAULT_EPHEMERAL_TTL_SECS)
    });
    EphemeralPostItem {
        id: msg.id,
        chat,
        from,
        receiver_id: msg.receiver_id,
        outgoing: msg.out,
        role,
        date: msg.date,
        text,
        noforwards: msg.noforwards,
        anchor_msg_id: msg.anchor_msg_id,
        buttons,
        expires_at_secs,
    }
}

fn decode_buttons(markup: Option<&enums::ReplyMarkup>) -> Vec<EphemeralButton> {
    let Some(enums::ReplyMarkup::ReplyInlineMarkup(inline)) = markup else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for row in &inline.rows {
        for btn in &row.buttons {
            let action = match &btn.r#type {
                enums::InlineButtonType::Url(u) => EphemeralButtonAction::Url(u.url.clone()),
                enums::InlineButtonType::Copy(c) => {
                    EphemeralButtonAction::CopyText(c.copy_text.clone())
                }
                enums::InlineButtonType::Callback(cb) => {
                    EphemeralButtonAction::Callback(cb.data.clone())
                }
                _ => continue,
            };
            out.push(EphemeralButton {
                label: btn.text.clone(),
                action,
            });
        }
    }
    out
}

fn encode_buttons(buttons: &[EphemeralButton]) -> Result<Option<enums::ReplyMarkup>, &'static str> {
    if buttons.is_empty() {
        return Ok(None);
    }
    if buttons.len() > MAX_EPHEMERAL_BUTTONS {
        return Err("At most 8 interactive buttons can be attached to an ephemeral message.");
    }
    let mut rows = Vec::with_capacity(buttons.len());
    for btn in buttons {
        let label = btn.label.trim();
        if label.is_empty() {
            return Err("Every interactive button needs a label.");
        }
        let r#type = match &btn.action {
            EphemeralButtonAction::Url(raw) => {
                let url = raw.trim();
                if !(url.starts_with("https://")
                    || url.starts_with("http://")
                    || url.starts_with("tg://"))
                {
                    return Err("Button URLs must start with https://, http://, or tg://.");
                }
                enums::InlineButtonType::Url(types::InlineButtonTypeUrl {
                    url: url.to_owned(),
                })
            }
            EphemeralButtonAction::CopyText(raw) => {
                let text = raw.trim();
                if text.is_empty() {
                    return Err("Copy buttons need non-empty text.");
                }
                enums::InlineButtonType::Copy(types::InlineButtonTypeCopy {
                    copy_text: text.to_owned(),
                })
            }
            EphemeralButtonAction::Callback(data) => {
                if data.is_empty() || data.len() > 64 {
                    return Err("Callback payloads must be 1 to 64 bytes.");
                }
                enums::InlineButtonType::Callback(types::InlineButtonTypeCallback {
                    requires_password: false,
                    data: data.clone(),
                })
            }
        };
        rows.push(types::KeyboardInlineButtonRow {
            buttons: vec![types::KeyboardInlineButton {
                style: None,
                text: label.to_owned(),
                r#type,
            }],
        });
    }
    Ok(Some(enums::ReplyMarkup::ReplyInlineMarkup(
        types::ReplyInlineMarkup {
            force_reply: false,
            rows,
        },
    )))
}
