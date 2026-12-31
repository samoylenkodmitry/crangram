//! Resolve a subscriber's price only while the inbox composer is visible.

use std::num::NonZeroU64;

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};

use super::{
    ChatId, DirtySlices, PendingRpc, TelegramClient, inbox_price, load_subscriber_history, sync,
    tracked_rpc,
};
use crate::ChannelMessageQuote;

#[derive(Default)]
pub(in crate::client) struct InboxRequests {
    pub(super) advertised: Option<NonZeroU64>,
    pub(super) check: Option<i64>,
    pub(super) send: Option<i64>,
    pub(super) history: Option<i64>,
    pub(super) review: Option<i64>,
}

pub(in crate::client) fn check_price(c: &mut TelegramClient) {
    if !c.channel_dm.subscriber || c.channel_dm.sending || c.channel_dm.checking_price {
        return;
    }
    c.channel_dm.quote = None;
    let target = [c.channel_dm.monoforum_chat, c.channel_dm.channel]
        .into_iter()
        .flatten()
        .find_map(|chat| match chat {
            ChatId::Channel(id) => Some((id, c.input_channel_for(id)?)),
            _ => None,
        });
    let Some((target, channel)) = target else {
        price_failed(c);
        return;
    };
    match tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &functions::channels::GetFullChannel { channel },
        PendingRpc::ChannelMessagePrice { target },
    ) {
        Ok(id) => {
            c.channel_dm_requests.check = Some(id);
            c.channel_dm.checking_price = true;
            c.channel_dm.price_failed = false;
            c.mark_dirty_slices(DirtySlices::CHAT_INFO);
        }
        Err(_) => price_failed(c),
    }
}

pub(super) fn price_failed(c: &mut TelegramClient) {
    c.channel_dm_requests.check = None;
    c.channel_dm.checking_price = false;
    c.channel_dm.price_failed = true;
    c.channel_dm.quote = None;
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(in crate::client) fn on_price(c: &mut TelegramClient, revision: i64, target: i64, body: &[u8]) {
    if c.channel_dm_requests.check != Some(revision) {
        return;
    }
    let (Some(channel), Some(inbox), Some(sender)) = (
        c.channel_dm.channel,
        c.channel_dm.monoforum_chat,
        c.session.user_id.map(ChatId::User),
    ) else {
        price_failed(c);
        return;
    };
    let Ok(types::messages::ChatFull {
        full_chat: enums::ChatFull::ChannelFull(full),
        chats,
        users,
    }) = types::messages::ChatFull::from_bytes(body)
    else {
        price_failed(c);
        return;
    };
    if full.id != target
        || c.channel_dm.active_peer != Some(sender)
        || full.send_paid_messages_stars.is_some_and(|v| v < 0)
    {
        price_failed(c);
        return;
    }
    let missing = c.input_peer_for(inbox).is_none();
    sync::ingest_users_chats(c, &users, &chats);
    if c.channel_dm_requests.check != Some(revision) {
        return;
    }
    if c.input_peer_for(inbox).is_none() {
        price_failed(c);
        return;
    }
    c.channel_dm_requests.check = None;
    c.channel_dm_requests.advertised = inbox_price(c, channel, Some(inbox));
    c.channel_dm.checking_price = false;
    c.channel_dm.price_failed = false;
    // Zero is an account exemption. Retain the public hint separately so
    // another copy of the same public record cannot revoke that exemption.
    c.channel_dm.price_stars = full
        .send_paid_messages_stars
        .and_then(|v| u64::try_from(v).ok())
        .and_then(NonZeroU64::new);
    c.channel_dm.quote = c.channel_dm.price_stars.map(|stars| ChannelMessageQuote {
        channel,
        inbox,
        sender,
        stars,
        revision,
    });
    if missing {
        load_subscriber_history(c);
    }
    c.mark_dirty_slices(DirtySlices::CHAT_INFO);
}

pub(super) fn allowed_amount(
    c: &TelegramClient,
    quote: Option<ChannelMessageQuote>,
) -> Result<Option<i64>, String> {
    let state = &c.channel_dm;
    if state.checking_price || state.price_failed {
        return Err("Check the price before sending.".into());
    }
    if let Some(q) = quote {
        if state.subscriber
            && state.quote == Some(q)
            && state.price_stars == Some(q.stars)
            && state.channel == Some(q.channel)
            && state.monoforum_chat == Some(q.inbox)
            && state.active_peer == Some(q.sender)
            && c.session.user_id.map(ChatId::User) == Some(q.sender)
        {
            return i64::try_from(q.stars.get())
                .map(Some)
                .map_err(|_| "Invalid price.".into());
        }
        return Err("The price or conversation changed. Review the message again.".into());
    }
    if let Some(notice) = state.price_notice()
        && (state.subscriber || state.active_peer.is_none())
    {
        return Err(notice);
    }
    Ok(None)
}
