//! Client orchestration for collaborative checklists (`inputMediaTodo`,
//! `messages.toggleTodoCompleted`, `messages.appendTodoList`, `messages.editMessage`, `B06`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient, discussion, format_rpc_error, random_i64, sync, tracked_rpc,
};
use crate::{
    ChatId, ChecklistDraft, ChecklistEditDraft, DirtySlices, MessageAttachment, SendDeliveryMode,
    checklist_assignment_notice, format_checklist_task_with_assignee,
    parse_checklist_task_assignee, validate_append_items,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChecklistToggleAction {
    Complete,
    Incomplete,
}

pub(crate) fn handle_create_checklist(c: &mut TelegramClient, draft: ChecklistDraft) {
    if draft.chat.is_secret() {
        set_banner(c, "Checklists are only supported in cloud chats");
        return;
    }
    let (title, items) = match draft.validate() {
        Ok(valid) => valid,
        Err(err) => {
            set_banner(c, err.message());
            return;
        }
    };
    if let ChatId::Channel(cid) = draft.chat
        && c.chats.get(&cid).is_some_and(|ch| !ch.can_post)
    {
        set_banner(c, "You do not have permission to post in this channel");
        return;
    }
    if !c.link.is_ready() {
        set_banner(c, "Reconnect to send a checklist");
        return;
    }
    let Some(peer) = c.input_peer_for(draft.chat) else {
        set_banner(c, "Chat peer is unavailable");
        return;
    };

    let tl_items = items
        .into_iter()
        .enumerate()
        .map(|(idx, text)| types::TodoItem {
            id: (idx as i32) + 1,
            title: plain_text_with_entities(text),
        })
        .collect();
    let todo = types::TodoList {
        others_can_append: draft.others_can_append,
        others_can_complete: draft.others_can_complete,
        title: plain_text_with_entities(title),
        list: tl_items,
    };
    let reply_to = super::DraftTarget::active(c, draft.chat).reply_header(draft.reply_to_id);
    let req = functions::messages::SendMedia {
        silent: false,
        background: false,
        clear_draft: false,
        noforwards: false,
        update_stickersets_order: false,
        invert_media: false,
        allow_paid_floodskip: false,
        peer,
        reply_to,
        media: enums::InputMedia::Todo(types::InputMediaTodo { todo }),
        message: String::new(),
        random_id: random_i64(),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        allow_paid_stars: None,
        suggested_post: None,
    };

    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ChecklistMutation {
            chat: draft.chat,
            message_id: 0,
            action: "Create checklist",
        },
    ) {
        set_banner(c, &reason);
    }
}

pub(crate) fn handle_toggle_item(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    item_id: i32,
    action: ChecklistToggleAction,
) {
    if chat.is_secret() {
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(msg) = find_checklist_message(c, chat, message_id) else {
        set_banner(c, "Checklist message is unavailable");
        return;
    };
    let Some(MessageAttachment::Checklist {
        items,
        others_can_complete,
        ..
    }) = msg.attachment.as_ref()
    else {
        return;
    };
    if !msg.outgoing && !*others_can_complete {
        set_banner(c, "Only the checklist creator can mark tasks complete");
        return;
    }
    if !items.iter().any(|it| it.id == item_id) {
        set_banner(c, "Checklist task no longer exists");
        return;
    }
    if has_pending_mutation(&c.pending_rpcs, chat, message_id) {
        set_banner(c, "Wait for the previous checklist update to finish");
        return;
    }
    if !c.link.is_ready() {
        set_banner(c, "Reconnect to update checklist tasks");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_banner(c, "Chat peer is unavailable");
        return;
    };

    let (completed, incompleted) = match action {
        ChecklistToggleAction::Complete => (vec![item_id], Vec::new()),
        ChecklistToggleAction::Incomplete => (Vec::new(), vec![item_id]),
    };
    let req = functions::messages::ToggleTodoCompleted {
        peer,
        msg_id,
        completed,
        incompleted,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ChecklistMutation {
            chat,
            message_id,
            action: "Update checklist item",
        },
    ) {
        set_banner(c, &reason);
    }
}

pub(crate) fn handle_append_items(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    raw_items: Vec<String>,
) {
    if chat.is_secret() {
        return;
    }
    let Ok(msg_id) = i32::try_from(message_id) else {
        return;
    };
    let Some(msg) = find_checklist_message(c, chat, message_id) else {
        set_banner(c, "Checklist message is unavailable");
        return;
    };
    let Some(MessageAttachment::Checklist {
        items,
        others_can_append,
        ..
    }) = msg.attachment.as_ref()
    else {
        return;
    };
    if !msg.outgoing && !*others_can_append {
        set_banner(c, "Only the checklist creator can add tasks");
        return;
    }
    let normalized = match validate_append_items(items.len(), &raw_items) {
        Ok(valid) => valid,
        Err(err) => {
            set_banner(c, err.message());
            return;
        }
    };
    let mut high_water = items.iter().map(|it| it.id).max().unwrap_or(0).max(0);
    if has_pending_mutation(&c.pending_rpcs, chat, message_id) {
        set_banner(c, "Wait for the previous checklist update to finish");
        return;
    }
    if !c.link.is_ready() {
        set_banner(c, "Reconnect to add checklist tasks");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_banner(c, "Chat peer is unavailable");
        return;
    };

    let mut list = Vec::with_capacity(normalized.len());
    for text in normalized {
        let Some(fresh) = high_water.checked_add(1) else {
            set_banner(c, crate::ChecklistValidationError::IdOverflow.message());
            return;
        };
        high_water = fresh;
        list.push(types::TodoItem {
            id: fresh,
            title: plain_text_with_entities(text),
        });
    }
    let req = functions::messages::AppendTodoList { peer, msg_id, list };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ChecklistMutation {
            chat,
            message_id,
            action: "Add checklist tasks",
        },
    ) {
        set_banner(c, &reason);
    }
}

