//! A reply in a linked group may be an ordinary conversation. Only a
//! Telegram-confirmed automatic forward identifies a channel comment thread.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use crate::{
    AuthStage, ChatId, DiscussionTarget, NotificationLink,
    client::{DiscussionPeer, PendingRpc, TelegramClient, discussion, social, sync, tracked_rpc},
    notification_link::{MessageScope, Target},
    updates::peer_to_chat_id,
};

pub(in crate::client) fn root(raw: &enums::Message) -> Option<i32> {
    let enums::Message::Message(message) = raw else {
        return None;
    };
    let Some(enums::MessageReplyHeader::MessageReplyHeader(header)) = &message.reply_to else {
        return None;
    };
    if header.forum_topic || header.reply_to_scheduled {
        return None;
    }
    let root = header.reply_to_top_id.or(header.reply_to_msg_id)?;
    (root > 0
        && root < message.id
        && crate::topic_history::matches_thread(header, peer_to_chat_id(&message.peer_id), root))
    .then_some(root)
}

pub(super) fn request(c: &mut TelegramClient, link: NotificationLink) -> bool {
    request_from(c, link, None)
}

pub(super) fn request_from(
    c: &mut TelegramClient,
    link: NotificationLink,
    context: Option<enums::InputChannel>,
) -> bool {
    let Target::Message {
        chat: ChatId::Channel(group),
        id,
        scope: MessageScope::Reply(root),
    } = link.target
    else {
        return false;
    };
    if !c.link.is_ready()
        || c.pending_rpcs
            .values()
            .any(|rpc| matches!(rpc, PendingRpc::NotificationThread(active) if *active == link))
    {
        c.pending_notification = Some(link);
        return true;
    }
    let Some(channel) = c.input_channel_for(group).or(context) else {
        return false;
    };
    let query = functions::channels::GetMessages {
        channel,
        id: [root, id]
            .into_iter()
            .map(|id| enums::InputMessage::Id(types::InputMessageId { id }))
            .collect(),
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &query,
        PendingRpc::NotificationThread(link),
    )
    .is_err()
    {
        return false;
    }
    c.pending_notification = Some(link);
    true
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
    if !matches!(c.auth_stage, AuthStage::Authorized)
        || c.session.user_id != Some(link.owner)
        || c.session.env != link.environment
        || !c.app_lock.admits_content()
    {
        return;
    }
    let Target::Message {
        chat,
        id,
        scope: MessageScope::Reply(root),
    } = link.target
    else {
        return;
    };
    if let Some(bytes) = body
        && resolve(c, link, chat, root, id, bytes).is_some()
    {
        return;
    }
    if super::has_dialog(c, chat) {
        super::chat_info::handle_close_chat_info(c);
        super::scheduled::close(c);
        social::open_destination(c, chat, social::Destination::Post(i64::from(id)));
    } else {
        super::unavailable(c);
    }
}

fn resolve(
    c: &mut TelegramClient,
    link: NotificationLink,
    chat: ChatId,
    root_id: i32,
    id: i32,
    bytes: &[u8],
) -> Option<()> {
    let ChatId::Channel(group) = chat else {
        return None;
    };
    let enums::messages::Messages::ChannelMessages(page) =
        enums::messages::Messages::from_bytes(bytes).ok()?
    else {
        return None;
    };
    let channel = DiscussionPeer::group(group, &page.chats)?;
    if channel.min
        || !channel.has_link
        || channel.forum
        || channel
            .banned_rights
            .as_ref()
            .is_some_and(|rights| rights.view_messages)
    {
        return None;
    }
    let endpoint = DiscussionPeer::resolve(group, Some(root_id), &page.chats)?;
    let row = |wanted| {
        page.messages.iter().find(|item| {
            crate::updates::message_date(item)
                .is_some_and(|(peer, number, _)| peer == chat && number == wanted)
        })
    };
    let reply = row(id)?;
    if !endpoint.contains(reply) || root(reply) != Some(root_id) {
        return None;
    }
    let forward = row(root_id)?;
    let enums::Message::Message(post) = forward else {
        return None;
    };
    let metadata = post.fwd_from.as_ref()?;
    let source = peer_to_chat_id(metadata.from_id.as_ref()?);
    let ChatId::Channel(channel_id) = source else {
        return None;
    };
    let post_id = metadata.channel_post.filter(|value| *value > 0)?;
    if source == chat || peer_to_chat_id(post.from_id.as_ref()?) != source {
        return None;
    }
    sync::ingest_users_chats(c, &page.users, &page.chats);
    let channel = c.chats.get(&channel_id)?;
    if !channel.is_broadcast || channel.history_forbidden || c.access_hash_for(source) == 0 {
        return None;
    }
    let target = DiscussionTarget {
        channel_id,
        post_id: Some(post_id),
    };
    super::chat_info::handle_close_chat_info(c);
    super::scheduled::close(c);
    social::open_destination(c, source, social::Destination::Chat);
    discussion::open_alert(c, target, endpoint, &page.chats, forward, link);
    Some(())
}

pub(super) fn mark_read(c: &mut TelegramClient, chat: ChatId, root: i32, id: i32) -> bool {
    let Some(peer) = c.input_peer_for(chat) else {
        return false;
    };
    let req = functions::messages::ReadDiscussion {
        peer,
        msg_id: root,
        read_max_id: id,
    };
    if let Err(error) = c.link.send_rpc(&req) {
        log::debug!("failed to mark thread read from notification: {error}");
        return false;
    }
    true
}

pub(in crate::client) fn opened(c: &mut TelegramClient, link: NotificationLink) {
    if let Target::Message {
        chat,
        id,
        scope: MessageScope::Reply(root),
    } = link.target
        && c.app_lock.admits_content()
        && mark_read(c, chat, root, id)
    {
        let tracked = c.posted_alerts.contains(link);
        c.posted_alerts
            .read_scope(chat, Some(MessageScope::Reply(root)), Some(id));
        if !tracked {
            c.posted_alerts.dismiss(link);
        }
    }
}
