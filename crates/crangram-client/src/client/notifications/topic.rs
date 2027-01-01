//! A topic may override both a muted parent and an allowed preview. The first
//! alert needs the same settings as an alert in a forum the user already opened.
use crangram_tl::{
    TlDeserialize,
    api::{functions, types},
};

use crate::{
    ChatId, DirtySlices,
    client::{PendingRpc, TelegramClient, mutes, posted_alerts::Waiting, tracked_rpc},
    notification_link::MessageScope,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum Policy {
    Ready,
    Loading,
    Unavailable,
}

pub(in crate::client) fn policy(
    c: &mut TelegramClient,
    chat: ChatId,
    topic: Option<i32>,
) -> Policy {
    let Some(id) = topic else {
        return Policy::Ready;
    };
    if c.mutes.topic_known(chat, id) {
        return Policy::Ready;
    }
    if c.pending_rpcs.values().any(|request| {
        matches!(request, PendingRpc::AlertTopic(peer, tid) if *peer == chat && *tid == id)
    }) {
        return Policy::Loading;
    }
    if !cranpose_services::default_notifier().allowed() {
        return Policy::Unavailable;
    }
    let Some(peer) = c.input_peer_for(chat) else {
        return Policy::Unavailable;
    };
    let query = functions::account::GetNotifySettings {
        peer: mutes::topic_peer(peer, id),
    };
    if tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &query,
        PendingRpc::AlertTopic(chat, id),
    )
    .is_ok()
    {
        Policy::Loading
    } else {
        Policy::Unavailable
    }
}

pub(in crate::client) fn receive(
    c: &mut TelegramClient,
    chat: ChatId,
    id: i32,
    body: Option<&[u8]>,
) {
    if c.mutes.topic_known(chat, id) {
        return;
    }
    if let Some(settings) = body.and_then(|bytes| types::PeerNotifySettings::from_bytes(bytes).ok())
    {
        mutes::observe_topic(c, chat, id, &settings);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        super::settings_ready(c);
    } else {
        // A failed lookup cannot grant permission to show a preview or ring.
        c.posted_alerts.waiting.retain(|event| {
            !matches!(event,
                Waiting::Message { chat: peer, scope: MessageScope::Topic(topic), .. }
                if *peer == chat && *topic == id
            )
        });
        c.posted_alerts.reactions.discard_topic(chat, id);
    }
}

// A full topic page or live preference can arrive before the alert lookup.
pub(in crate::client) fn observed(c: &mut TelegramClient, chat: ChatId, id: i32) {
    let pending = c.pending_rpcs.iter().find_map(|(&key, request)| {
        matches!(request, PendingRpc::AlertTopic(peer, tid) if *peer == chat && *tid == id)
            .then_some(key)
    });
    if let Some(key) = pending {
        c.pending_rpcs.remove(&key);
        super::settings_ready(c);
    }
}
