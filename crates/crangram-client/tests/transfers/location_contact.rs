//! Contact card, static location, and live location sharing (`M11`) through public client
//! commands against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, ContactShareDraft, LiveLocationAction, LocationShareDraft,
    LocationShareMode, MessageAttachment, VenueShareDraft,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            contacts::ResolveUsername,
            messages::{EditMessage, GetHistory, GetInlineBotResults, SendMedia},
        },
        types,
    },
};
use cranpose_services::unix_time_secs;

use super::support::{Reply, SignedIn, blobs::lock};

fn live_geo_message(
    id: i32,
    out: bool,
    date: i32,
    lat: f64,
    lon: f64,
    period: i32,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned: false,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        guestchat_via_from: None,
        id,
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: if out { 1 } else { 42 },
        })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::User(types::PeerUser { user_id: 42 }),
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date,
        message: String::new(),
        media: Some(enums::MessageMedia::GeoLive(Box::new(
            types::MessageMediaGeoLive {
                geo: enums::GeoPoint::GeoPoint(Box::new(types::GeoPoint {
                    long: lon,
                    lat,
                    access_hash: 99,
                    accuracy_radius: None,
                })),
                heading: None,
                period,
                proximity_notification_radius: None,
            },
        ))),
        reply_markup: None,
        entities: None,
        views: None,
        forwards: None,
        replies: None,
        edit_date: None,
        post_author: None,
        grouped_id: None,
        reactions: None,
        restriction_reason: None,
        ttl_period: None,
        quick_reply_shortcut_id: None,
        effect: None,
        factcheck: None,
        report_delivery_until_date: None,
        paid_message_stars: None,
        suggested_post: None,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }))
}

