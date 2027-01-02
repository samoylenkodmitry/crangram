//! Contact card, static location, and live location sharing (`M11`) through public client
//! commands against an in-memory MTProto data center.

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, ContactShareDraft, LiveLocationAction, LocationShareDraft,
    LocationShareMode, MessageAttachment, VenueShareDraft, client::DeviceLocationState,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            contacts::ResolveUsername,
            help::GetConfig,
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
        if crangram_tl::api::functions::messages::GetDialogs::from_bytes(data).is_ok() {
            return Reply::Result(
                types::messages::Dialogs {
                    topics: None,
                    dialogs: vec![],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if GetHistory::from_bytes(data).is_ok() {
            let now = unix_time_secs() as i32;
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![
                        live_geo_message(501, true, now - 60, 44.8125, 20.4612, 3_600),
                        live_geo_message(502, false, now - 60, 48.8566, 2.3522, 900),
                        live_geo_message(503, true, now - 7_200, 12.3456, 78.9012, 3_600),
                        live_geo_message(504, true, now - 60, 45.0, 22.0, 3600),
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
                    date: unix_time_secs() as i32,
                    media: None,
                    entities: None,
                    ttl_period: None,
                }))
                .to_bytes(),
            );
        }
        if crangram_tl::api::functions::messages::GetMessages::from_bytes(data).is_ok() {
            let sent = unix_time_secs() as i32;
            return Reply::Result(
                types::messages::Messages {
                    messages: vec![live_geo_message(602, true, sent, 37.7749, -122.4194, 3600)],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }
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
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.len() == 4));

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
    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 502,
        action: LiveLocationAction::Stop,
    });
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 503,
        action: LiveLocationAction::Update {
            lat: 12.5,
            lon: 79.0,
            heading: None,
            proximity_radius: None,
        },
    });
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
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
        account,
        chat,
        message_id: 501,
        action: LiveLocationAction::Update {
            lat: 44.8200,
            lon: 20.4700,
            heading: Some(90),
            proximity_radius: None,
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive { lat, lon, period_secs, .. })
                        if (lat - 44.8200).abs() < 1e-6
                            && (lon - 20.4700).abs() < 1e-6
                            && period_secs == 3_600
                )
        })
    }));

    // 5. Failed Stop preserves active live state (period_secs stays 3600).
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 501,
        action: LiveLocationAction::Stop,
    });
    app.client.tick();
    assert!(app.tick_until(
        |c| c.device_locations().state(account, chat, 501) == Some(DeviceLocationState::Retry)
    ));
    assert!(
        !app.client
            .device_locations()
            .allows(account, chat, 501, unix_time_secs() as i64)
    );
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
        account,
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
        account,
        chat,
        message_id: 501,
        action: LiveLocationAction::Stop,
    });
    for _ in 0..4 {
        app.client.tick();
    }
    assert_eq!(lock(&edit_calls).len(), 3);
    check_device_permission(&mut app, chat, || lock(&edit_calls).len());
    assert_eq!(lock(&edit_calls).last(), Some(&(602, true, None)));

    // The app closes before an earlier edit receives its reply. A second restart
    // occurs while offline. Neither restart can convert a stop to a GPS receipt.
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 504,
        action: LiveLocationAction::Extend { period_secs: 7200 },
    });
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 504,
        action: LiveLocationAction::Stop,
    });
    app.client = crangram_client::TelegramClient::new();
    assert_eq!(
        app.client.device_locations().state(account, chat, 504),
        Some(DeviceLocationState::Queued)
    );
    assert!(
        !app.client
            .device_locations()
            .allows(account, chat, 504, unix_time_secs() as i64)
    );
    let before = lock(&edit_calls).len();
    app.client = crangram_client::TelegramClient::new();
    assert!(app.tick_until(|c| c.device_locations().state(account, chat, 504).is_none()));
    assert_eq!(&lock(&edit_calls)[before..], &[(504, true, None)]);
}

