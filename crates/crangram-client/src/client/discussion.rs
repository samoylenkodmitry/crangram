//! Resolve a channel discussion without treating its history as the user's dialog list.

use std::sync::Arc;

use crangram_tl::{
    TlDeserialize, TlFunction,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{
    DiscussionPeer, PendingRpc, TelegramClient, discussion_peer::PAGE_SIZE, messaging, random_i64,
    sync,
};
use crate::{
    ChatId, Discussion, DiscussionAction, DiscussionMessage, DiscussionStatus, DiscussionTarget,
    PostComments,
    updates::{extract_chat_message, message_preview},
};

pub(crate) enum Request {
    Group,
    Forward(PostComments),
    Page { before: Option<i32> },
    Send,
}

pub(super) struct Session {
    pub(super) view: Arc<Discussion>,
    endpoint: Option<DiscussionPeer>,
    pending: Option<i64>,
}

pub(super) fn close(c: &mut TelegramClient) {
    if let Some(session) = c.discussion.take() {
        // An old result must never populate a newly opened thread.
        if let Some(id) = session.pending {
            c.pending_rpcs.remove(&id);
        }
        c.mark_dirty();
    }
}

pub(super) fn disconnected(c: &mut TelegramClient) {
    if c.discussion.as_ref().is_some_and(|s| s.pending.is_some()) {
        fail(c, "Connection lost. Refresh the discussion.".into());
    }
}

pub(super) fn fail(c: &mut TelegramClient, reason: String) {
    if let Some(session) = &mut c.discussion {
        session.pending = None;
        Arc::make_mut(&mut session.view).status = DiscussionStatus::Failed(reason);
        c.mark_dirty();
    }
}

fn request(c: &mut TelegramClient, rpc: &impl TlFunction, kind: Request) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    if !c.link.is_ready() {
        fail(c, "Connect to Telegram and retry.".into());
        return;
    }
    match c.link.send_rpc(rpc) {
        Ok(id) => {
            session.pending = Some(id);
            Arc::make_mut(&mut session.view).status = match kind {
                Request::Send => DiscussionStatus::Sending,
                _ => DiscussionStatus::Loading,
            };
            c.pending_rpcs.insert(id, PendingRpc::Discussion(kind));
            c.mark_dirty();
        }
        Err(err) => fail(c, err.to_string()),
    }
}

pub(super) fn dispatch(c: &mut TelegramClient, target: DiscussionTarget, action: DiscussionAction) {
    if c.active_chat != Some(ChatId::Channel(target.channel_id)) {
        return;
    }
    if matches!(action, DiscussionAction::Open) {
        open(c, target);
        return;
    }
    let Some(session) = c.discussion.as_ref().filter(|s| s.view.target == target) else {
        return;
    };
    if matches!(action, DiscussionAction::Close) {
        close(c);
        return;
    }
    if session.pending.is_some() {
        return;
    }
    let Some(endpoint) = session.endpoint else {
        if matches!(action, DiscussionAction::Refresh) {
            open(c, target);
        }
        return;
    };
    match action {
        DiscussionAction::Refresh => load_page(c, endpoint, None),
        DiscussionAction::Older if session.view.has_more => {
            if let Some(first) = session.view.messages.first() {
                load_page(c, endpoint, Some(first.id));
            }
        }
        DiscussionAction::Send(text) => {
            if let Some(rpc) = endpoint.send_text(&text, random_i64()) {
                request(c, &rpc, Request::Send);
            }
        }
        _ => {}
    }
}

fn open(c: &mut TelegramClient, target: DiscussionTarget) {
    close(c);
    let channel = ChatId::Channel(target.channel_id);
    let post = target.post_id.and_then(|id| {
        c.messages
            .get(&channel.stable_key())?
            .iter()
            .find(|msg| msg.id == i64::from(id))
    });
    let comments = post.and_then(|msg| msg.comments);
    c.discussion = Some(Session {
        view: Arc::new(Discussion {
            target,
            title: String::new(),
            post: post.map(message_preview),
            messages: Vec::new(),
            has_more: false,
            can_send: false,
            status: DiscussionStatus::Loading,
            sent: 0,
        }),
        endpoint: None,
        pending: None,
    });
    match target.post_id {
        Some(msg_id) => {
            let (Some(peer), Some(info)) = (c.input_peer_for(channel), comments) else {
                fail(c, "Comments are unavailable for this post.".into());
                return;
            };
            request(
                c,
                &functions::messages::GetDiscussionMessage { peer, msg_id },
                Request::Forward(info),
            );
        }
        None => {
            let channel = enums::InputChannel::InputChannel(types::InputChannel {
                channel_id: target.channel_id,
                access_hash: c.access_hash_for(channel),
            });
            request(
                c,
                &functions::channels::GetFullChannel { channel },
                Request::Group,
            );
        }
    }
}

fn load_page(c: &mut TelegramClient, endpoint: DiscussionPeer, before: Option<i32>) {
    let kind = Request::Page { before };
    if let Some(rpc) = endpoint.replies(before) {
        request(c, &rpc, kind);
    } else {
        let peer = endpoint.peer();
        let offset_id = before.unwrap_or_default();
        request(
            c,
            &functions::messages::GetHistory {
                peer,
                offset_id,
                offset_date: 0,
                add_offset: 0,
                limit: PAGE_SIZE,
                max_id: 0,
                min_id: 0,
                hash: 0,
            },
            kind,
        );
    }
}

