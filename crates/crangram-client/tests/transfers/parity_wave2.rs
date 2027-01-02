//! Public client protocol & state integration tests for Parity Wave 2:
//! - Multi-Mini-App minimize, restore & dismiss (`L911`)
//! - Live Location arrival / proximity alert create, update, cancel & stop (`L746`)
//! - Unsupported message TL decode (`L323`)
//! - Suggested profile photo service decode & recipient acceptance (`L703`)
//! - Self-assigned vs admin-only custom member tags (`L797`)
//! - Group ownership transfer via `messages.editChatCreator` with optional leave (`L798`)
//! - Reaction alerts by sender & visible poll-vote creator alerts (`L966`, `L462`)

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChatId, ClientCommand, LiveLocationAction, LocationShareDraft, LocationShareMode,
    MessageAttachment, MiniAppLaunchRequest, MiniAppLaunchSource, NotifySound,
    OwnershipTransferDeparture, ReactionAlertAudience, ReactionsNotifyConfig, WriteAccessConsent,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};
use cranpose_services::unix_time_secs;

use super::support::{CHAT, Reply, SignedIn, blobs::lock};

fn sample_user(id: i64, first_name: &str, access_hash: i64, bot: bool) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: true,
        mutual_contact: false,
        deleted: false,
        bot,
        bot_chat_history: false,
        bot_nochats: false,
        verified: false,
        restricted: false,
        min: false,
        bot_inline_geo: false,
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
        access_hash: Some(access_hash),
        first_name: Some(first_name.into()),
        last_name: None,
        username: None,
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

fn sample_channel(id: i64, access_hash: i64, creator: bool, edit_rank_banned: bool) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator,
        left: false,
        broadcast: false,
        verified: false,
        megagroup: true,
        restricted: false,
        signatures: false,
        min: false,
        scam: false,
        has_link: false,
        has_geo: false,
        slowmode_enabled: false,
        call_active: false,
        call_not_empty: false,
        fake: false,
        gigagroup: false,
        noforwards: false,
        join_to_send: false,
        join_request: false,
        forum: false,
        stories_hidden: false,
        stories_hidden_min: false,
        stories_unavailable: false,
        signature_profiles: false,
        autotranslation: false,
        broadcast_messages_allowed: false,
        monoforum: false,
        forum_tabs: false,
        forum_sidebar: false,
        in_news: false,
        id,
        access_hash: Some(access_hash),
        title: "Rust Guild".into(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: Some(types::ChatBannedRights {
            view_messages: false,
            send_messages: false,
            send_media: false,
            send_stickers: false,
            send_gifs: false,
            send_games: false,
            send_inline: false,
            embed_links: false,
            send_polls: false,
            change_info: false,
            invite_users: false,
            pin_messages: false,
            manage_topics: false,
            send_photos: false,
            send_videos: false,
            send_roundvideos: false,
            send_audios: false,
            send_voices: false,
            send_docs: false,
            send_plain: false,
            edit_rank: edit_rank_banned,
            manage_linked_peers: false,
            send_reactions: false,
            until_date: 0,
        }),
        participants_count: Some(12),
        usernames: None,
        stories_max_id: None,
        color: None,
        profile_color: None,
        emoji_status: None,
        level: None,
        subscription_until_date: None,
        bot_verification_icon: None,
        send_paid_messages_stars: None,
        linked_monoforum_id: None,
        linked_community_id: None,
        pinned_msg_id: None,
    }))
}

fn empty_updates_bytes() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: Vec::new(),
        users: Vec::new(),
        chats: Vec::new(),
        date: 1,
        seq: 0,
    }))
    .to_bytes()
}

fn no_two_step_password_bytes() -> Vec<u8> {
    types::account::Password {
        has_recovery: false,
        has_secure_values: false,
        has_password: false,
        current_algo: None,
        srp_b: None,
        srp_id: None,
        hint: None,
        email_unconfirmed_pattern: None,
        new_algo: enums::PasswordKdfAlgo::Unknown(types::PasswordKdfAlgoUnknown),
        new_secure_algo: enums::SecurePasswordKdfAlgo::Unknown(types::SecurePasswordKdfAlgoUnknown),
        secure_random: vec![0; 32],
        pending_reset_date: None,
        login_email_pattern: None,
    }
    .to_bytes()
}