fn check_device_permission(app: &mut SignedIn, chat: ChatId, count: impl Fn() -> usize) {
    use std::sync::atomic::{AtomicBool, Ordering};

    use cranpose_services::{
        LocationAccuracy, LocationError, LocationFix, LocationPermission, LocationProvider,
        LocationReading, LocationStatus, clear_platform_location, publish_location,
        set_platform_location, unix_time_ms,
    };
    struct Device(AtomicBool);
    impl LocationProvider for Device {
        fn available(&self) -> bool {
            true
        }
        fn permission(&self) -> LocationPermission {
            if self.0.load(Ordering::Acquire) {
                LocationPermission::Granted
            } else {
                LocationPermission::Denied
            }
        }
        fn request_permission(&self) {}
        fn start(&self, _: LocationAccuracy) -> Result<(), LocationError> {
            Ok(())
        }
        fn stop(&self) {}
    }
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            clear_platform_location();
        }
    }

    let account = app
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    let device = Arc::new(Device(AtomicBool::new(true)));
    set_platform_location(device.clone());
    let _restore = Restore;
    let captured_ms = unix_time_ms();
    assert!(
        app.client
            .device_locations()
            .allows(account, chat, 602, (captured_ms / 1000) as i64)
    );
    publish_location(LocationReading {
        status: LocationStatus::Live,
        fix: Some(LocationFix {
            latitude: 44.81,
            longitude: 20.43,
            timestamp_ms: captured_ms,
            heading_deg: Some(90.0),
            horizontal_accuracy_m: None,
            altitude_m: None,
            speed_mps: None,
        }),
    });
    let send = |message_id| ClientCommand::UploadDeviceLocation {
        account,
        chat,
        message_id,
        captured_ms,
    };
    let queued = send(602);
    device.0.store(false, Ordering::Release);
    app.client.dispatch(queued);
    app.client.tick();
    assert_eq!(count(), 3, "permission changed before dispatch");
    device.0.store(true, Ordering::Release);
    app.client.dispatch(send(501));
    app.client.dispatch(send(602));
    app.client.tick();
    assert_eq!(
        count(),
        4,
        "only the locally confirmed message accepts a GPS edit"
    );
    let stop = |owner| ClientCommand::UpdateLiveLocation {
        account: owner,
        chat,
        message_id: 602,
        action: LiveLocationAction::Stop,
    };
    let other = crangram_client::AccountKey::new(account.env, account.user_id + 1);
    app.client.dispatch(stop(other));
    assert!(
        app.client
            .device_locations()
            .allows(account, chat, 602, unix_time_secs() as i64)
    );
    app.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat,
        message_id: 602,
        action: LiveLocationAction::Extend { period_secs: 7200 },
    });
    app.client.dispatch(stop(account));
    app.client.dispatch(stop(account));
    app.client.dispatch(send(602));
    let receipts = app.client.device_locations();
    assert_eq!(
        receipts.state(account, chat, 602),
        Some(DeviceLocationState::Queued)
    );
    assert_eq!(receipts.active(account, unix_time_secs() as i64).count(), 0);
    assert_eq!(receipts.shares(account, unix_time_secs() as i64).count(), 1);
    assert_eq!(receipts.shares(other, unix_time_secs() as i64).count(), 0);
    assert!(app.tick_until(|c| c.device_locations().state(account, chat, 602).is_none()));
    assert_eq!(count(), 6, "one extension followed by one stop");
    assert_eq!(
        app.client.snapshot_ref().status_banner.as_deref(),
        Some("Live location stopped")
    );
}

pub(super) fn config_with_venue_bot(username: Option<&str>) -> Vec<u8> {
    types::Config {
        default_p2p_contacts: false,
        preload_featured_stickers: false,
        revoke_pm_inbox: false,
        blocked_mode: false,
        force_try_ipv6: false,
        fpnv_allowed: false,
        date: 1_700_000_000,
        expires: 1_700_003_600,
        test_mode: false,
        this_dc: 2,
        dc_options: vec![],
        dc_txt_domain_name: String::new(),
        chat_size_max: 200,
        megagroup_size_max: 200_000,
        forwarded_count_max: 100,
        online_update_period_ms: 210_000,
        offline_blur_timeout_ms: 5_000,
        offline_idle_timeout_ms: 30_000,
        online_cloud_timeout_ms: 300_000,
        notify_cloud_delay_ms: 30_000,
        notify_default_delay_ms: 1_500,
        push_chat_period_ms: 60_000,
        push_chat_limit: 2,
        edit_time_limit: 172_800,
        revoke_time_limit: 172_800,
        revoke_pm_time_limit: 172_800,
        rating_e_decay: 2_419_200,
        stickers_recent_limit: 30,
        channels_read_media_period: 604_800,
        tmp_sessions: None,
        call_receive_timeout_ms: 20_000,
        call_ring_timeout_ms: 90_000,
        call_connect_timeout_ms: 30_000,
        call_packet_timeout_ms: 10_000,
        me_url_prefix: "https://t.me/".into(),
        autoupdate_url_prefix: None,
        gif_search_username: None,
        venue_search_username: username.map(str::to_owned),
        img_search_username: None,
        static_maps_provider: None,
        caption_length_max: 1024,
        message_length_max: 4096,
        webfile_dc_id: 2,
        suggested_lang_code: None,
        lang_pack_version: None,
        base_lang_pack_version: None,
        reactions_default: None,
        autologin_token: None,
    }
    .to_bytes()
}

