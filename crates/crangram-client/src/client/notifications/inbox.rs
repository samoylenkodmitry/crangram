//! An inbox ID belongs to a private dialog. Only the forwarded ID belongs to the group.

use crangram_tl::{
    TlDeserialize,
    api::{enums, types},
};

use super::{TelegramClient, thread};
use crate::{
    AuthStage, ChatId, ContactPolicy, DirtySlices, NotificationLink,
    client::{PendingRpc, contact_policy, message_lookup},
    notification_link::{MessageScope, Target},
    updates::replies,
};

fn visible(c: &TelegramClient, chat: ChatId, id: i64) -> bool {
    c.active_chat == Some(chat)
        && matches!(c.auth_stage, AuthStage::Authorized)
        && c.app_lock.admits_content()
        && contact_policy::policy(c, chat) == ContactPolicy::Replies
        && c.messages.get(&chat.stable_key()).is_some_and(|rows| {
            rows.iter().any(|row| {
                row.id == id
                    && !row.is_service
                    && !row.outgoing
                    && row.sender_id != Some(chat)
                    && !matches!(row.attachment, Some(crate::MessageAttachment::Restricted))
            })
        })
}

pub(in crate::client) fn open(c: &mut TelegramClient, chat: ChatId, message_id: i64) {
    let Some(owner) = c.session.user_id else {
        return;
    };
    let Ok(id) = i32::try_from(message_id) else {
        return;
    };
    if id <= 0 || !visible(c, chat, message_id) {
        return;
    }
    let link = NotificationLink {
        owner,
        environment: c.session.env,
        target: Target::Message {
            chat,
            id,
            scope: MessageScope::Chat,
        },
    };
    if c.pending_rpcs
        .values()
        .any(|rpc| matches!(rpc,PendingRpc::InboxReply(old) if *old==link))
    {
        c.pending_notification = Some(link);
        return;
    }
    match message_lookup::send(c, chat, message_id, PendingRpc::InboxReply(link)) {
        Ok(_) => c.pending_notification = Some(link),
        Err(reason) => {
            c.pending_notification = None;
            c.status_banner = Some(reason);
            c.mark_dirty_slices(DirtySlices::BANNER);
        }
    }
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    link: NotificationLink,
    body: Option<&[u8]>,
) {
    if c.pending_notification != Some(link) {
        return;
    }
    c.pending_notification = None;
    let Target::Message { chat, id, .. } = link.target else {
        return;
    };
    if c.session.account_key() != Some(link.account_key()) || !visible(c, chat, i64::from(id)) {
        return;
    }
    if let Some(bytes) = body
        && let Some(comment) = resolve(c, chat, id, bytes)
    {
        let target = Target::Message {
            chat: ChatId::Channel(comment.group),
            id: comment.id,
            scope: MessageScope::Reply(comment.root),
        };
        let context = c.input_peer_for(chat).map(|peer| {
            enums::InputChannel::FromMessage(types::InputChannelFromMessage {
                peer,
                msg_id: id,
                channel_id: comment.group,
            })
        });
        if thread::request_from(c, NotificationLink { target, ..link }, context) {
            return;
        }
    }
    c.status_banner =
        Some("This reply is no longer available. Open the discussion and try again.".into());
    c.mark_dirty_slices(DirtySlices::BANNER);
}

fn resolve(c: &mut TelegramClient, chat: ChatId, id: i32, body: &[u8]) -> Option<replies::Comment> {
    use enums::messages::Messages;
    let (rows, users, chats) = match Messages::from_bytes(body).ok()? {
        Messages::Messages(page) => (page.messages, page.users, page.chats),
        Messages::Slice(page) => (page.messages, page.users, page.chats),
        _ => return None,
    };
    super::sync::ingest_users_chats(c, &users, &chats);
    rows.iter().find_map(|row| {
        let enums::Message::Message(m) = row else {
            return None;
        };
        if m.id != id
            || replies::inbox(m, &c.users) != Some(chat)
            || m.restriction_reason
                .as_ref()
                .is_some_and(|items| !items.is_empty())
        {
            return None;
        }
        replies::comment(m)
    })
}