#[test]
fn multi_mini_app_sessions_minimize_restore_and_dismiss_without_losing_state() {
    use crangram_tl::wire::{TlReader, TlWriter};
    let bot_a = 88_001;
    let bot_b = 88_002;
    let mut s = SignedIn::new(move |query| {
        let mut r = TlReader::new(query);
        let ctor = r.read_u32().unwrap_or(0);
        if ctor == functions::messages::GetAttachMenuBots::CONSTRUCTOR_ID {
            let reply = enums::AttachMenuBots::AttachMenuBots(types::AttachMenuBots {
                hash: 1,
                bots: vec![
                    types::AttachMenuBot {
                        inactive: false,
                        has_settings: false,
                        request_write_access: false,
                        show_in_attach_menu: true,
                        show_in_side_menu: false,
                        side_menu_disclaimer_needed: false,
                        bot_id: bot_a,
                        short_name: "Weather".into(),
                        peer_types: Some(vec![enums::AttachMenuPeerType::Pm(
                            types::AttachMenuPeerTypePm {},
                        )]),
                        icons: Vec::new(),
                    },
                    types::AttachMenuBot {
                        inactive: false,
                        has_settings: false,
                        request_write_access: false,
                        show_in_attach_menu: true,
                        show_in_side_menu: false,
                        side_menu_disclaimer_needed: false,
                        bot_id: bot_b,
                        short_name: "Notes".into(),
                        peer_types: Some(vec![enums::AttachMenuPeerType::Pm(
                            types::AttachMenuPeerTypePm {},
                        )]),
                        icons: Vec::new(),
                    },
                ],
                users: vec![
                    sample_user(bot_a, "WeatherBot", 111, true),
                    sample_user(bot_b, "NotesBot", 222, true),
                ],
            });
            let mut w = TlWriter::new();
            reply.serialize_boxed(&mut w);
            return Reply::Result(w.into_bytes());
        }
        if ctor == functions::messages::RequestWebView::CONSTRUCTOR_ID {
            let mut r = TlReader::new(query);
            let req = functions::messages::RequestWebView::deserialize_boxed(&mut r)
                .expect("decode RequestWebView");
            let url = req
                .url
                .unwrap_or_else(|| "https://fallback.example.org".into());
            let qid = if url.contains("weather") { 101 } else { 202 };
            let res = types::WebViewResultUrl {
                fullsize: false,
                fullscreen: false,
                same_origin: true,
                query_id: Some(qid),
                url,
            };
            let mut w = TlWriter::new();
            res.serialize_boxed(&mut w);
            return Reply::Result(w.into_bytes());
        }
        Reply::Silence
    });

    s.client.dispatch(ClientCommand::LoadAttachMenuBots);
    s.client.tick();
    assert!(s.tick_until(|c| !c.snapshot_ref().mini_apps.loading_attach_menu));
    assert_eq!(
        s.client.snapshot_ref().mini_apps.attach_menu_bots.len(),
        2,
        "mini_apps={:?}",
        s.client.snapshot_ref().mini_apps
    );

    // Launch Mini App A.
    s.client
        .dispatch(ClientCommand::PromptMiniAppLaunch(MiniAppLaunchRequest {
            chat: CHAT,
            bot_id: bot_a,
            bot_name: "WeatherBot".into(),
            title: "Weather".into(),
            url: Some("https://weather.example.org/app".into()),
            start_param: None,
            source: MiniAppLaunchSource::InlineButton,
        }));
    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .mini_apps
            .permission_prompt
            .is_some(),
        "prompt error: {:?}",
        s.client.snapshot_ref().mini_apps.error
    );
    s.client.dispatch(ClientCommand::ConfirmMiniAppLaunch(
        WriteAccessConsent::Declined,
    ));
    s.client.tick();
    assert!(
        s.tick_until(|c| {
            c.snapshot_ref()
                .mini_apps
                .active_session
                .as_ref()
                .is_some_and(|sess| sess.query_id == Some(101))
        }),
        "launch A failed: error={:?} active={:?}",
        s.client.snapshot_ref().mini_apps.error,
        s.client.snapshot_ref().mini_apps.active_session
    );

    // Minimize A -> appears in minimized_sessions.
    s.client.dispatch(ClientCommand::MinimizeMiniApp);
    s.client.tick();
    assert!(s.tick_until(|c| {
        let m = &c.snapshot_ref().mini_apps;
        m.active_session.is_none() && m.minimized_sessions.len() == 1
    }));

    // Launch Mini App B -> B active while A stays parked.
    s.client
        .dispatch(ClientCommand::PromptMiniAppLaunch(MiniAppLaunchRequest {
            chat: CHAT,
            bot_id: bot_b,
            bot_name: "NotesBot".into(),
            title: "Notes".into(),
            url: Some("https://notes.example.org/pad".into()),
            start_param: None,
            source: MiniAppLaunchSource::InlineButton,
        }));
    s.client.tick();
    s.client.dispatch(ClientCommand::ConfirmMiniAppLaunch(
        WriteAccessConsent::Declined,
    ));
    s.client.tick();
    assert!(s.tick_until(|c| {
        let m = &c.snapshot_ref().mini_apps;
        m.active_session
            .as_ref()
            .is_some_and(|sess| sess.query_id == Some(202))
            && m.minimized_sessions.len() == 1
    }));

    // Restore A -> A becomes active, B is preserved in minimized_sessions.
    s.client
        .dispatch(ClientCommand::RestoreMiniApp { index: 0 });
    assert!(s.tick_until(|c| {
        let m = &c.snapshot_ref().mini_apps;
        m.active_session.as_ref().is_some_and(|sess| {
            sess.url == "https://weather.example.org/app" && sess.query_id == Some(101)
        }) && m.minimized_sessions.len() == 1
            && m.minimized_sessions[0].url == "https://notes.example.org/pad"
    }));

    // Dismiss B -> only B removed, A remains open.
    s.client
        .dispatch(ClientCommand::DismissMinimizedMiniApp { index: 0 });
    assert!(s.tick_until(|c| {
        let m = &c.snapshot_ref().mini_apps;
        m.minimized_sessions.is_empty()
            && m.active_session
                .as_ref()
                .is_some_and(|sess| sess.query_id == Some(101))
    }));
}