fn tl_user(id: i64, bot: bool, access_hash: Option<i64>, username: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
        mutual_contact: false,
        deleted: false,
        bot,
        bot_chat_history: false,
        bot_nochats: false,
        verified: bot,
        restricted: false,
        min: false,
        bot_inline_geo: bot,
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
        id,
        access_hash,
        first_name: Some(username.to_owned()),
        last_name: None,
        username: Some(username.to_owned()),
        phone: None,
        photo: None,
        status: None,
        bot_info_version: bot.then_some(1),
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
    }))
}

fn sample_bot_results() -> Vec<u8> {
    types::messages::BotResults {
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
    }
    .to_bytes()
}

#[test]
fn venue_search_resolves_configured_bot_queries_inline_geo_and_sends_venue() {
    let resolved_names = Arc::new(Mutex::new(Vec::<String>::new()));
    let inline_queries = Arc::new(Mutex::new(Vec::<(String, Option<(f64, f64)>)>::new()));
    let sent_venues = Arc::new(Mutex::new(Vec::<types::InputMediaVenue>::new()));

    let resolved_dc = Arc::clone(&resolved_names);
    let inline_dc = Arc::clone(&inline_queries);
    let venues_dc = Arc::clone(&sent_venues);

    let mut app = SignedIn::new(move |data| {
        if GetConfig::from_bytes(data).is_ok() {
            return Reply::Result(config_with_venue_bot(Some("@placesbot")));
        }
        if let Ok(req) = ResolveUsername::from_bytes(data) {
            lock(&resolved_dc).push(req.username);
            let resp = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 777 }),
                chats: vec![],
                users: vec![tl_user(777, true, Some(7_770), "placesbot")],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetInlineBotResults::from_bytes(data) {
            let coords = match req.geo_point {
                Some(enums::InputGeoPoint::InputGeoPoint(g)) => Some((g.lat, g.long)),
                _ => None,
            };
            lock(&inline_dc).push((req.query, coords));
            return Reply::Result(sample_bot_results());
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
    assert_eq!(app.client.snapshot_ref().venue_search.error, None);
    assert_eq!(app.client.snapshot_ref().venue_search.results.len(), 1);
    assert_eq!(*lock(&resolved_names), ["placesbot"]);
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
    let cleared = &app.client.snapshot_ref().venue_search;
    assert!(cleared.results.is_empty());
    assert_eq!(cleared.lat, None);
    assert_eq!(cleared.lon, None);
    assert!(cleared.query.is_empty());
}

#[test]
fn venue_search_requires_configured_bot_validates_peer_and_ignores_stale_or_canceled_replies() {
    // 1. When help.getConfig omits venue_search_username, no hardcoded fallback username is resolved.
    let unconfigured_resolves = Arc::new(Mutex::new(Vec::<String>::new()));
    let unconfigured_dc = Arc::clone(&unconfigured_resolves);
    let mut unconfigured = SignedIn::new(move |data| {
        if GetConfig::from_bytes(data).is_ok() {
            return Reply::Result(config_with_venue_bot(None));
        }
        if let Ok(req) = ResolveUsername::from_bytes(data) {
            lock(&unconfigured_dc).push(req.username);
        }
        Reply::Silence
    });
    let chat = ChatId::User(42);
    unconfigured
        .client
        .dispatch(ClientCommand::OpenChat(Some(chat)));
    unconfigured
        .client
        .dispatch(ClientCommand::SearchNearbyVenues {
            chat,
            lat: 48.8566,
            lon: 2.3522,
            query: String::new(),
        });
    assert!(unconfigured.tick_until(|c| c.snapshot_ref().venue_search.error.is_some()));
    assert!(lock(&unconfigured_resolves).is_empty());
    drop(unconfigured);

    // 2. Non-bot or mismatched resolved.peer must never be cached or receive GPS coordinates.
    let leaked_geo = Arc::new(Mutex::new(Vec::<String>::new()));
    let leaked_dc = Arc::clone(&leaked_geo);
    let mut mismatched = SignedIn::new(move |data| {
        if GetConfig::from_bytes(data).is_ok() {
            return Reply::Result(config_with_venue_bot(Some("placesbot")));
        }
        if ResolveUsername::from_bytes(data).is_ok() {
            let resp = types::contacts::ResolvedPeer {
                peer: enums::Peer::User(types::PeerUser { user_id: 777 }),
                chats: vec![],
                // Bot 888 appears first, but resolved.peer points to non-bot user 777.
                users: vec![
                    tl_user(888, true, Some(8_880), "otherbot"),
                    tl_user(777, false, Some(7_770), "human_user"),
                ],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetInlineBotResults::from_bytes(data) {
            lock(&leaked_dc).push(req.query);
        }
        Reply::Silence
    });
    mismatched
        .client
        .dispatch(ClientCommand::OpenChat(Some(chat)));
    mismatched
        .client
        .dispatch(ClientCommand::SearchNearbyVenues {
            chat,
            lat: 48.8566,
            lon: 2.3522,
            query: "secret".into(),
        });
    assert!(mismatched.tick_until(|c| c.snapshot_ref().venue_search.error.is_some()));
    assert!(lock(&leaked_geo).is_empty());
    drop(mismatched);

    // 3. Stale/canceled ResolveUsername replies must not cache the bot or steal a newer search,
    //    and ClearVenueSearch clears coordinates even when query/results/error are empty.
    let resolve_count = Arc::new(Mutex::new(0usize));
    let inline_queries = Arc::new(Mutex::new(Vec::<String>::new()));
    let resolve_dc = Arc::clone(&resolve_count);
    let inline_dc = Arc::clone(&inline_queries);

    let bot_peer_reply = types::contacts::ResolvedPeer {
        peer: enums::Peer::User(types::PeerUser { user_id: 777 }),
        chats: vec![],
        users: vec![tl_user(777, true, Some(7_770), "placesbot")],
    }
    .to_bytes();
    let bot_peer_stale = bot_peer_reply.clone();

    let mut race = SignedIn::new(move |data| {
        if GetConfig::from_bytes(data).is_ok() {
            return Reply::Result(config_with_venue_bot(Some("placesbot")));
        }
        if ResolveUsername::from_bytes(data).is_ok() {
            let mut count = lock(&resolve_dc);
            *count += 1;
            return match *count {
                // Hold the 1st lookup (canceled) and 2nd lookup (superseded by 3rd).
                1 | 2 => Reply::Hold,
                // 3rd lookup triggers flushing the stale 1st held reply first; keep 3rd held briefly.
                3 => Reply::FlushOldestHeldResult(bot_peer_stale.clone()),
                _ => Reply::Result(bot_peer_reply.clone()),
            };
        }
        if let Ok(req) = GetInlineBotResults::from_bytes(data) {
            lock(&inline_dc).push(req.query);
            return Reply::Result(
                types::messages::BotResults {
                    gallery: false,
                    query_id: 910,
                    next_offset: None,
                    switch_pm: None,
                    switch_webview: None,
                    results: vec![],
                    cache_time: 60,
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    race.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    // Wait until config loads cleanly.
    race.client.tick();

    // First lookup: starts ResolveUsername #1 (held), then user clears search before it resolves.
    race.client.dispatch(ClientCommand::SearchNearbyVenues {
        chat,
        lat: 10.0,
        lon: 20.0,
        query: "canceled".into(),
    });
    assert!(race.tick_until(|_| *lock(&resolve_count) == 1));
    race.client.dispatch(ClientCommand::ClearVenueSearch);
    race.client.tick();
    assert_eq!(race.client.snapshot_ref().venue_search.lat, None);
    assert_eq!(race.client.snapshot_ref().venue_search.lon, None);

    // Second lookup (#2 held), immediately superseded by third lookup (#3 flushes #1's stale reply!).
    // Because #1 was canceled and #3 has a newer seq, #1's reply must NOT cache the bot or steal #3.
    race.client.dispatch(ClientCommand::SearchNearbyVenues {
        chat,
        lat: 11.0,
        lon: 21.0,
        query: "superseded".into(),
    });
    assert!(race.tick_until(|_| *lock(&resolve_count) == 2));
    race.client.dispatch(ClientCommand::SearchNearbyVenues {
        chat,
        lat: 12.0,
        lon: 22.0,
        query: "trigger_flush".into(),
    });
    assert!(race.tick_until(|_| *lock(&resolve_count) == 3));
    for _ in 0..8 {
        race.client.tick();
    }
    // Neither the canceled #1 nor superseded #2 nor unflushed #3 should have dispatched inline geo!
    assert!(lock(&inline_queries).is_empty());

    // Fourth lookup (#4) resolves normally because the bot was NOT cached by stale #1.
    race.client.dispatch(ClientCommand::SearchNearbyVenues {
        chat,
        lat: 44.81,
        lon: 20.46,
        query: String::new(),
    });
    assert!(race.tick_until(|c| !c.snapshot_ref().venue_search.loading));
    assert_eq!(*lock(&resolve_count), 4);
    assert_eq!(lock(&inline_queries).as_slice(), [""]);
    // With empty results, empty query, and no error, lat/lon are still present and must clear cleanly.
    assert_eq!(race.client.snapshot_ref().venue_search.lat, Some(44.81));
    assert_eq!(race.client.snapshot_ref().venue_search.lon, Some(20.46));
    race.client.dispatch(ClientCommand::ClearVenueSearch);
    race.client.tick();
    assert_eq!(race.client.snapshot_ref().venue_search.lat, None);
    assert_eq!(race.client.snapshot_ref().venue_search.lon, None);
}