#[test]
fn contact_and_location_sending_live_updates_and_stop_lifecycle() {
    let sent_media = Arc::new(Mutex::new(Vec::<enums::InputMedia>::new()));
    let edit_calls = Arc::new(Mutex::new(Vec::<(i32, bool, Option<(f64, f64)>)>::new()));
    let fail_next_stop = Arc::new(Mutex::new(true));

    let sent_dc = Arc::clone(&sent_media);
    let edit_dc = Arc::clone(&edit_calls);
    let fail_stop_dc = Arc::clone(&fail_next_stop);

    let mut app = SignedIn::new(move |data| {
        if GetHistory::from_bytes(data).is_ok() {
            let now = unix_time_secs() as i32;
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        live_geo_message(501, true, now - 60, 44.8125, 20.4612, 3_600),
                        live_geo_message(502, false, now - 60, 48.8566, 2.3522, 900),
                        live_geo_message(503, true, now - 7_200, 12.3456, 78.9012, 3_600),
                    ],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = SendMedia::from_bytes(data) {
            let msg_id = 600 + lock(&sent_dc).len() as i32;
            lock(&sent_dc).push(req.media);
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: msg_id,
                    pts: msg_id,
                    pts_count: 1,
                    date: 1_700_000_500 + msg_id,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = EditMessage::from_bytes(data)
            && let Some(enums::InputMedia::GeoLive(live)) = req.media
        {
            let coords = match live.geo_point {
                enums::InputGeoPoint::InputGeoPoint(p) => Some((p.lat, p.long)),
                enums::InputGeoPoint::Empty(_) => None,
            };
            lock(&edit_dc).push((req.id, live.stopped, coords));
            if live.stopped {
                let mut should_fail = lock(&fail_stop_dc);
                if *should_fail {
                    *should_fail = false;
                    return Reply::Error(400, "MESSAGE_NOT_MODIFIED".into());
                }
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_900,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(42);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 3));

    // 1. Validation blocks bad coordinates, out-of-range period, and empty contact fields with zero RPC.
    app.client
        .dispatch(ClientCommand::SendLocation(LocationShareDraft {
            chat,
            lat: 95.0,
            lon: 20.0,
            mode: LocationShareMode::Static,
            reply_to_id: None,
            topic_id: None,
        }));
    app.client
        .dispatch(ClientCommand::SendLocation(LocationShareDraft {
            chat,
            lat: 44.8,
            lon: 20.4,
            mode: LocationShareMode::Live {
                period_secs: 15,
                heading: None,
                proximity_radius: None,
            },
            reply_to_id: None,
            topic_id: None,
        }));
    app.client
        .dispatch(ClientCommand::SendContact(ContactShareDraft {
            chat,
            phone: String::new(),
            first_name: "Alice".into(),
            last_name: String::new(),
            vcard: String::new(),
            reply_to_id: None,
            topic_id: None,
        }));
    for _ in 0..4 {
        app.client.tick();
    }
    assert!(lock(&sent_media).is_empty());

    // 2. Send contact card, static location, and live location.
    app.client
        .dispatch(ClientCommand::SendContact(ContactShareDraft {
            chat,
            phone: "+15551234567".into(),
            first_name: "Grace".into(),
            last_name: "Hopper".into(),
            vcard: "BEGIN:VCARD\nFN:Grace Hopper\nEND:VCARD".into(),
            reply_to_id: Some(501),
            topic_id: None,
        }));
    app.client
        .dispatch(ClientCommand::SendLocation(LocationShareDraft {
            chat,
            lat: 51.5074,
            lon: -0.1278,
            mode: LocationShareMode::Static,
            reply_to_id: None,
            topic_id: None,
        }));
    app.client
        .dispatch(ClientCommand::SendLocation(LocationShareDraft {
            chat,
            lat: 37.7749,
            lon: -122.4194,
            mode: LocationShareMode::Live {
                period_secs: 3_600,
                heading: Some(180),
                proximity_radius: Some(250),
            },
            reply_to_id: None,
            topic_id: None,
        }));
    app.client.tick();
    assert!(app.tick_until(|_| lock(&sent_media).len() == 3));

    let media_items = lock(&sent_media).clone();
    assert!(matches!(
        &media_items[0],
        enums::InputMedia::Contact(c)
            if c.phone_number == "+15551234567"
                && c.first_name == "Grace"
                && c.last_name == "Hopper"
                && c.vcard.contains("BEGIN:VCARD")
    ));
    assert!(matches!(
        &media_items[1],
        enums::InputMedia::GeoPoint(types::InputMediaGeoPoint {
            geo_point: enums::InputGeoPoint::InputGeoPoint(p)
        }) if (p.lat - 51.5074).abs() < 1e-6 && (p.long + 0.1278).abs() < 1e-6
    ));
    assert!(matches!(
        &media_items[2],
        enums::InputMedia::GeoLive(live)
            if !live.stopped
                && live.period == Some(3_600)
                && live.heading == Some(180)
                && live.proximity_notification_radius == Some(250)
    ));

    // 3. Incoming live location (502) and expired outgoing live location (503) cannot be updated or stopped (zero RPC).
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 502,
        action: LiveLocationAction::Stop,
    });
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 503,
        action: LiveLocationAction::Update {
            lat: 12.5,
            lon: 79.0,
            heading: None,
        },
    });
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 503,
        action: LiveLocationAction::Stop,
    });
    for _ in 0..4 {
        app.client.tick();
    }
    assert!(lock(&edit_calls).is_empty());

    // 4. Live coordinate update sends EditMessage(stopped=false) and updates coordinates after confirmation.
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 501,
        action: LiveLocationAction::Update {
            lat: 44.8200,
            lon: 20.4700,
            heading: Some(90),
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive { lat, lon, period_secs })
                        if (lat - 44.8200).abs() < 1e-6
                            && (lon - 20.4700).abs() < 1e-6
                            && period_secs == 3_600
                )
        })
    }));

    // 5. Failed Stop preserves active live state (period_secs stays 3600).
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 501,
        action: LiveLocationAction::Stop,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().status_banner.is_some()));
    let still_live = app
        .client
        .snapshot_ref()
        .active_messages
        .iter()
        .find(|m| m.id == 501)
        .and_then(|m| m.attachment.clone());
    assert!(matches!(
        still_live,
        Some(MessageAttachment::GeoLive {
            period_secs: 3_600,
            ..
        })
    ));

    // 6. Confirmed Stop sends InputGeoPoint::Empty + stopped=true and transitions period_secs -> 0.
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 501,
        action: LiveLocationAction::Stop,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive { period_secs: 0, .. })
                )
        })
    }));

    let edits = lock(&edit_calls).clone();
    assert_eq!(edits.len(), 3);
    assert_eq!(edits[0], (501, false, Some((44.8200, 20.4700))));
    assert_eq!(edits[1], (501, true, None));
    assert_eq!(edits[2], (501, true, None));

    // 7. Repeat Stop on already stopped live location is a no-op.
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        chat,
        message_id: 501,
        action: LiveLocationAction::Stop,
    });
    for _ in 0..4 {
        app.client.tick();
    }
    assert_eq!(lock(&edit_calls).len(), 3);
}