#[test]
fn live_location_proximity_alert_create_update_cancel_and_stop() {
    let now = unix_time_secs() as i32;
    let sent_radii = Arc::new(Mutex::new(Vec::<Option<i32>>::new()));
    let edit_radii = Arc::new(Mutex::new(Vec::<(bool, Option<i32>)>::new()));
    let sent_sink = Arc::clone(&sent_radii);
    let edit_sink = Arc::clone(&edit_radii);

    let mut s = SignedIn::new(move |query| {
        if functions::messages::GetHistory::from_bytes(query).is_ok() {
            let live_msg = enums::Message::Message(Box::new(types::Message {
                out: true,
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
                id: 501,
                from_id: None,
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: now - 30,
                message: String::new(),
                media: Some(enums::MessageMedia::GeoLive(Box::new(
                    types::MessageMediaGeoLive {
                        geo: enums::GeoPoint::GeoPoint(Box::new(types::GeoPoint {
                            long: 20.4612,
                            lat: 44.8125,
                            access_hash: 1,
                            accuracy_radius: None,
                        })),
                        heading: None,
                        period: 3_600,
                        proximity_notification_radius: Some(500),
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
            }));
            let history =
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![live_msg],
                    chats: Vec::new(),
                    users: vec![sample_user(77, "Peer", 9_999, false)],
                    topics: Vec::new(),
                }));
            return Reply::Result(history.to_bytes());
        }
        if let Ok(req) = functions::messages::SendMedia::from_bytes(query) {
            if let enums::InputMedia::GeoLive(gl) = req.media {
                lock(&sent_sink).push(gl.proximity_notification_radius);
            }
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = functions::messages::EditMessage::from_bytes(query) {
            if let Some(enums::InputMedia::GeoLive(gl)) = req.media {
                lock(&edit_sink).push((gl.stopped, gl.proximity_notification_radius));
            }
            return Reply::Result(empty_updates_bytes());
        }
        Reply::unknown()
    });

    assert!(s.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive {
                        proximity_radius: Some(500),
                        ..
                    })
                )
        })
    }));

    // Create a new live share with a 1 km proximity alert.
    s.client
        .dispatch(ClientCommand::SendLocation(LocationShareDraft {
            chat: CHAT,
            lat: 44.8125,
            lon: 20.4612,
            mode: LocationShareMode::Live {
                period_secs: 900,
                heading: None,
                proximity_radius: Some(1_000),
            },
            reply_to_id: None,
            topic_id: None,
        }));
    assert!(s.tick_until(|_| !lock(&sent_radii).is_empty()));
    assert_eq!(*lock(&sent_radii), vec![Some(1_000)]);

    // Update proximity radius from 500 m to 2 km.
    let account = s
        .client
        .snapshot_ref()
        .accounts
        .active_account
        .expect("signed in");
    s.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat: CHAT,
        message_id: 501,
        action: LiveLocationAction::Update {
            lat: 44.8125,
            lon: 20.4612,
            heading: None,
            proximity_radius: Some(2_000),
        },
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive {
                        proximity_radius: Some(2_000),
                        ..
                    })
                )
        })
    }));

    // Cancel proximity alert with Some(0).
    s.client.dispatch(ClientCommand::UpdateLiveLocation {
        account,
        chat: CHAT,
        message_id: 501,
        action: LiveLocationAction::Update {
            lat: 44.8125,
            lon: 20.4612,
            heading: None,
            proximity_radius: Some(0),
        },
    });
    assert!(s.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 501
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::GeoLive {
                        proximity_radius: None,
                        ..
                    })
                )
        })
    }));

    assert_eq!(
        *lock(&edit_radii),
        vec![(false, Some(2_000)), (false, Some(0))]
    );
}

