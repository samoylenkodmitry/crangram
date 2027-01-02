//! Telegram Layer 237 contact and static/live location sharing RPC handlers (`M11`).

use crangram_mtproto::RpcErrorInfo;
use crangram_tl::{
    TlDeserialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::{PendingRpc, TelegramClient, format_rpc_error, random_i64, sync, tracked_rpc};
use crate::{
    ChatId, ContactShareDraft, DirtySlices, LIVE_LOCATION_UNTIL_STOPPED, LiveLocationAction,
    LocationShareDraft, LocationShareMode, MAX_LIVE_LOCATION_SECS, MIN_LIVE_LOCATION_SECS,
    ProximityValidationMode, VenueSearchResult, VenueShareDraft, can_extend_live_location,
    is_live_location_active, model::MessageAttachment, validate_coordinates,
    validate_proximity_radius,
};

#[derive(Clone, Debug)]
pub(crate) struct PendingVenueSearch {
    pub(crate) seq: u64,
    pub(crate) chat: ChatId,
    pub(crate) lat: f64,
    pub(crate) lon: f64,
    pub(crate) query: String,
}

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

pub(crate) fn handle_send_venue(c: &mut TelegramClient, draft: VenueShareDraft) {
    if draft.chat.is_secret() {
        c.status_banner = Some("Venues are not supported in secret chats".into());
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
    let title = draft.title.trim().to_owned();
    if title.is_empty() {
        c.status_banner = Some("Choose a venue with a name".into());
        c.mark_dirty();
        return;
    }
    let Some(peer) = c.input_peer_for(draft.chat) else {
        c.status_banner = Some("Unable to resolve chat for venue".into());
        c.mark_dirty();
        return;
    };
    let media = enums::InputMedia::Venue(Box::new(types::InputMediaVenue {
        geo_point: enums::InputGeoPoint::InputGeoPoint(types::InputGeoPoint {
            lat: draft.lat,
            long: draft.lon,
            accuracy_radius: None,
        }),
        title,
        address: draft.address.trim().to_owned(),
        provider: draft.provider.trim().to_owned(),
        venue_id: draft.venue_id.trim().to_owned(),
        venue_type: draft.venue_type.trim().to_owned(),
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

pub(crate) fn handle_search_nearby_venues(
    c: &mut TelegramClient,
    chat: ChatId,
    lat: f64,
    lon: f64,
    query: String,
) {
    if chat.is_secret() {
        c.venue_search.loading = false;
        c.venue_search.error = Some("Venue search is unavailable in secret chats".into());
        c.venue_search.results.clear();
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    if let Err(err) = validate_coordinates(lat, lon) {
        c.venue_search.loading = false;
        c.venue_search.error = Some(err);
        c.venue_search.results.clear();
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    c.venue_search_seq = c.venue_search_seq.wrapping_add(1);
    let seq = c.venue_search_seq;
    let trimmed = query.trim().to_owned();
    c.venue_search.query.clone_from(&trimmed);
    c.venue_search.lat = Some(lat);
    c.venue_search.lon = Some(lon);
    c.venue_search.error = None;
    if !c.link.is_ready() {
        c.venue_search.loading = false;
        c.venue_search.error = Some("Connect to Telegram to search nearby places".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    }
    c.venue_search.loading = true;
    if let Some(bot) = c.venue_bot_user.clone() {
        c.pending_venue_search = None;
        dispatch_inline_venue_query(c, seq, chat, bot, lat, lon, trimmed);
    } else if let Some(username) = c.venue_search_username.clone() {
        c.pending_venue_search = Some(PendingVenueSearch {
            seq,
            chat,
            lat,
            lon,
            query: trimmed,
        });
        resolve_venue_bot(c, seq, username);
    } else if !c.config_loaded && !c.config_failed {
        c.pending_venue_search = Some(PendingVenueSearch {
            seq,
            chat,
            lat,
            lon,
            query: trimmed,
        });
        super::transfers::request_config_if_needed(c);
    } else {
        c.venue_search.loading = false;
        c.pending_venue_search = None;
        c.venue_search.error = Some("Nearby place search is not configured by Telegram".into());
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn resolve_venue_bot(c: &mut TelegramClient, seq: u64, username: String) {
    let req = functions::contacts::ResolveUsername {
        username,
        referer: None,
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::ResolveVenueBot { seq },
    ) {
        c.venue_search.loading = false;
        c.pending_venue_search = None;
        c.venue_search.error = Some(err);
    }
}

pub(crate) fn on_config_updated(c: &mut TelegramClient) {
    let Some(pending) = c.pending_venue_search.as_ref() else {
        return;
    };
    if pending.seq != c.venue_search_seq {
        c.pending_venue_search = None;
        return;
    }
    if let Some(username) = c.venue_search_username.clone() {
        resolve_venue_bot(c, pending.seq, username);
    } else {
        c.pending_venue_search = None;
        c.venue_search.loading = false;
        c.venue_search.error = Some("Nearby place search is not configured by Telegram".into());
    }
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn handle_clear_venue_search(c: &mut TelegramClient) {
    c.venue_search_seq = c.venue_search_seq.wrapping_add(1);
    c.pending_venue_search = None;
    if c.venue_search != crate::VenueSearchState::default() {
        c.venue_search = crate::VenueSearchState::default();
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_venue_bot_resolved(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    // Reject stale or canceled lookups before touching cached bot identity or pending state.
    if seq != c.venue_search_seq {
        return;
    }
    if !c
        .pending_venue_search
        .as_ref()
        .is_some_and(|pending| pending.seq == seq)
    {
        return;
    }
    let Ok(resolved) = types::contacts::ResolvedPeer::from_bytes(body) else {
        c.venue_search.loading = false;
        c.pending_venue_search = None;
        c.venue_search.error = Some("Failed to decode venue search bot".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let bot = match resolved.peer {
        enums::Peer::User(peer_user) => resolved.users.iter().find_map(|u| match u {
            enums::User::User(user) if user.id == peer_user.user_id && user.bot => {
                user.access_hash.map(|access_hash| types::InputUser {
                    user_id: user.id,
                    access_hash,
                })
            }
            _ => None,
        }),
        _ => None,
    };
    let Some(bot) = bot else {
        c.venue_search.loading = false;
        c.pending_venue_search = None;
        c.venue_search.error = Some("Configured venue search peer is not a bot".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let Some(pending) = c.pending_venue_search.take() else {
        return;
    };
    c.venue_bot_user = Some(bot.clone());
    dispatch_inline_venue_query(
        c,
        pending.seq,
        pending.chat,
        bot,
        pending.lat,
        pending.lon,
        pending.query,
    );
}

pub(crate) fn on_venue_bot_resolve_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.venue_search_seq {
        return;
    }
    c.venue_search.loading = false;
    c.pending_venue_search = None;
    c.venue_search.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

fn dispatch_inline_venue_query(
    c: &mut TelegramClient,
    seq: u64,
    chat: ChatId,
    bot: types::InputUser,
    lat: f64,
    lon: f64,
    query: String,
) {
    let Some(peer) = c.input_peer_for(chat) else {
        c.venue_search.loading = false;
        c.venue_search.error = Some("Unable to resolve chat for venue search".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let req = functions::messages::GetInlineBotResults {
        bot: enums::InputUser::InputUser(bot),
        peer,
        geo_point: Some(enums::InputGeoPoint::InputGeoPoint(types::InputGeoPoint {
            lat,
            long: lon,
            accuracy_radius: None,
        })),
        query,
        offset: String::new(),
    };
    if let Err(err) = tracked_rpc(
        &mut c.link,
        &mut c.pending_rpcs,
        &req,
        PendingRpc::SearchVenues { seq },
    ) {
        c.venue_search.loading = false;
        c.venue_search.error = Some(err);
        c.mark_dirty_slices(DirtySlices::MESSAGES);
    }
}

pub(crate) fn on_search_venues_result(c: &mut TelegramClient, seq: u64, body: &[u8]) {
    if seq != c.venue_search_seq {
        return;
    }
    c.venue_search.loading = false;
    let Ok(bot_results) = types::messages::BotResults::from_bytes(body) else {
        c.venue_search.error = Some("Failed to decode nearby venues".into());
        c.mark_dirty_slices(DirtySlices::MESSAGES);
        return;
    };
    let mut results = Vec::new();
    for item in bot_results.results {
        let (fallback_title, fallback_desc, send_message) = match item {
            enums::BotInlineResult::BotInlineResult(r) => (r.title, r.description, r.send_message),
            enums::BotInlineResult::BotInlineMediaResult(r) => {
                (r.title, r.description, r.send_message)
            }
        };
        match send_message {
            enums::BotInlineMessage::MediaVenue(v) => {
                if let enums::GeoPoint::GeoPoint(geo) = v.geo {
                    results.push(VenueSearchResult {
                        title: if v.title.trim().is_empty() {
                            fallback_title.unwrap_or_default()
                        } else {
                            v.title
                        },
                        address: if v.address.trim().is_empty() {
                            fallback_desc.unwrap_or_default()
                        } else {
                            v.address
                        },
                        lat: geo.lat,
                        lon: geo.long,
                        provider: v.provider,
                        venue_id: v.venue_id,
                        venue_type: v.venue_type,
                    });
                }
            }
            enums::BotInlineMessage::MediaGeo(g) => {
                if let enums::GeoPoint::GeoPoint(geo) = g.geo
                    && let Some(title) = fallback_title.filter(|t| !t.trim().is_empty())
                {
                    results.push(VenueSearchResult {
                        title,
                        address: fallback_desc.unwrap_or_default(),
                        lat: geo.lat,
                        lon: geo.long,
                        provider: String::new(),
                        venue_id: String::new(),
                        venue_type: String::new(),
                    });
                }
            }
            _ => {}
        }
    }
    c.venue_search.results = results;
    c.venue_search.error = None;
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_search_venues_error(c: &mut TelegramClient, seq: u64, err: &RpcErrorInfo) {
    if seq != c.venue_search_seq {
        return;
    }
    c.venue_search.loading = false;
    c.venue_search.error = Some(format_rpc_error(err));
    c.mark_dirty_slices(DirtySlices::MESSAGES);
}

pub(crate) fn on_disconnect(c: &mut TelegramClient) {
    c.pending_venue_search = None;
    if c.venue_search.loading {
        c.venue_search.loading = false;
        c.venue_search.error = Some("Disconnected while searching nearby places".into());
    }
}

pub(crate) fn clear_state(c: &mut TelegramClient) {
    c.venue_search = crate::VenueSearchState::default();
    c.venue_search_seq = c.venue_search_seq.wrapping_add(1);
    c.venue_search_username = None;
    c.venue_bot_user = None;
    c.pending_venue_search = None;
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
            if period_secs != LIVE_LOCATION_UNTIL_STOPPED
                && !(MIN_LIVE_LOCATION_SECS..=MAX_LIVE_LOCATION_SECS).contains(&period_secs)
            {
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
    if matches!(action, LiveLocationAction::Stop) {
        // End local access immediately. A failed remote edit must not restart GPS.
        super::device_locations::change(c, chat, message_id, 0);
        if !c.link.is_ready() {
            c.status_banner = Some("Updates stopped on this device. Reconnect and tap Stop again to end the share on Telegram.".into());
            c.mark_dirty_slices(DirtySlices::BANNER);
            return;
        }
    }
    let Some(LiveShare {
        outgoing,
        sent_date,
        period: active_period,
        lat,
        lon,
    }) = find_live_location(c, chat, message_id)
    else {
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
    if c.pending_rpcs.values().any(|rpc| matches!(rpc,
        PendingRpc::EditLiveLocation(edit) if edit.chat == chat && edit.message_id == message_id &&
        (matches!(edit.action, LiveLocationAction::Stop) ||
            (matches!(edit.action, LiveLocationAction::Extend { .. }) && matches!(action, LiveLocationAction::Extend { .. })))
    )) {
        return;
    }
    let (stopped, geo_point, heading, proximity_notification_radius) = match action {
        LiveLocationAction::Extend { period_secs } => {
            if !outgoing
                || !can_extend_live_location(sent_date, active_period, period_secs, now_secs)
                || validate_coordinates(lat, lon).is_err()
            {
                c.status_banner =
                    Some("This live location cannot be extended by that amount.".into());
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
                None,
                None,
            )
        }
        LiveLocationAction::Stop => (
            true,
            enums::InputGeoPoint::Empty(types::InputGeoPointEmpty),
            None,
            None,
        ),
        LiveLocationAction::Update {
            lat,
            lon,
            heading,
            proximity_radius,
        } => {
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
            if let Err(err) =
                validate_proximity_radius(proximity_radius, ProximityValidationMode::AllowClear)
            {
                c.status_banner = Some(err);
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
                proximity_radius,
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
                period: match action {
                    LiveLocationAction::Extend { period_secs } => Some(period_secs),
                    _ => None,
                },
                proximity_notification_radius,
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
    let Ok(updates) = enums::Updates::from_bytes(body) else {
        c.status_banner = Some("Telegram did not confirm the live location change.".into());
        c.mark_dirty_slices(DirtySlices::BANNER);
        return;
    };
    sync::process_updates(c, updates, now_ms);
    apply_confirmed_live_location(c, &pending);
    match pending.action {
        LiveLocationAction::Extend { period_secs } => {
            super::device_locations::change(c, pending.chat, pending.message_id, period_secs);
            c.status_banner = Some(if period_secs == LIVE_LOCATION_UNTIL_STOPPED {
                "Sharing live location until you stop it.".into()
            } else {
                "Live location extended.".into()
            });
        }
        LiveLocationAction::Stop => {
            super::device_locations::change(c, pending.chat, pending.message_id, 0);
            c.status_banner = Some("Live location stopped".into());
        }
        LiveLocationAction::Update {
            proximity_radius: Some(0),
            ..
        } => {
            c.status_banner = Some("Arrival alert cancelled".into());
        }
        LiveLocationAction::Update {
            proximity_radius: Some(r),
            ..
        } => {
            c.status_banner = Some(format!(
                "Arrival alert set to {}",
                crate::format_proximity_radius(r)
            ));
        }
        LiveLocationAction::Update { .. } => {}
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
    if super::slow_mode::reject(c, chat) {
        return;
    }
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
    let pending = if let enums::InputMedia::GeoLive(live) = &req.media
        && let Some(period) = live.period
    {
        PendingRpc::SendLiveLocation {
            chat,
            random_id,
            period,
        }
    } else {
        PendingRpc::SendMedia { chat, random_id }
    };
    c.send_rpc_tracked(&req, pending);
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

struct LiveShare {
    outgoing: bool,
    sent_date: i64,
    period: i32,
    lat: f64,
    lon: f64,
}

fn find_live_location(c: &TelegramClient, chat: ChatId, message_id: i64) -> Option<LiveShare> {
    let msg = c
        .messages
        .get(&chat.stable_key())
        .and_then(|rows| rows.iter().find(|row| row.id == message_id))
        .or_else(|| {
            let view = &c.discussion.as_ref()?.view;
            (view.group_chat == Some(chat)).then_some(())?;
            view.messages.iter().find(|row| row.id == message_id)
        })?;
    let Some(MessageAttachment::GeoLive {
        lat,
        lon,
        period_secs,
        ..
    }) = msg.attachment
    else {
        return None;
    };
    Some(LiveShare {
        outgoing: msg.outgoing,
        sent_date: i64::from(msg.date),
        period: period_secs,
        lat,
        lon,
    })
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
        proximity_radius,
    }) = attachment
    else {
        return;
    };
    match action {
        LiveLocationAction::Extend {
            period_secs: requested,
        } => {
            // A late reply cannot revive a stopped share or shorten a newer extension.
            if *period_secs > 0 {
                *period_secs = (*period_secs).max(requested);
            }
        }
        LiveLocationAction::Stop => {
            *period_secs = 0;
            *proximity_radius = None;
        }
        LiveLocationAction::Update {
            lat: new_lat,
            lon: new_lon,
            proximity_radius: next_radius,
            ..
        } => {
            *lat = new_lat;
            *lon = new_lon;
            if let Some(radius) = next_radius {
                *proximity_radius = (radius > 0).then_some(radius);
            }
        }
    }
}