#[test]
fn venue_search_resolves_bot_queries_inline_geo_and_sends_venue() {
    let resolved_names = Arc::new(Mutex::new(Vec::<String>::new()));
    let inline_queries = Arc::new(Mutex::new(Vec::<(String, Option<(f64, f64)>)>::new()));
    let sent_venues = Arc::new(Mutex::new(Vec::<types::InputMediaVenue>::new()));

    let resolved_dc = Arc::clone(&resolved_names);
    let inline_dc = Arc::clone(&inline_queries);
    let venues_dc = Arc::clone(&sent_venues);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = ResolveUsername::from_bytes(data) {
            lock(&resolved_dc).push(req.username);
            let resp = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 777 }),
                chats: vec![],
                users: vec![enums::User::User(Box::new(types::User {
                    self_: false,
                    contact: false,
                    mutual_contact: false,
                    deleted: false,
                    bot: true,
                    bot_chat_history: false,
                    bot_nochats: false,
                    verified: true,
                    restricted: false,
                    min: false,
                    bot_inline_geo: true,
                    support: false,
                    scam: false,
                    apply_min_photo: false,
                    fake: false,
                    bot_attach_menu: false,
                    premium: false,
                    attach_menu_enabled: false,
                    bot_can_edit: false,
                    close_friend: false,
                    stories_hidden: false,
                    stories_unavailable: false,
                    contact_require_premium: false,
                    bot_business: false,
                    bot_has_main_app: false,
                    bot_forum_view: false,
                    bot_forum_can_manage_topics: false,
                    bot_can_manage_bots: false,
                    bot_guestchat: false,
                    bot_guard: false,
                    bot_forum_sidebar: false,
                    id: 777,
                    access_hash: Some(7_770),
                    first_name: Some("Foursquare".into()),
                    last_name: None,
                    username: Some("foursquare".into()),
                    phone: None,
                    photo: None,
                    status: None,
                    bot_info_version: Some(1),
                    restriction_reason: None,
                    bot_inline_placeholder: None,
                    lang_code: None,
                    emoji_status: None,
                    usernames: None,
                    stories_max_id: None,
                    color: None,
                    profile_color: None,
                    bot_active_users: None,
                    bot_verification_icon: None,
                    send_paid_messages_stars: None,
                    linked_community_id: None,
                }))],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetInlineBotResults::from_bytes(data) {
            let coords = match req.geo_point {
                Some(enums::InputGeoPoint::InputGeoPoint(g)) => Some((g.lat, g.long)),
                _ => None,
            };
            lock(&inline_dc).push((req.query, coords));
            let resp = types::messages::BotResults {
                gallery: false,
                query_id: 909,
                next_offset: None,
                switch_pm: None,
                switch_webview: None,
                results: vec![enums::BotInlineResult::BotInlineResult(Box::new(
                    types::BotInlineResult {
                        id: "v-1".into(),
                        r#type: "venue".into(),
                        title: Some("Cafe de Flore".into()),
                        description: Some("172 Bd Saint-Germain".into()),
                        url: None,
                        thumb: None,
                        content: None,
                        send_message: enums::BotInlineMessage::MediaVenue(Box::new(
                            types::BotInlineMessageMediaVenue {
                                geo: enums::GeoPoint::GeoPoint(Box::new(types::GeoPoint {
                                    long: 2.3325,
                                    lat: 48.854,
                                    access_hash: 1,
                                    accuracy_radius: None,
                                })),
                                title: "Cafe de Flore".into(),
                                address: "172 Bd Saint-Germain".into(),
                                provider: "foursquare".into(),
                                venue_id: "flore-1".into(),
                                venue_type: "food/cafe".into(),
                                reply_markup: None,
                            },
                        )),
                    },
                ))],
                cache_time: 60,
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = SendMedia::from_bytes(data)
            && let enums::InputMedia::Venue(venue) = req.media
        {
            lock(&venues_dc).push(*venue);
            return Reply::Result(
                enums::Updates::UpdateShortSentMessage(Box::new(types::UpdateShortSentMessage {
                    out: true,
                    id: 701,
                    pts: 701,
                    pts_count: 1,
                    date: 1_700_000_701,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    let chat = ChatId::User(42);
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    app.client.tick();

    app.client.dispatch(ClientCommand::SearchNearbyVenues {
        chat,
        lat: 48.8566,
        lon: 2.3522,
        query: "coffee".into(),
    });
    assert!(
        app.tick_until(|c| {
            let vs = &c.snapshot_ref().venue_search;
            !vs.loading && (!vs.results.is_empty() || vs.error.is_some())
        }),
        "timed out waiting for venue search: state={:?}, resolved={:?}, inline={:?}",
        app.client.snapshot_ref().venue_search,
        *lock(&resolved_names),
        *lock(&inline_queries)
    );
    assert_eq!(
        app.client.snapshot_ref().venue_search.error,
        None,
        "unexpected venue search error; resolved={:?}, inline={:?}",
        *lock(&resolved_names),
        *lock(&inline_queries)
    );
    assert_eq!(app.client.snapshot_ref().venue_search.results.len(), 1);
    assert_eq!(*lock(&resolved_names), ["foursquare"]);
    let queries = lock(&inline_queries).clone();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].0, "coffee");
    let (qlat, qlon) = queries[0].1.expect("geo_point forwarded");
    assert!((qlat - 48.8566).abs() < 1e-4 && (qlon - 2.3522).abs() < 1e-4);

    let first = app.client.snapshot_ref().venue_search.results[0].clone();
    assert_eq!(first.title, "Cafe de Flore");
    assert_eq!(first.venue_id, "flore-1");

    app.client
        .dispatch(ClientCommand::SendVenue(VenueShareDraft {
            chat,
            lat: first.lat,
            lon: first.lon,
            title: first.title,
            address: first.address,
            provider: first.provider,
            venue_id: first.venue_id,
            venue_type: first.venue_type,
            reply_to_id: None,
            topic_id: None,
        }));
    assert!(app.tick_until(|_| lock(&sent_venues).len() == 1));
    let sent = &lock(&sent_venues)[0];
    assert_eq!(sent.title, "Cafe de Flore");
    assert_eq!(sent.venue_id, "flore-1");
    assert_eq!(sent.provider, "foursquare");

    app.client.dispatch(ClientCommand::ClearVenueSearch);
    app.client.tick();
    assert!(app.client.snapshot_ref().venue_search.results.is_empty());
}