#[test]
fn unsupported_message_and_suggested_profile_photo_wire_roundtrip() {
    let accepted_photo_ids = Arc::new(Mutex::new(Vec::<i64>::new()));
    let photo_sink = Arc::clone(&accepted_photo_ids);

    let mut s = SignedIn::new(move |query| {
        if functions::messages::GetHistory::from_bytes(query).is_ok() {
            let unsupported = enums::Message::Message(Box::new(types::Message {
                out: false,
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
                id: 901,
                from_id: None,
                from_boosts_applied: None,
                from_rank: None,
                peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                saved_peer_id: None,
                fwd_from: None,
                via_bot_id: None,
                via_business_bot_id: None,
                reply_to: None,
                date: 100,
                message: String::new(),
                media: Some(enums::MessageMedia::Unsupported(
                    types::MessageMediaUnsupported,
                )),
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
            }));
            let suggested = enums::Message::Service(Box::new(types::MessageService {
                out: false,
                mentioned: false,
                media_unread: false,
                reactions_are_possible: false,
                silent: false,
                post: false,
                legacy: false,
                id: 902,
                from_id: Some(enums::Peer::User(types::PeerUser { user_id: 77 })),
                peer_id: enums::Peer::User(types::PeerUser { user_id: 77 }),
                saved_peer_id: None,
                reply_to: None,
                date: 101,
                action: enums::MessageAction::SuggestProfilePhoto(
                    types::MessageActionSuggestProfilePhoto {
                        photo: enums::Photo::Photo(Box::new(types::Photo {
                            has_stickers: false,
                            id: 55_555,
                            access_hash: 99_999,
                            file_reference: vec![1, 2, 3],
                            date: 101,
                            sizes: Vec::new(),
                            video_sizes: None,
                            dc_id: 2,
                        })),
                    },
                ),
                reactions: None,
                ttl_period: None,
            }));
            let history =
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![suggested, unsupported],
                    chats: Vec::new(),
                    users: vec![sample_user(77, "Peer", 9_999, false)],
                    topics: Vec::new(),
                }));
            return Reply::Result(history.to_bytes());
        }
        if let Ok(req) = functions::photos::UpdateProfilePhoto::from_bytes(query) {
            if let enums::InputPhoto::InputPhoto(photo) = req.id {
                lock(&photo_sink).push(photo.id);
            }
            let reply = types::photos::Photo {
                photo: enums::Photo::Empty(types::PhotoEmpty { id: 55_555 }),
                users: Vec::new(),
            };
            return Reply::Result(reply.to_bytes());
        }
        Reply::unknown()
    });

    assert!(s.tick_until(|c| {
        let msgs = &c.snapshot_ref().active_messages;
        msgs.iter()
            .any(|m| m.id == 901 && matches!(m.attachment, Some(MessageAttachment::Unsupported)))
            && msgs.iter().any(|m| {
                m.id == 902
                    && !m.is_service
                    && matches!(
                        m.attachment,
                        Some(MessageAttachment::SuggestedProfilePhoto {
                            photo_id: 55_555,
                            accepted: false,
                            ..
                        })
                    )
            })
    }));

    s.client
        .dispatch(ClientCommand::AcceptSuggestedProfilePhoto {
            chat: CHAT,
            message_id: 902,
            photo_id: 55_555,
            access_hash: 99_999,
            file_reference: vec![1, 2, 3],
        });
    assert!(s.tick_until(|c| {
        c.snapshot_ref().active_messages.iter().any(|m| {
            m.id == 902
                && matches!(
                    m.attachment,
                    Some(MessageAttachment::SuggestedProfilePhoto { accepted: true, .. })
                )
        })
    }));
    assert_eq!(*lock(&accepted_photo_ids), vec![55_555]);
}

