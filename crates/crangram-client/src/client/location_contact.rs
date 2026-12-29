//! Telegram Layer 237 contact and static/live location sharing RPC handlers (`M11`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, sync};
use crate::{
    ChatId, ContactShareDraft, LiveLocationAction, LocationShareDraft, LocationShareMode,
    MAX_LIVE_LOCATION_SECS, MIN_LIVE_LOCATION_SECS, is_live_location_active,
    model::MessageAttachment, validate_coordinates,
};

#[derive(Clone, Debug)]
pub(crate) struct EditLiveLocationPending {
    pub(crate) chat: ChatId,
    pub(crate) message_id: i64,
    pub(crate) action: LiveLocationAction,
}

pub(crate) fn handle_send_contact(c: &mut TelegramClient, draft: ContactShareDraft) {
    if draft.chat.is_secret() {
        c.status_banner = Some("Contact cards are not supported in secret chats".into());
        c.mark_dirty();
        return;
    }
    if let ChatId::Channel(cid) = draft.chat
        && let Some(rec) = c.chats.get(&cid)
        && !rec.can_post
    {
        c.status_banner = Some("You do not have permission to post in this channel".into());
        c.mark_dirty();
        return;
    }
    let first_name = draft.first_name.trim().to_owned();
    let last_name = draft.last_name.trim().to_owned();
    let phone_number = draft.phone.trim().to_owned();
    if first_name.is_empty() {
        c.status_banner = Some("Enter a contact first name".into());
        c.mark_dirty();
        return;
    }
    if phone_number.is_empty() {
        c.status_banner = Some("Enter a contact phone number".into());
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(draft.chat) else {
        c.status_banner = Some("Unable to resolve chat for contact card".into());
        c.mark_dirty();
        return;
    };

    let media = enums::InputMedia::Contact(Box::new(types::InputMediaContact {
        phone_number,
        first_name,
        last_name,
        vcard: draft.vcard.trim().to_owned(),
    }));
    send_media_request(
        c,
        draft.chat,
        peer,
        media,
        draft.reply_to_id,
        draft.topic_id,
    );
}

pub(crate) fn handle_send_location(c: &mut TelegramClient, draft: LocationShareDraft) {
    if draft.chat.is_secret() {
        c.status_banner = Some("Location sharing is not supported in secret chats".into());
        c.mark_dirty();
        return;
    }
    if let ChatId::Channel(cid) = draft.chat
        && let Some(rec) = c.chats.get(&cid)
        && !rec.can_post
    {
        c.status_banner = Some("You do not have permission to post in this channel".into());
        c.mark_dirty();
        return;
    }
    if let Err(err) = validate_coordinates(draft.lat, draft.lon) {
        c.status_banner = Some(err);
        c.mark_dirty();
        return;
    }

    let geo_point = enums::InputGeoPoint::InputGeoPoint(types::InputGeoPoint {
        lat: draft.lat,
        long: draft.lon,
        accuracy_radius: None,
    });

    let media = match draft.mode {
        LocationShareMode::Static => {
            enums::InputMedia::GeoPoint(types::InputMediaGeoPoint { geo_point })
        }
        LocationShareMode::Live {
            period_secs,
            heading,
            proximity_radius,
        } => {
            if !(MIN_LIVE_LOCATION_SECS..=MAX_LIVE_LOCATION_SECS).contains(&period_secs) {
                c.status_banner =
                    Some("Live location duration must be between 1 minute and 24 hours".into());
                c.mark_dirty();
                return;
            }
            if let Some(h) = heading
                && !(1..=360).contains(&h)
            {
                c.status_banner = Some("Compass heading must be between 1 and 360 degrees".into());
                c.mark_dirty();
                return;
            }
            if let Some(r) = proximity_radius
                && !(1..=100_000).contains(&r)
            {
                c.status_banner =
                    Some("Proximity alert radius must be between 1 and 100000 meters".into());
                c.mark_dirty();
                return;
            }
            enums::InputMedia::GeoLive(Box::new(types::InputMediaGeoLive {
                stopped: false,
                geo_point,
                heading,
                period: Some(period_secs),
                proximity_notification_radius: proximity_radius,
            }))
        }
    };

    let Some(peer) = c.input_peer_for(draft.chat) else {
        c.status_banner = Some("Unable to resolve chat for location".into());
        c.mark_dirty();
        return;
    };
    send_media_request(
        c,
        draft.chat,
        peer,
        media,
        draft.reply_to_id,
        draft.topic_id,
    );
}

pub(crate) fn handle_update_live_location(
    c: &mut TelegramClient,
    chat: ChatId,
    message_id: i64,
    action: LiveLocationAction,
) {
    if chat.is_secret() || message_id <= 0 {
        return;
    }
    let Some((outgoing, sent_date, active_period)) = find_live_location(c, chat, message_id) else {
        c.status_banner = Some("Live location message not found".into());
        c.mark_dirty();
        return;
    };
    let can_edit = outgoing
        || matches!(chat, ChatId::Channel(cid) if c.chats.get(&cid).is_some_and(|r| r.can_post));
    if !can_edit {
        c.status_banner = Some("Only your own live location can be updated or stopped".into());
        c.mark_dirty();
        return;
    }
    if active_period <= 0 {
        return;
    }
    let now_secs = unix_time_secs() as i64;
    if !is_live_location_active(sent_date, active_period, now_secs) {
        c.status_banner = Some("Live location has already expired".into());
        c.mark_dirty();
        return;
    }
    let (stopped, geo_point, heading) = match action {
        LiveLocationAction::Stop => (
            true,
            enums::InputGeoPoint::Empty(types::InputGeoPointEmpty),
            None,
        ),
        LiveLocationAction::Update { lat, lon, heading } => {
            if let Err(err) = validate_coordinates(lat, lon) {
                c.status_banner = Some(err);
                c.mark_dirty();
                return;
            }
            if let Some(h) = heading
                && !(1..=360).contains(&h)
            {
                c.status_banner = Some("Compass heading must be between 1 and 360 degrees".into());
                c.mark_dirty();
                return;
            }
            (
                false,
                enums::InputGeoPoint::InputGeoPoint(types::InputGeoPoint {
                    lat,
                    long: lon,
                    accuracy_radius: None,
                }),
                heading,
            )
        }
    };
    let Some(peer) = c.input_peer_for(chat) else {
        c.status_banner = Some("Unable to resolve chat for live location".into());
        c.mark_dirty();
        return;
    };
    let Ok(tl_id) = i32::try_from(message_id) else {
        return;
    };

    let req = functions::messages::EditMessage {
        no_webpage: false,
        invert_media: false,
        peer,
        id: tl_id,
        message: None,
        media: Some(enums::InputMedia::GeoLive(Box::new(
            types::InputMediaGeoLive {
                stopped,
                geo_point,
                heading,
                period: None,
                proximity_notification_radius: None,
            },
        ))),
        reply_markup: None,
        entities: None,
        schedule_date: None,
        schedule_repeat_period: None,
        quick_reply_shortcut_id: None,
        rich_message: None,
    };
    c.send_rpc_tracked(
        &req,
        PendingRpc::EditLiveLocation(Box::new(EditLiveLocationPending {
            chat,
            message_id,
            action,
        })),
    );
}

pub(crate) fn on_edit_live_location_result(
    c: &mut TelegramClient,
    pending: EditLiveLocationPending,
    body: &[u8],
    now_ms: u64,
) {
    if enums::Updates::from_bytes(body).is_ok() {
        sync::handle_updates_bytes(c, body, now_ms);
    }
    apply_confirmed_live_location(c, &pending);
    if matches!(pending.action, LiveLocationAction::Stop) {
        c.status_banner = Some("Live location stopped".into());
    }
    c.mark_dirty();
}

pub(crate) fn on_edit_live_location_error(c: &mut TelegramClient, err: &RpcErrorInfo) {
    c.status_banner = Some(format_rpc_error(err));
    c.mark_dirty();
}

fn send_media_request(
    c: &mut TelegramClient,
    chat: ChatId,
    peer: enums::InputPeer,
    media: enums::InputMedia,
    reply_to_id: Option<i64>,
    topic_id: Option<i32>,
) {
    let reply_to = build_reply_to(reply_to_id, topic_id);
    let random_id = random_i64();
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
        media,
        message: String::new(),
        random_id,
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
    c.send_rpc_tracked(&req, PendingRpc::SendMedia { chat, random_id });
}

fn build_reply_to(reply_to_id: Option<i64>, topic_id: Option<i32>) -> Option<enums::InputReplyTo> {
    let top_msg_id = topic_id.filter(|&id| id > 0);
    let reply_msg_id = reply_to_id
        .filter(|&id| id > 0)
        .and_then(|id| i32::try_from(id).ok())
        .or(top_msg_id)?;
    Some(enums::InputReplyTo::Message(Box::new(
        types::InputReplyToMessage {
            reply_to_msg_id: reply_msg_id,
            top_msg_id,
            reply_to_peer_id: None,
            quote_text: None,
            quote_entities: None,
            quote_offset: None,
            monoforum_peer_id: None,
            todo_item_id: None,
            poll_option: None,
            quote_rich: None,
        },
    )))
}

fn find_live_location(
    c: &TelegramClient,
    chat: ChatId,
    message_id: i64,
) -> Option<(bool, i64, i32)> {
    let key = chat.stable_key();
    if let Some(list) = c.messages.get(&key)
        && let Some(msg) = list.iter().find(|m| m.id == message_id)
        && let Some(MessageAttachment::GeoLive { period_secs, .. }) = msg.attachment
    {
        return Some((msg.outgoing, i64::from(msg.date), period_secs));
    }
    if let Some(disc) = &c.discussion
        && disc.view.group_chat == Some(chat)
        && let Some(msg) = disc.view.messages.iter().find(|m| m.id == message_id)
        && let Some(MessageAttachment::GeoLive { period_secs, .. }) = msg.attachment
    {
        return Some((msg.outgoing, i64::from(msg.date), period_secs));
    }
    None
}

fn apply_confirmed_live_location(c: &mut TelegramClient, pending: &EditLiveLocationPending) {
    let key = pending.chat.stable_key();
    if let Some(list) = c.messages.get_mut(&key)
        && let Some(msg) = list.iter_mut().find(|m| m.id == pending.message_id)
    {
        update_attachment(&mut msg.attachment, pending.action);
    }
    if let Some(disc) = &mut c.discussion
        && disc.view.group_chat == Some(pending.chat)
        && disc
            .view
            .messages
            .iter()
            .any(|m| m.id == pending.message_id)
        && let Some(msg) = std::sync::Arc::make_mut(&mut disc.view)
            .messages
            .iter_mut()
            .find(|m| m.id == pending.message_id)
    {
        update_attachment(&mut msg.attachment, pending.action);
    }
}

fn update_attachment(attachment: &mut Option<MessageAttachment>, action: LiveLocationAction) {
    let Some(MessageAttachment::GeoLive {
        lat,
        lon,
        period_secs,
    }) = attachment
    else {
        return;
    };
    match action {
        LiveLocationAction::Stop => {
            *period_secs = 0;
        }
        LiveLocationAction::Update {
            lat: new_lat,
            lon: new_lon,
            ..
        } => {
            *lat = new_lat;
            *lon = new_lon;
        }
    }
}