pub(crate) fn handle_edit_checklist(c: &mut TelegramClient, draft: ChecklistEditDraft) {
    if draft.chat.is_secret() {
        return;
    }
    let Ok(msg_id) = i32::try_from(draft.message_id) else {
        return;
    };
    let Some(msg) = find_checklist_message(c, draft.chat, draft.message_id) else {
        set_banner(c, "Checklist message is unavailable");
        return;
    };
    let Some(MessageAttachment::Checklist {
        items: current_items,
        ..
    }) = msg.attachment.as_ref()
    else {
        return;
    };
    if !msg.outgoing {
        set_banner(c, "Only the checklist creator can edit this checklist");
        return;
    }
    let (title, items) = match draft.validate_against(current_items) {
        Ok(valid) => valid,
        Err(err) => {
            set_banner(c, err.message());
            return;
        }
    };
    if has_pending_mutation(&c.pending_rpcs, draft.chat, draft.message_id) {
        set_banner(c, "Wait for the previous checklist update to finish");
        return;
    }
    if !c.link.is_ready() {
        set_banner(c, "Reconnect to edit this checklist");
        return;
    }
    let Some(peer) = c.input_peer_for(draft.chat) else {
        set_banner(c, "Chat peer is unavailable");
        return;
    };

    let tl_items = items
        .into_iter()
        .map(|(id, text)| types::TodoItem {
            id,
            title: plain_text_with_entities(text),
        })
        .collect();
    let todo = types::TodoList {
        others_can_append: draft.others_can_append,
        others_can_complete: draft.others_can_complete,
        title: plain_text_with_entities(title),
        list: tl_items,
    };
    let req = functions::messages::EditMessage {
        no_webpage: false,
        invert_media: false,
        peer,
        id: msg_id,
        message: None,
        media: Some(enums::InputMedia::Todo(types::InputMediaTodo { todo })),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: None,
    };
    if let Err(reason) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ChecklistMutation {
            chat: draft.chat,
            message_id: draft.message_id,
            action: "Edit checklist",
        },
    ) {
        set_banner(c, &reason);
    }
}

pub(crate) fn handle_assign_item(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    item_id: i32,
    assignee_name: Option<String>,
) {
    if chat.is_secret() {
        return;
    }
    let Some(msg) = find_checklist_message(c, chat, message_id) else {
        set_banner(c, "Checklist message is unavailable");
        return;
    };
    let Some(MessageAttachment::Checklist {
        title,
        items,
        others_can_append,
        others_can_complete,
    }) = msg.attachment.as_ref()
    else {
        return;
    };
    let Some(target) = items.iter().find(|it| it.id == item_id) else {
        set_banner(c, "Checklist task no longer exists");
        return;
    };
    let (base_title, prev_assignee) = parse_checklist_task_assignee(&target.title);
    let normalized_next = assignee_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let notice = checklist_assignment_notice(base_title, prev_assignee, normalized_next);
    let base_items: Vec<(i32, String)> = items.iter().map(|it| (it.id, it.title.clone())).collect();
    let updated_items: Vec<(i32, String)> = items
        .iter()
        .map(|it| {
            if it.id == item_id {
                (
                    it.id,
                    format_checklist_task_with_assignee(&it.title, normalized_next),
                )
            } else {
                (it.id, it.title.clone())
            }
        })
        .collect();
    let draft = ChecklistEditDraft {
        chat,
        message_id,
        title: title.clone(),
        items: updated_items,
        base_items,
        others_can_append: *others_can_append,
        others_can_complete: *others_can_complete,
    };
    handle_edit_checklist(c, draft);
    if has_pending_mutation(&c.pending_rpcs, chat, message_id) {
        set_banner(c, &notice);
    }
}