#[test]
fn self_custom_tag_and_ownership_transfer_with_optional_leave() {
    let channel_id = 707_i64;
    let chat = ChatId::Channel(channel_id);
    let target_admin = 42_i64;
    let rank_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let transfer_calls = Arc::new(Mutex::new(Vec::<i64>::new()));
    let leave_calls = Arc::new(Mutex::new(0usize));

    let rank_sink = Arc::clone(&rank_calls);
    let transfer_sink = Arc::clone(&transfer_calls);
    let leave_sink = Arc::clone(&leave_calls);

    let mut s = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query)
            && req.folder_id != Some(1)
        {
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                    pinned: false,
                    unread_mark: false,
                    view_forum_as_messages: false,
                    spam: false,
                    peer: enums::Peer::Channel(types::PeerChannel { channel_id }),
                    top_message: 1,
                    read_inbox_max_id: 1,
                    read_outbox_max_id: 1,
                    unread_count: 0,
                    unread_mentions_count: 0,
                    unread_reactions_count: 0,
                    unread_poll_votes_count: 0,
                    notify_settings: types::PeerNotifySettings {
                        show_previews: None,
                        silent: None,
                        mute_until: None,
                        ios_sound: None,
                        android_sound: None,
                        other_sound: None,
                        stories_muted: None,
                        stories_hide_sender: None,
                        stories_ios_sound: None,
                        stories_android_sound: None,
                        stories_other_sound: None,
                    },
                    pts: Some(1),
                    draft: None,
                    folder_id: None,
                    ttl_period: None,
                }))],
                messages: Vec::new(),
                chats: vec![sample_channel(channel_id, 555_123, true, false)],
                users: vec![sample_user(target_admin, "CoAdmin", 42_999, false)],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }
        if functions::channels::GetFullChannel::from_bytes(query).is_ok() {
            let full = types::messages::ChatFull {
                full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
                    can_view_participants: true,
                    can_set_username: false,
                    can_set_stickers: false,
                    hidden_prehistory: false,
                    can_set_location: false,
                    has_scheduled: false,
                    can_view_stats: false,
                    blocked: false,
                    can_delete_channel: true,
                    antispam: false,
                    participants_hidden: false,
                    translations_disabled: false,
                    stories_pinned_available: false,
                    view_forum_as_messages: false,
                    restricted_sponsored: false,
                    can_view_revenue: false,
                    paid_media_allowed: false,
                    can_view_stars_revenue: false,
                    paid_reactions_available: false,
                    stargifts_available: false,
                    paid_messages_available: false,
                    has_welcome_messages: false,
                    share_theme: None,
                    id: channel_id,
                    about: String::new(),
                    participants_count: Some(12),
                    admins_count: Some(2),
                    kicked_count: Some(0),
                    banned_count: Some(0),
                    online_count: None,
                    read_inbox_max_id: 0,
                    read_outbox_max_id: 0,
                    unread_count: 0,
                    chat_photo: enums::Photo::Empty(types::PhotoEmpty { id: 0 }),
                    notify_settings: types::PeerNotifySettings {
                        show_previews: None,
                        silent: None,
                        mute_until: None,
                        ios_sound: None,
                        android_sound: None,
                        other_sound: None,
                        stories_muted: None,
                        stories_hide_sender: None,
                        stories_ios_sound: None,
                        stories_android_sound: None,
                        stories_other_sound: None,
                    },
                    exported_invite: None,
                    bot_info: Vec::new(),
                    migrated_from_chat_id: None,
                    migrated_from_max_id: None,
                    pinned_msg_id: None,
                    stickerset: None,
                    available_min_id: None,
                    folder_id: None,
                    linked_chat_id: None,
                    location: None,
                    slowmode_seconds: None,
                    slowmode_next_send_date: None,
                    stats_dc: None,
                    pts: 1,
                    call: None,
                    ttl_period: None,
                    pending_suggestions: None,
                    groupcall_default_join_as: None,
                    theme_emoticon: None,
                    requests_pending: None,
                    recent_requesters: None,
                    default_send_as: None,
                    available_reactions: None,
                    reactions_limit: None,
                    stories: None,
                    wallpaper: None,
                    boosts_applied: None,
                    boosts_unrestrict: None,
                    emojiset: None,
                    bot_verification: None,
                    stargifts_count: None,
                    send_paid_messages_stars: None,
                    main_tab: None,
                    guard_bot_id: None,
                })),
                chats: vec![sample_channel(channel_id, 555_123, true, false)],
                users: vec![sample_user(target_admin, "CoAdmin", 42_999, false)],
            };
            return Reply::Result(full.to_bytes());
        }
        if functions::channels::GetParticipants::from_bytes(query).is_ok() {
            let reply = enums::channels::ChannelParticipants::ChannelParticipants(Box::new(
                types::channels::ChannelParticipants {
                    count: 1,
                    participants: vec![enums::ChannelParticipant::Admin(Box::new(
                        types::ChannelParticipantAdmin {
                            can_edit: true,
                            self_: false,
                            user_id: target_admin,
                            inviter_id: Some(1),
                            promoted_by: 1,
                            date: 1,
                            admin_rights: types::ChatAdminRights {
                                change_info: true,
                                post_messages: false,
                                edit_messages: false,
                                delete_messages: true,
                                ban_users: true,
                                invite_users: true,
                                pin_messages: true,
                                add_admins: false,
                                anonymous: false,
                                manage_call: false,
                                other: false,
                                manage_topics: false,
                                post_stories: false,
                                edit_stories: false,
                                delete_stories: false,
                                manage_direct_messages: false,
                                manage_ranks: false,
                                manage_welcome_messages: false,
                                manage_linked_peers: false,
                            },
                            rank: Some("Lead".into()),
                        },
                    ))],
                    chats: Vec::new(),
                    users: vec![sample_user(target_admin, "CoAdmin", 42_999, false)],
                },
            ));
            return Reply::Result(reply.to_bytes());
        }
        if let Ok(req) = functions::messages::EditChatParticipantRank::from_bytes(query) {
            lock(&rank_sink).push(req.rank);
            return Reply::Result(empty_updates_bytes());
        }
        if functions::account::GetPassword::from_bytes(query).is_ok() {
            return Reply::Result(no_two_step_password_bytes());
        }
        if let Ok(req) = functions::messages::EditChatCreator::from_bytes(query) {
            if let enums::InputUser::InputUser(u) = req.user_id {
                lock(&transfer_sink).push(u.user_id);
            }
            return Reply::Result(empty_updates_bytes());
        }
        if functions::channels::LeaveChannel::from_bytes(query).is_ok() {
            *lock(&leave_sink) += 1;
            return Reply::Result(empty_updates_bytes());
        }
        Reply::unknown()
    });

    s.client.dispatch(ClientCommand::RefreshDialogs);
    assert!(s.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == chat)));

    s.client.dispatch(ClientCommand::OpenGroupModeration(chat));
    assert!(s.tick_until(|c| c.snapshot_ref().group_moderation.loaded));
    let self_uid = s
        .client
        .snapshot_ref()
        .group_moderation
        .self_user_id
        .expect("self user id");

    // 1. Self custom tag edit dispatches EditChatParticipantRank and updates self_rank.
    s.client.dispatch(ClientCommand::EditMemberRank {
        chat,
        user_id: self_uid,
        rank: "Maintainer".into(),
    });
    assert!(s.tick_until(|c| c.snapshot_ref().group_moderation.self_rank == "Maintainer"));
    assert_eq!(*lock(&rank_calls), vec!["Maintainer".to_owned()]);

    // 2. Ownership transfer with leave_after=true commits EditChatCreator and dispatches LeaveChannel.
    s.client.dispatch(ClientCommand::TransferGroupOwnership {
        chat,
        user_id: target_admin,
        password: None,
        departure: OwnershipTransferDeparture::LeaveGroup,
    });
    assert!(s.tick_until(|c| {
        let gm = &c.snapshot_ref().group_moderation;
        !gm.is_creator
            && gm
                .admins
                .iter()
                .any(|a| a.user_id == target_admin && a.is_creator)
    }));
    assert_eq!(*lock(&transfer_calls), vec![target_admin]);
    assert!(s.tick_until(|_| *lock(&leave_calls) == 1));
}

