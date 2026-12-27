// Forwards go through Telegram so the server preserves attribution and enforces restrictions.

use crangram_tl::{
    TlDeserialize,
    api::{enums, functions},
};

use super::{ChatId, PendingRpc, TelegramClient, random_i64, sync};
use crate::updates::chat_protected;

pub(super) fn send(c: &mut TelegramClient, source: ChatId, message_id: i32, destination: ChatId) {
    if !c.link.is_ready() {
        c.status_banner = Some("Reconnect before forwarding".into());
        c.mark_dirty();
        return;
    }
    let Some(request) = request(c, source, message_id, destination) else {
        c.status_banner = Some("This message can no longer be forwarded to that chat".into());
        c.mark_dirty();
        return;
    };
    c.send_rpc_tracked(&request, PendingRpc::ForwardMessage);
}

fn request(
    c: &TelegramClient,
    source: ChatId,
    message_id: i32,
    destination: ChatId,
) -> Option<functions::messages::ForwardMessages> {
    let target = c.dialogs.get(&destination.stable_key())?;
    let message = c
        .messages
        .get(&source.stable_key())?
        .iter()
        .find(|m| m.id == i64::from(message_id))?;
    if target.id != destination
        || !target.accepts_forwards()
        || chat_protected(source, &c.chats)
        || message.forward_id(source) != Some(message_id)
    {
        return None;
    }
    Some(functions::messages::ForwardMessages {
        silent: false,
        background: false,
        with_my_score: false,
        drop_author: false,
        drop_media_captions: false,
        noforwards: false,
        allow_paid_floodskip: false,
        from_ephemeral: false,
        from_peer: c.input_peer_for(source)?,
        id: vec![message_id],
        random_id: vec![random_i64()],
        to_peer: c.input_peer_for(destination)?,
        top_msg_id: None,
        reply_to: None,
        schedule_date: None,
        schedule_repeat_period: None,
        send_as: None,
        quick_reply_shortcut: None,
        effect: None,
        video_timestamp: None,
        allow_paid_stars: None,
        suggested_post: None,
    })
}

pub(super) fn on_result(c: &mut TelegramClient, body: &[u8], now_ms: u64) {
    if let Ok(updates) = enums::Updates::from_bytes(body) {
        sync::process_updates(c, updates, now_ms);
        c.status_banner = Some("Message forwarded".into());
    } else {
        c.status_banner = Some("Telegram did not confirm the forward".into());
    }
    c.mark_dirty();
}
