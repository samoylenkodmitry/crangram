// Forwards go through Telegram so the server preserves attribution and enforces restrictions.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{ChatId, PendingRpc, TelegramClient, discussion, random_i64, sync};
use crate::updates::chat_protected;

pub(super) fn send(c: &mut TelegramClient, source: ChatId, message_id: i32, destination: ChatId) {
    send_many(c, source, vec![message_id], destination);
}

pub(super) fn send_many(
    c: &mut TelegramClient,
    source: ChatId,
    message_ids: Vec<i32>,
    destination: ChatId,
) {
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before forwarding".into());
        c.mark_dirty();
        return;
    }
    let Some((request, count)) = request(c, source, &message_ids, destination) else {
        c.status_banner = Some("Selected messages can no longer be forwarded to that chat".into());
        c.mark_dirty();
        return;
    };
    c.send_rpc_tracked(&request, PendingRpc::ForwardMessage { count });
}

fn request(
    c: &TelegramClient,
    source: ChatId,
    message_ids: &[i32],
    destination: ChatId,
) -> Option<(functions::messages::ForwardMessages, usize)> {
    let target = c.dialogs.get(&destination.stable_key())?;
    if target.id != destination || !target.accepts_forwards() || chat_protected(source, &c.chats) {
        return None;
    }
    let list = c
        .messages
        .get(&source.stable_key())
        .map_or(&[][..], Vec::as_slice);
    let profile = c
        .chat_info
        .as_ref()
        .filter(|i| i.chat == source && !source.is_secret());
    let mut ids: Vec<i32> = message_ids
        .iter()
        .copied()
        .filter(|id| {
            let message_id = i64::from(*id);
            discussion::find_message(c, source, message_id)
                .or_else(|| list.iter().find(|m| m.id == message_id))
                .map_or_else(
                    || {
                        profile.is_some_and(|info| {
                            info.shared_items.iter().any(|item| {
                                item.message_id == i64::from(*id) && item.forward_id == Some(*id)
                            })
                        })
                    },
                    |m| m.forward_id(source) == Some(*id),
                )
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return None;
    }
    let count = ids.len();
    let random_id: Vec<i64> = (0..count).map(|_| random_i64()).collect();
    Some((
        functions::messages::ForwardMessages {
            silent: false,
            background: false,
            with_my_score: false,
            drop_author: false,
            drop_media_captions: false,
            noforwards: false,
            allow_paid_floodskip: false,
            from_ephemeral: false,
            from_peer: c.input_peer_for(source)?,
            id: ids,
            random_id,
            to_peer: c.input_peer_for(destination)?,
            top_msg_id: None,
            reply_to: None,
            schedule_date: None,
            schedule_repeat_period: None,
            send_as: super::send_as::input_peer_for(c, destination),
            quick_reply_shortcut: None,
            effect: None,
            video_timestamp: None,
            allow_paid_stars: None,
            suggested_post: None,
        },
        count,
    ))
}

pub(super) fn on_result(c: &mut TelegramClient, count: usize, body: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
        c.status_banner = Some(if count > 1 {
            format!("Forwarded {count} messages")
        } else {
            "Message forwarded".into()
        });
    } else {
        c.status_banner = Some("Telegram did not confirm the forward".into());
    }
    c.mark_dirty();
}