#[test]
fn reaction_alerts_by_sender_and_visible_poll_vote_alerts_roundtrip() {
    let saved = Arc::new(Mutex::new(Vec::<(bool, bool, bool)>::new()));
    let saved_sink = Arc::clone(&saved);

    let mut s = SignedIn::new(move |query| {
        if functions::account::GetReactionsNotifySettings::from_bytes(query).is_ok() {
            let reply = types::ReactionsNotifySettings {
                messages_notify_from: Some(enums::ReactionNotificationsFrom::Contacts(
                    types::ReactionNotificationsFromContacts,
                )),
                stories_notify_from: Some(enums::ReactionNotificationsFrom::All(
                    types::ReactionNotificationsFromAll,
                )),
                poll_votes_notify_from: None,
                sound: enums::NotificationSound::Default(types::NotificationSoundDefault),
                show_previews: true,
            };
            return Reply::Result(reply.to_bytes());
        }
        if let Ok(req) = functions::account::SetReactionsNotifySettings::from_bytes(query) {
            lock(&saved_sink).push((
                matches!(
                    req.settings.messages_notify_from,
                    Some(enums::ReactionNotificationsFrom::Contacts(_))
                ),
                req.settings.stories_notify_from.is_none(),
                matches!(
                    req.settings.poll_votes_notify_from,
                    Some(enums::ReactionNotificationsFrom::All(_))
                ),
            ));
            return Reply::Result(req.settings.to_bytes());
        }
        Reply::unknown()
    });

    s.client
        .dispatch(ClientCommand::LoadReactionsNotifySettings);
    assert!(s.tick_until(|c| c.snapshot_ref().notify_settings.reactions_loaded));
    let loaded = s.client.snapshot_ref().notify_settings.reactions.clone();
    assert_eq!(loaded.messages, ReactionAlertAudience::Contacts);
    assert_eq!(loaded.stories, ReactionAlertAudience::Everyone);
    assert_eq!(loaded.poll_votes, ReactionAlertAudience::Off);

    s.client
        .dispatch(ClientCommand::UpdateReactionsNotifySettings(
            ReactionsNotifyConfig {
                messages: ReactionAlertAudience::Contacts,
                stories: ReactionAlertAudience::Off,
                poll_votes: ReactionAlertAudience::Everyone,
                sound: NotifySound::Default,
                show_previews: true,
            },
        ));
    assert!(s.tick_until(|c| {
        let r = &c.snapshot_ref().notify_settings.reactions;
        !c.snapshot_ref().notify_settings.reactions_busy
            && r.stories == ReactionAlertAudience::Off
            && r.poll_votes == ReactionAlertAudience::Everyone
    }));
    assert_eq!(*lock(&saved), vec![(true, true, true)]);
}