pub(super) fn on_result(c: &mut TelegramClient, kind: Request, body: &[u8], now_ms: u64) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    session.pending = None;
    let target = session.view.target;
    let result = match kind {
        Request::Group => types::messages::ChatFull::from_bytes(body)
            .ok()
            .and_then(|full| {
                resolve(
                    c,
                    DiscussionPeer::from_channel(target.channel_id, &full)?,
                    &full.chats,
                )
            }),
        Request::Forward(info) => types::messages::DiscussionMessage::from_bytes(body)
            .ok()
            .and_then(|result| {
                resolve(
                    c,
                    DiscussionPeer::from_forward(info, &result)?,
                    &result.chats,
                )
            }),
        Request::Page { before } => apply_page(c, body, before),
        Request::Send => {
            let Ok(updates) = enums::Updates::from_bytes(body) else {
                fail(
                    c,
                    "Telegram did not confirm the message. Refresh before retrying.".into(),
                );
                return;
            };
            let Some(endpoint) = session.endpoint else {
                return;
            };
            Arc::make_mut(&mut session.view).sent += 1;
            sync::process_updates(c, updates, now_ms);
            load_page(c, endpoint, None);
            Some(())
        }
    };
    if result.is_none() {
        fail(
            c,
            "This discussion is unavailable. The group or post may no longer be accessible.".into(),
        );
    }
}

fn resolve(c: &mut TelegramClient, endpoint: DiscussionPeer, chats: &[enums::Chat]) -> Option<()> {
    let group = DiscussionPeer::group(endpoint.group_id, chats)?;
    let session = c.discussion.as_mut()?;
    session.endpoint = Some(endpoint);
    let view = Arc::make_mut(&mut session.view);
    view.title.clone_from(&group.title);
    view.can_send = endpoint.can_send;
    load_page(c, endpoint, None);
    Some(())
}

fn apply_page(c: &mut TelegramClient, body: &[u8], before: Option<i32>) -> Option<()> {
    let (messages, chats, users, count) = match enums::messages::Messages::from_bytes(body).ok()? {
        enums::messages::Messages::Messages(m) => {
            let count = m.messages.len();
            (m.messages, m.chats, m.users, count)
        }
        enums::messages::Messages::Slice(m) => {
            (m.messages, m.chats, m.users, m.count.max(0) as usize)
        }
        enums::messages::Messages::ChannelMessages(m) => {
            (m.messages, m.chats, m.users, m.count.max(0) as usize)
        }
        enums::messages::Messages::NotModified(_) => return None,
    };
    sync::ingest_users_chats(c, &users, &chats);
    let session = c.discussion.as_mut()?;
    let endpoint = session.endpoint?;
    let now = unix_time_secs() as i32;
    let view = Arc::make_mut(&mut session.view);
    let page = messages.iter().filter_map(|msg| {
        let extracted = extract_chat_message(msg, &c.users, &c.chats, now)?;
        let item = extracted.message;
        let id = i32::try_from(item.id).ok()?;
        if extracted.chat != ChatId::Channel(endpoint.group_id)
            || Some(id) == endpoint.root
            || id <= 0
        {
            return None;
        }
        let text = if item.text.is_empty() {
            message_preview(&item)
        } else {
            item.text
        };
        Some(DiscussionMessage {
            id,
            author: item.sender_name,
            text,
            time: item.time_label,
            outgoing: item.outgoing,
        })
    });
    view.merge_page(page, before, count);
    let target = view.target;
    if let Some(info) = counter(c, target) {
        info.count = count.min(u32::MAX as usize) as u32;
    }
    c.mark_dirty();
    Some(())
}

pub(super) fn on_message(
    c: &mut TelegramClient,
    raw: &enums::Message,
    item: &crate::ChatMessage,
    origin: messaging::MessageOrigin,
) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    if !session
        .endpoint
        .is_some_and(|endpoint| endpoint.contains(raw))
    {
        return;
    }
    let Ok(id) = i32::try_from(item.id) else {
        return;
    };
    let position = session
        .view
        .messages
        .binary_search_by_key(&id, |row| row.id);
    if position.is_err() && origin == messaging::MessageOrigin::History {
        return;
    }
    let row = DiscussionMessage {
        id,
        author: item.sender_name.clone(),
        time: item.time_label.clone(),
        outgoing: item.outgoing,
        text: if item.text.is_empty() {
            message_preview(item)
        } else {
            item.text.clone()
        },
    };
    let view = Arc::make_mut(&mut session.view);
    match position {
        Ok(index) => view.messages[index] = row,
        Err(index) => {
            view.messages.insert(index, row);
            let target = view.target;
            if let Some(info) = counter(c, target) {
                info.count = info.count.saturating_add(1);
            }
        }
    }
}

pub(super) fn on_delete(c: &mut TelegramClient, channel_id: i64, removed: &[i32]) {
    let Some(session) = &mut c.discussion else {
        return;
    };
    let target = session.view.target;
    if channel_id == target.channel_id && target.post_id.is_some_and(|id| removed.contains(&id)) {
        close(c);
        return;
    }
    let Some(endpoint) = session.endpoint.filter(|e| e.group_id == channel_id) else {
        return;
    };
    if endpoint.root.is_some_and(|id| removed.contains(&id)) {
        close(c);
        return;
    }
    let messages = &mut Arc::make_mut(&mut session.view).messages;
    let initial = messages.len();
    messages.retain(|row| !removed.contains(&row.id));
    let deleted = initial - messages.len();
    if let Some(info) = counter(c, target) {
        info.count = info.count.saturating_sub(deleted as u32);
    }
}

fn counter(c: &mut TelegramClient, target: DiscussionTarget) -> Option<&mut PostComments> {
    let post_id = target.post_id?;
    c.messages
        .get_mut(&ChatId::Channel(target.channel_id).stable_key())?
        .iter_mut()
        .find(|msg| msg.id == i64::from(post_id))?
        .comments
        .as_mut()
}
