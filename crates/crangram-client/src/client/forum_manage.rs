//! Client RPC orchestration for forum topic creation, editing, icon updates, pinning,
//! pinned-order reordering, closing/reopening, hiding/restoring General, and deletion (`G01`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    PendingRpc, TelegramClient, expressions, format_rpc_error, random_i64, sync, tracked_rpc,
};
use crate::{
    ChatId, CreateTopicDraft, DirtySlices, EditTopicDraft, ForumManageState,
    GeneralTopicVisibility, PinnedTopicMove, TopicClosedState, TopicHistory, TopicPinAction,
    forum_manage::{is_general_topic, move_pinned_topic_order, validate_topic_title},
    updates::peer_to_chat_id,
};

const MAX_DELETE_TOPIC_BATCHES: u8 = 32;

pub(crate) fn handle_create_topic(c: &mut TelegramClient, draft: CreateTopicDraft) {
    if c.forum_manage.busy {
        return;
    }
    let title = match validate_topic_title(&draft.title) {
        Ok(t) => t,
        Err(msg) => {
            set_error(c, msg.to_owned());
            return;
        }
    };
    let Some(peer) = c.input_peer_for(draft.chat) else {
        set_error(c, "Forum chat is unavailable.".into());
        return;
    };
    c.forum_manage.busy = true;
    c.forum_manage.error = None;
    c.forum_manage.status_message = None;
    let req = functions::messages::CreateForumTopic {
        title_missing: false,
        peer,
        title: title.clone(),
        icon_color: draft.icon_color,
        icon_emoji_id: draft.icon_emoji_id.filter(|&id| id != 0),
        random_id: random_i64(),
        send_as: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::CreateForumTopic {
            chat: draft.chat,
            title,
        },
    ) {
        c.forum_manage.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_topic_created(
    c: &mut TelegramClient,
    chat: ChatId,
    title: String,
    body: &[u8],
    now_ms: u64,
) {
    c.forum_manage.busy = false;
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        set_error(c, "Unexpected topic creation reply from Telegram.".into());
        return;
    };
    sync::process_updates(c, updates, now_ms);
    c.forum_manage.error = None;
    c.forum_manage.status_message = Some(format!("Created topic \"{title}\"."));
    expressions::fetch_forum_topics(c, chat);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_edit_topic(c: &mut TelegramClient, draft: EditTopicDraft) {
    if c.forum_manage.busy {
        return;
    }
    if draft.hidden.is_some() && !is_general_topic(draft.topic_id) {
        set_error(
            c,
            "Only the General topic can be hidden or restored.".into(),
        );
        return;
    }
    let validated_title = match draft.title.as_deref() {
        Some(raw) => match validate_topic_title(raw) {
            Ok(t) => Some(t),
            Err(msg) => {
                set_error(c, msg.to_owned());
                return;
            }
        },
        None => None,
    };
    if validated_title.is_none()
        && draft.icon_emoji_id.is_none()
        && draft.closed.is_none()
        && draft.hidden.is_none()
    {
        return;
    }
    let Some(peer) = c.input_peer_for(draft.chat) else {
        set_error(c, "Forum chat is unavailable.".into());
        return;
    };
    c.forum_manage.busy = true;
    c.forum_manage.error = None;
    c.forum_manage.status_message = None;
    let req = functions::messages::EditForumTopic {
        peer,
        topic_id: draft.topic_id,
        title: validated_title.clone(),
        icon_emoji_id: draft.icon_emoji_id,
        closed: draft.closed.map(|st| st == TopicClosedState::Close),
        hidden: draft.hidden.map(|vis| vis == GeneralTopicVisibility::Hide),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::EditForumTopic {
            chat: draft.chat,
            topic_id: draft.topic_id,
            title: validated_title,
            closed: draft.closed,
            hidden: draft.hidden,
        },
    ) {
        c.forum_manage.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) struct TopicEditAck {
    pub(crate) chat: ChatId,
    pub(crate) topic_id: i32,
    pub(crate) title: Option<String>,
    pub(crate) closed: Option<TopicClosedState>,
    pub(crate) hidden: Option<GeneralTopicVisibility>,
}

pub(crate) fn on_topic_edited(c: &mut TelegramClient, ack: TopicEditAck, body: &[u8], now_ms: u64) {
    c.forum_manage.busy = false;
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        set_error(c, "Unexpected topic edit reply from Telegram.".into());
        return;
    };
    sync::process_updates(c, updates, now_ms);
    apply_local_topic_edit(
        c,
        ack.chat,
        ack.topic_id,
        ack.title.as_deref(),
        ack.closed,
        ack.hidden,
    );
    c.forum_manage.error = None;
    c.forum_manage.status_message = Some(match ack.hidden {
        Some(GeneralTopicVisibility::Hide) => "General topic hidden.".into(),
        Some(GeneralTopicVisibility::Restore) => {
            expressions::fetch_forum_topics(c, ack.chat);
            "General topic restored.".into()
        }
        None => match ack.closed {
            Some(TopicClosedState::Close) => "Topic closed.".into(),
            Some(TopicClosedState::Reopen) => "Topic reopened.".into(),
            None => "Topic updated.".into(),
        },
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_pin_topic(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    action: TopicPinAction,
) {
    if c.forum_manage.busy {
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Forum chat is unavailable.".into());
        return;
    };
    c.forum_manage.busy = true;
    c.forum_manage.error = None;
    c.forum_manage.status_message = None;
    let req = functions::messages::UpdatePinnedForumTopic {
        peer,
        topic_id,
        pinned: action == TopicPinAction::Pin,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::PinForumTopic {
            chat,
            topic_id,
            action,
        },
    ) {
        c.forum_manage.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_topic_pinned(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    action: TopicPinAction,
    body: &[u8],
    now_ms: u64,
) {
    c.forum_manage.busy = false;
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        set_error(c, "Unexpected topic pin reply from Telegram.".into());
        return;
    };
    sync::process_updates(c, updates, now_ms);
    if let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) {
        list.apply_pin(topic_id, action);
    }
    c.forum_manage.error = None;
    c.forum_manage.status_message = Some(match action {
        TopicPinAction::Pin => "Topic pinned.".into(),
        TopicPinAction::Unpin => "Topic unpinned.".into(),
    });
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_move_pinned_topic(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    direction: PinnedTopicMove,
) {
    if c.forum_manage.busy {
        return;
    }
    let Some(list) = c.forum_topics.get(&chat.stable_key()) else {
        set_error(
            c,
            "Load forum topics before reordering pinned topics.".into(),
        );
        return;
    };
    if list.paging() != crate::ForumPaging::Complete {
        set_error(
            c,
            "Load all forum topics before reordering pinned topics.".into(),
        );
        return;
    }
    let pinned_ids: Vec<i32> = list
        .rows()
        .iter()
        .filter(|r| r.pinned)
        .map(|r| r.id)
        .collect();
    let Some(order) = move_pinned_topic_order(&pinned_ids, topic_id, direction) else {
        return;
    };
    handle_reorder_pinned_topics(c, chat, order);
}

pub(crate) fn handle_reorder_pinned_topics(c: &mut TelegramClient, chat: ChatId, order: Vec<i32>) {
    if c.forum_manage.busy || order.is_empty() {
        return;
    }
    let Some(list) = c.forum_topics.get(&chat.stable_key()) else {
        set_error(
            c,
            "Load forum topics before reordering pinned topics.".into(),
        );
        return;
    };
    if list.paging() != crate::ForumPaging::Complete {
        set_error(
            c,
            "Load all forum topics before reordering pinned topics.".into(),
        );
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Forum chat is unavailable.".into());
        return;
    };
    c.forum_manage.busy = true;
    c.forum_manage.error = None;
    c.forum_manage.status_message = None;
    let req = functions::messages::ReorderPinnedForumTopics {
        force: false,
        peer,
        order: order.clone(),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ReorderPinnedForumTopics { chat, order },
    ) {
        c.forum_manage.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_pinned_topics_reordered(
    c: &mut TelegramClient,
    chat: ChatId,
    order: Vec<i32>,
    body: &[u8],
    now_ms: u64,
) {
    c.forum_manage.busy = false;
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        set_error(
            c,
            "Unexpected pinned topic order reply from Telegram.".into(),
        );
        return;
    };
    sync::process_updates(c, updates, now_ms);
    if let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) {
        list.apply_pinned_order(&order);
    }
    c.forum_manage.error = None;
    c.forum_manage.status_message = Some("Pinned topics reordered.".into());
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_delete_topic(c: &mut TelegramClient, chat: ChatId, topic_id: i32) {
    if c.forum_manage.busy {
        return;
    }
    if is_general_topic(topic_id) {
        set_error(
            c,
            "The General topic cannot be deleted. Hide it instead.".into(),
        );
        return;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        set_error(c, "Forum chat is unavailable.".into());
        return;
    };
    c.forum_manage.busy = true;
    c.forum_manage.error = None;
    c.forum_manage.status_message = None;
    let req = functions::messages::DeleteTopicHistory {
        peer,
        top_msg_id: topic_id,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::DeleteForumTopic {
            chat,
            topic_id,
            batches: 1,
        },
    ) {
        c.forum_manage.busy = false;
        set_error(c, err);
        return;
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_topic_deleted(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    batches: u8,
    body: &[u8],
) {
    let Ok(affected) = types::messages::AffectedHistory::from_bytes(body) else {
        c.forum_manage.busy = false;
        set_error(c, "Unexpected topic deletion reply from Telegram.".into());
        return;
    };
    c.sync.apply_pts(affected.pts);
    if affected.offset > 0 {
        if batches >= MAX_DELETE_TOPIC_BATCHES {
            c.forum_manage.busy = false;
            set_error(
                c,
                "Topic deletion did not finish after maximum batches. Retry deleting the topic."
                    .into(),
            );
            return;
        }
        let Some(peer) = c.input_peer_for(chat) else {
            c.forum_manage.busy = false;
            set_error(
                c,
                "Forum chat became unavailable while deleting topic. Retry deleting the topic."
                    .into(),
            );
            return;
        };
        let req = functions::messages::DeleteTopicHistory {
            peer,
            top_msg_id: topic_id,
        };
        if let Err(err) = tracked_rpc(
            &mut c.link,
            &mut c.pending_rpcs,
            &req,
            PendingRpc::DeleteForumTopic {
                chat,
                topic_id,
                batches: batches.saturating_add(1),
            },
        ) {
            c.forum_manage.busy = false;
            set_error(
                c,
                format!("Topic deletion interrupted ({err}). Retry deleting the topic."),
            );
        }
        return;
    }
    c.forum_manage.busy = false;
    if let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) {
        list.remove_topic(topic_id);
    }
    if c.active_chat == Some(chat)
        && c.active_topic
            .as_ref()
            .is_some_and(|t| t.topic_id == topic_id)
    {
        c.active_topic = None;
    }
    c.forum_manage.error = None;
    c.forum_manage.status_message = Some("Topic deleted.".into());
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_update_edit_topic(c: &mut TelegramClient, u: &types::UpdateEditForumTopic) {
    let chat = peer_to_chat_id(&u.peer);
    let closed = u.closed.map(|v| {
        if v {
            TopicClosedState::Close
        } else {
            TopicClosedState::Reopen
        }
    });
    let hidden = u.hidden.map(|v| {
        if v {
            GeneralTopicVisibility::Hide
        } else {
            GeneralTopicVisibility::Restore
        }
    });
    apply_local_topic_edit(c, chat, u.topic_id, u.title.as_deref(), closed, hidden);
    if c.active_chat == Some(chat) || c.share_forum == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_update_pinned_topic(c: &mut TelegramClient, u: &types::UpdatePinnedForumTopic) {
    let chat = peer_to_chat_id(&u.peer);
    let action = if u.pinned {
        TopicPinAction::Pin
    } else {
        TopicPinAction::Unpin
    };
    if let Some(list) = c.forum_topics.get_mut(&chat.stable_key()) {
        list.apply_pin(u.topic_id, action);
    }
    if c.active_chat == Some(chat) || c.share_forum == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_update_pinned_topics(c: &mut TelegramClient, u: &types::UpdatePinnedForumTopics) {
    let chat = peer_to_chat_id(&u.peer);
    if let Some(order) = u.order.as_deref()
        && let Some(list) = c.forum_topics.get_mut(&chat.stable_key())
    {
        list.apply_pinned_order(order);
    }
    if c.active_chat == Some(chat) || c.share_forum == Some(chat) {
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_mutation_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.forum_manage.busy = false;
    set_error(c, format_rpc_error(err));
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    if c.forum_manage.busy {
        c.forum_manage.busy = false;
        c.forum_manage.error = Some("Disconnected from Telegram.".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.forum_manage = ForumManageState::default();
}

pub(crate) fn snapshot_for_active(c: &TelegramClient) -> ForumManageState {
    let general_hidden = c
        .active_chat
        .and_then(|chat| c.forum_topics.get(&chat.stable_key()))
        .is_some_and(crate::ForumList::is_general_hidden);
    ForumManageState {
        busy: c.forum_manage.busy,
        general_hidden,
        posting_restriction: c
            .active_chat
            .and_then(|chat| super::DraftTarget::active(c, chat).topic_restriction(c)),
        status_message: c.forum_manage.status_message.clone(),
        error: c.forum_manage.error.clone(),
    }
}

fn apply_local_topic_edit(
    c: &mut TelegramClient,
    chat: ChatId,
    topic_id: i32,
    title: Option<&str>,
    closed: Option<TopicClosedState>,
    hidden: Option<GeneralTopicVisibility>,
) {
    if closed.is_some() || hidden.is_some() || c.forum_topics.contains_key(&chat.stable_key()) {
        c.forum_topics
            .entry(chat.stable_key())
            .or_default()
            .apply_edit(topic_id, title, closed, hidden);
    }
    if hidden == Some(GeneralTopicVisibility::Hide)
        && topic_id == TopicHistory::GENERAL
        && c.active_chat == Some(chat)
        && c.active_topic
            .as_ref()
            .is_some_and(|t| t.topic_id == TopicHistory::GENERAL)
    {
        c.active_topic = None;
    }
}

fn set_error(c: &mut TelegramClient, message: String) {
    c.forum_manage.error = Some(message);
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}