pub(crate) fn handle_send_item_reply(
    c: &mut TelegramClient,
    chat: ChatId,
    reply_to_msg_id: i64,
    todo_item_id: i32,
    text: String,
    delivery: SendDeliveryMode,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() || chat.is_secret() {
        return;
    }
    let Ok(msg_id) = i32::try_from(reply_to_msg_id) else {
        return;
    };
    if todo_item_id <= 0 {
        return;
    }
    let task_label = find_checklist_message(c, chat, reply_to_msg_id)
        .and_then(|msg| match msg.attachment.as_ref() {
            Some(MessageAttachment::Checklist { items, .. }) => items
                .iter()
                .find(|it| it.id == todo_item_id)
                .map(|it| it.title.clone()),
            _ => None,
        })
        .unwrap_or_else(|| format!("Checklist task #{todo_item_id}"));
    if !c.link.is_ready() {
        set_banner(c, "Reconnect to reply to a checklist task");
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_banner(c, "Chat peer is unavailable");
        return;
    };
    let parsed = crate::rich_text::parse_markdown(trimmed);
    let tl_entities =
        crate::rich_text::encode_entities_with_users(&parsed.text, &parsed.entities, |uid| {
            c.input_user_for(uid)
        });
    let top_msg_id = c.topic_id().filter(|_| c.active_chat == Some(chat));
    let reply_to = Some(enums::InputReplyTo::Message(Box::new(
        types::InputReplyToMessage {
            reply_to_msg_id: msg_id,
            top_msg_id,
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            monoforum_peer_id: None,
            todo_item_id: Some(todo_item_id),
            poll_option: None,
            quote_rich: None,
        },
    )));
    let random_id = random_i64();
    let req = super::messaging::text_request(
        peer,
        parsed.text.clone(),
        tl_entities,
        reply_to,
        random_id,
        delivery,
    );
    let target = super::DraftTarget::active(c, chat);
    let body = match super::text_request::TextRequest::Plain(req)
        .submit_now(c, target, random_id, None, None)
    {
        Ok(sent) => sent,
        Err(reason) => {
            set_banner(c, &reason);
            return;
        }
    };
    let now_secs = cranpose_services::unix_time_secs() as i32;
    let optimistic = super::messaging::local_text(
        c,
        chat,
        random_id,
        now_secs,
        crate::RichText {
            text: body,
            entities: parsed.entities,
        },
        Some(reply_to_msg_id),
        Some(crate::ReplyExcerpt::for_todo_item(todo_item_id, task_label)),
    );
    c.messages
        .entry(chat.stable_key())
        .or_default()
        .push(optimistic);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_mutation_result(
    c: &mut TelegramClient,
    action: &'static str,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_err() {
        set_banner(
            c,
            &format!("{action} failed: unexpected reply from Telegram"),
        );
        return;
    }
    sync::handle_updates_bytes(c, body, now_ms);
}

pub(crate) fn on_mutation_error(c: &mut TelegramClient, action: &'static str, err: &RpcErrorInfo) {
    set_banner(c, &format!("{action} failed: {}", format_rpc_error(err)));
}

fn plain_text_with_entities(text: String) -> types::TextWithEntities {
    types::TextWithEntities {
        text,
        entities: Vec::new(),
    }
}

fn find_checklist_message(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<&crate::ChatMessage> {
    c.messages
        .get(&chat.stable_key())
        .and_then(|list| list.iter().find(|m| m.id == message_id))
        .or_else(|| discussion::find_message(c, chat, message_id))
}

fn has_pending_mutation(
    pending: &std::collections::HashMap<i64, PendingRpc>,
    chat: ChatId,
    message_id: i64,
) -> bool {
    pending.values().any(|rpc| {
        matches!(
            rpc,
            PendingRpc::ChecklistMutation {
                chat: target,
                message_id: mid,
                ..
            } if *target == chat && *mid == message_id
        )
    })
}

fn set_banner(c: &mut TelegramClient, message: &str) {
    c.status_banner = Some(message.to_owned());
    c.mark_dirty_slices(DirtySlices::BANNER);
}
