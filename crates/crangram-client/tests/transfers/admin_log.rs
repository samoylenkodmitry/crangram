//! Admin event log, moderation event filters, `max_id` pagination, Aggressive Anti-Spam toggle,
//! and false-positive reporting (`G07`) through public client commands.

use std::sync::{Arc, Mutex};

use crangram_client::{AdminLogCategory, AdminLogFilter, ChatId, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            channels::{GetAdminLog, GetFullChannel, ReportAntiSpamFalsePositive, ToggleAntiSpam},
            messages::GetDialogs,
        },
        types,
    },
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_channel(id: i64, access_hash: i64, title: &str, creator: bool) -> enums::Chat {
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
        in_news: false,
        forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        title: title.into(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(120),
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

fn sample_user(id: i64, access_hash: i64, first: &str) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: false,
        contact: false,
        mutual_contact: false,
        deleted: false,
        bot: false,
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
        first_name: Some(first.into()),
        last_name: None,
        username: None,
        phone: None,
        photo: None,
        status: None,
        bot_info_version: None,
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

fn sample_channel_full_reply(
    id: i64,
    access_hash: i64,
    title: &str,
    creator: bool,
    antispam: bool,
) -> Vec<u8> {
    types::messages::ChatFull {
        full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
            can_view_participants: true,
            can_set_username: creator,
            can_set_stickers: false,
            hidden_prehistory: false,
            can_set_location: false,
            has_scheduled: false,
            can_view_stats: false,
            blocked: false,
            can_delete_channel: creator,
            antispam,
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
            id,
            about: String::new(),
            participants_count: Some(120),
            admins_count: Some(2),
            kicked_count: None,
            banned_count: None,
            online_count: None,
            read_inbox_max_id: 1,
            read_outbox_max_id: 1,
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
            bot_info: vec![],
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
            share_theme: None,
        })),
        chats: vec![sample_channel(id, access_hash, title, creator)],
        users: vec![],
    }
    .to_bytes()
}

fn empty_updates_bytes() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_999,
        seq: 1,
    }))
    .to_bytes()
}

fn make_deleted_event(
    id: i64,
    user_id: i64,
    msg_id: i32,
    text: &str,
) -> types::ChannelAdminLogEvent {
    types::ChannelAdminLogEvent {
        id,
        date: 1_700_000_000 + (id as i32),
        user_id,
        action: enums::ChannelAdminLogEventAction::DeleteMessage(
            types::ChannelAdminLogEventActionDeleteMessage {
                message: enums::Message::Message(Box::new(types::Message {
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
                    id: msg_id,
                    from_id: None,
                    from_boosts_applied: None,
                    from_rank: None,
                    peer_id: enums::Peer::Channel(types::PeerChannel { channel_id: 980 }),
                    saved_peer_id: None,
                    fwd_from: None,
                    via_bot_id: None,
                    via_business_bot_id: None,
                    reply_to: None,
                    date: 1_700_000_000,
                    message: text.into(),
                    media: None,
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
                    guestchat_via_from: None,
                    rich_message: None,
                })),
            },
        ),
    }
}

#[test]
fn admin_log_filters_paginates_toggles_antispam_and_reports_false_positive() {
    let log_requests = Arc::new(Mutex::new(Vec::<(String, i64, bool, Vec<i64>)>::new()));
    let antispam_calls = Arc::new(Mutex::new(Vec::<bool>::new()));
    let fp_calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let corrupt_next_antispam = Arc::new(Mutex::new(true));
    let reject_next_fp = Arc::new(Mutex::new(true));

    let lr_dc = Arc::clone(&log_requests);
    let as_dc = Arc::clone(&antispam_calls);
    let fp_dc = Arc::clone(&fp_calls);
    let corr_dc = Arc::clone(&corrupt_next_antispam);
    let rej_dc = Arc::clone(&reject_next_fp);
    const BOT: i64 = 6_000_000_001;
    let mut app = SignedIn::new(move |data| {
        if crangram_tl::api::functions::help::GetAppConfig::from_bytes(data).is_ok() {
            let config = enums::JsonValue::JsonObject(types::JsonObject {
                value: vec![
                    types::JsonObjectValue {
                        key: "telegram_antispam_user_id".into(),
                        value: enums::JsonValue::JsonString(types::JsonString {
                            value: BOT.to_string(),
                        }),
                    },
                    types::JsonObjectValue {
                        key: "telegram_antispam_group_size_min".into(),
                        value: enums::JsonValue::JsonNumber(types::JsonNumber { value: 120.0 }),
                    },
                ],
            });
            return Reply::Result(types::help::AppConfig { hash: 1, config }.to_bytes());
        }
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 980 }),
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
                    messages: vec![],
                    topics: None,
                    chats: vec![sample_channel(980, 98_000, "Mod Log Group", true)],
                    users: vec![sample_user(601, 60_100, "AdminAlice")],
                }))
                .to_bytes(),
            );
        }

        if let Ok(req) = GetFullChannel::from_bytes(data)
            && let enums::InputChannel::InputChannel(ch) = req.channel
            && ch.channel_id == 980
        {
            return Reply::Result(sample_channel_full_reply(
                980,
                98_000,
                "Mod Log Group",
                true,
                false,
            ));
        }

        if let Ok(req) = GetAdminLog::from_bytes(data) {
            let admin_ids: Vec<i64> = req
                .admins
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .filter_map(|u| match u {
                    enums::InputUser::InputUser(iu) => Some(iu.user_id),
                    _ => None,
                })
                .collect();
            lock(&lr_dc).push((
                req.q.clone(),
                req.max_id,
                req.events_filter.is_some(),
                admin_ids,
            ));

            if req.max_id == 0 && req.events_filter.is_none() && req.q.is_empty() {
                // Return a full 50-item page (IDs 1050 down to 1001) so has_more == true.
                let mut events = Vec::with_capacity(50);
                events.push(make_deleted_event(1050, BOT, 777, "Promo link deleted"));
                events.push(make_deleted_event(1049, 601, 776, "Manual deletion"));
                for id in (1001..1049).rev() {
                    events.push(types::ChannelAdminLogEvent {
                        id,
                        date: 1_700_000_000 + (id as i32),
                        user_id: 601,
                        action: enums::ChannelAdminLogEventAction::ChangeTitle(
                            types::ChannelAdminLogEventActionChangeTitle {
                                prev_value: "Old".into(),
                                new_value: format!("Title {id}"),
                            },
                        ),
                    });
                }
                return Reply::Result(
                    types::channels::AdminLogResults {
                        events,
                        chats: vec![],
                        users: vec![
                            sample_user(601, 60_100, "AdminAlice"),
                            sample_user(BOT, 60_200, "Anti-spam"),
                        ],
                    }
                    .to_bytes(),
                );
            }

            if req.max_id == 1001 {
                return Reply::Result(
                    types::channels::AdminLogResults {
                        events: vec![types::ChannelAdminLogEvent {
                            id: 1000,
                            date: 1_700_000_000,
                            user_id: 601,
                            action: enums::ChannelAdminLogEventAction::ToggleAntiSpam(
                                types::ChannelAdminLogEventActionToggleAntiSpam { new_value: true },
                            ),
                        }],
                        chats: vec![],
                        users: vec![sample_user(601, 60_100, "AdminAlice")],
                    }
                    .to_bytes(),
                );
            }

            return Reply::Result(
                types::channels::AdminLogResults {
                    events: vec![make_deleted_event(1050, BOT, 777, "Spam deleted")],
                    chats: vec![],
                    users: vec![sample_user(601, 60_100, "AdminAlice")],
                }
                .to_bytes(),
            );
        }

        if let Ok(req) = ToggleAntiSpam::from_bytes(data) {
            lock(&as_dc).push(req.enabled);
            let mut corrupt = lock(&corr_dc);
            if *corrupt {
                *corrupt = false;
                return Reply::Result(vec![0xde, 0xad, 0xbe, 0xef]);
            }
            return Reply::Result(empty_updates_bytes());
        }

        if let Ok(req) = ReportAntiSpamFalsePositive::from_bytes(data) {
            lock(&fp_dc).push(req.msg_id);
            let mut rej = lock(&rej_dc);
            if *rej {
                *rej = false;
                return Reply::Result(false.to_bytes());
            }
            return Reply::Result(true.to_bytes());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    let chat = ChatId::Channel(980);
    // 1. Open admin log -> loads full 50-event page + metadata (`antispam_enabled == false`).
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: String::new(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        s.loaded && s.events.len() == 50 && s.has_more && s.antispam_user_id == Some(BOT)
    }));
    assert!(!app.client.snapshot_ref().admin_log.antispam_enabled);
    assert!(app.client.snapshot_ref().admin_log.can_manage_antispam);
    assert_eq!(
        app.client.snapshot_ref().admin_log.events[0].deleted_message_id,
        Some(777)
    );

    for msg_id in [776, 999] {
        app.client
            .dispatch(ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id });
        app.client.tick();
        assert!(app.client.snapshot_ref().admin_log.error.is_some());
        assert!(!app.client.snapshot_ref().admin_log.busy);
    }
    assert!(lock(&fp_calls).is_empty());

    let membership = |count| {
        let mut channel = sample_channel(980, 98_000, "Mod Log Group", true);
        if let enums::Chat::Channel(group) = &mut channel {
            group.participants_count = Some(count);
        }
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![channel],
            date: 1_700_001_000,
            seq: 0,
        }
        .to_bytes()
    };
    app.deliver(membership(119));
    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat,
        enabled: true,
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().admin_log.unmet_antispam_minimum(),
        Some(120)
    );
    assert!(lock(&antispam_calls).is_empty());
    app.deliver(membership(120));
    assert_eq!(
        app.client.snapshot_ref().admin_log.unmet_antispam_minimum(),
        None
    );

    // 2. Paginate older events -> verifies exact max_id == 1001 and appends event #1000.
    app.client
        .dispatch(ClientCommand::LoadMoreAdminLog { chat });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        !s.loading_more && s.events.len() == 51 && !s.has_more
    }));
    assert_eq!(
        app.client.snapshot_ref().admin_log.events[50].category,
        AdminLogCategory::AntiSpam
    );

    // 3. Apply category filter + text query + actor filter.
    let mut delete_only = AdminLogFilter {
        join: false,
        leave: false,
        invite: false,
        ban: false,
        unban: false,
        kick: false,
        unkick: false,
        promote: false,
        demote: false,
        info: false,
        settings: false,
        pinned: false,
        edit: false,
        delete: true,
        group_call: false,
        invites: false,
        send: false,
        forums: false,
        sub_extend: false,
        edit_rank: false,
    };
    delete_only.delete = true;
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "spam".into(),
        filter: delete_only,
        admin_ids: vec![BOT],
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        s.loaded && s.events.len() == 1 && s.query == "spam"
    }));
    let reqs = lock(&log_requests);
    assert_eq!(reqs[0], (String::new(), 0, false, vec![]));
    assert_eq!(reqs[1], (String::new(), 1001, false, vec![]));
    assert_eq!(reqs[2], ("spam".into(), 0, true, vec![BOT]));
    drop(reqs);

    // 4. Toggle Anti-Spam: first undecodable Updates preserves false; retry enables true.
    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat,
        enabled: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().admin_log.busy));
    assert!(!app.client.snapshot_ref().admin_log.antispam_enabled);
    assert!(app.client.snapshot_ref().admin_log.error.is_some());

    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat,
        enabled: true,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        !s.busy && s.antispam_enabled
    }));
    assert_eq!(*lock(&antispam_calls), vec![true, true]);

    // 5. Report Anti-Spam False Positive: first false reply fails; retry marks event reported.
    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id: 777 });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().admin_log.busy));
    assert!(!app.client.snapshot_ref().admin_log.events[0].false_positive_reported);
    assert!(app.client.snapshot_ref().admin_log.error.is_some());

    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id: 777 });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().admin_log.busy));
    assert!(app.client.snapshot_ref().admin_log.events[0].false_positive_reported);
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: String::new(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let log = &c.snapshot_ref().admin_log;
        log.loaded && log.query.is_empty() && log.events[0].false_positive_reported
    }));
    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive { chat, msg_id: 777 });
    app.client.tick();
    assert!(!app.client.snapshot_ref().admin_log.busy);
    assert!(app.client.snapshot_ref().admin_log.error.is_some());
    assert_eq!(*lock(&fp_calls), vec![777, 777]);
}

#[test]
fn admin_log_readonly_blocks_antispam_and_busy_guards_duplicate_writes() {
    let mutations = Arc::new(Mutex::new(0usize));
    let mut_dc = Arc::clone(&mutations);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![
                        enums::Dialog::Dialog(Box::new(types::Dialog {
                            pinned: false,
                            unread_mark: false,
                            view_forum_as_messages: false,
                            spam: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 981 }),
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
                        })),
                        enums::Dialog::Dialog(Box::new(types::Dialog {
                            pinned: false,
                            unread_mark: false,
                            view_forum_as_messages: false,
                            spam: false,
                            peer: enums::Peer::Channel(types::PeerChannel { channel_id: 982 }),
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
                        })),
                    ],
                    messages: vec![],
                    topics: None,
                    chats: vec![
                        sample_channel(981, 98_100, "Readonly Log", false),
                        sample_channel(982, 98_200, "Editable Log", true),
                    ],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = GetFullChannel::from_bytes(data)
            && let enums::InputChannel::InputChannel(ch) = req.channel
        {
            let creator = ch.channel_id == 982;
            return Reply::Result(sample_channel_full_reply(
                ch.channel_id,
                ch.access_hash,
                if creator {
                    "Editable Log"
                } else {
                    "Readonly Log"
                },
                creator,
                false,
            ));
        }
        if GetAdminLog::from_bytes(data).is_ok() {
            return Reply::Result(
                types::channels::AdminLogResults {
                    events: vec![],
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if ToggleAntiSpam::from_bytes(data).is_ok()
            || ReportAntiSpamFalsePositive::from_bytes(data).is_ok()
        {
            *lock(&mut_dc) += 1;
            return Reply::Silence;
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.len() >= 2));

    // Read-only channel rejects antispam mutations locally.
    let ro = ChatId::Channel(981);
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat: ro,
        query: String::new(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        s.loaded && s.chat == Some(ro)
    }));
    assert!(!app.client.snapshot_ref().admin_log.can_manage_antispam);

    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat: ro,
        enabled: true,
    });
    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive {
            chat: ro,
            msg_id: 55,
        });
    for _ in 0..3 {
        app.client.tick();
    }
    assert_eq!(*lock(&mutations), 0);
    assert!(app.client.snapshot_ref().admin_log.error.is_some());

    // Editable channel rejects duplicate write while first mutation is in flight.
    let editable = ChatId::Channel(982);
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat: editable,
        query: String::new(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        s.loaded && s.chat == Some(editable) && s.can_manage_antispam
    }));

    // A new channel record can revoke access without closing the log.
    let changed = |chat| {
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![chat],
            date: 1_700_001_000,
            seq: 0,
        }
        .to_bytes()
    };
    app.deliver(changed(sample_channel(981, 98_100, "Readonly Log", false)));
    assert!(app.client.snapshot_ref().admin_log.can_manage_antispam);
    app.deliver(changed(sample_channel(982, 98_200, "Editable Log", false)));
    let log = &app.client.snapshot_ref().admin_log;
    assert!(log.loaded && log.chat == Some(editable));
    assert!(!log.can_manage_antispam);
    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat: editable,
        enabled: true,
    });
    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive {
            chat: editable,
            msg_id: 55,
        });
    app.client.tick();
    assert_eq!(*lock(&mutations), 0);
    app.deliver(changed(sample_channel(982, 98_200, "Editable Log", true)));
    assert!(app.client.snapshot_ref().admin_log.can_manage_antispam);

    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat: editable,
        enabled: true,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().admin_log.busy);
    assert_eq!(*lock(&mutations), 1);

    app.client.dispatch(ClientCommand::SetChannelAntiSpam {
        chat: editable,
        enabled: false,
    });
    app.client
        .dispatch(ClientCommand::ReportAntiSpamFalsePositive {
            chat: editable,
            msg_id: 55,
        });
    for _ in 0..3 {
        app.client.tick();
    }
    assert_eq!(*lock(&mutations), 1);
    assert!(app.client.snapshot_ref().admin_log.error.is_some());
}

#[test]
fn admin_log_generation_guard_ignores_stale_replies_and_errors_and_finishes_current_load() {
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel { channel_id: 985 }),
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
                    messages: vec![],
                    topics: None,
                    chats: vec![sample_channel(985, 98_500, "Race Group", true)],
                    users: vec![sample_user(601, 60_100, "Admin Alice")],
                }))
                .to_bytes(),
            );
        }

        if GetFullChannel::from_bytes(data).is_ok() {
            return Reply::Result(sample_channel_full_reply(
                985,
                98_500,
                "Race Group",
                true,
                false,
            ));
        }

        if let Ok(req) = GetAdminLog::from_bytes(data) {
            match req.q.as_str() {
                "old_pending" | "new_pending" => return Reply::Silence,
                "old_err" => return Reply::Error(400, "STALE_ADMIN_LOG_ERROR".into()),
                "old_ok" => {
                    return Reply::Result(
                        types::channels::AdminLogResults {
                            events: vec![types::ChannelAdminLogEvent {
                                id: 500,
                                date: 1_700_000_000,
                                user_id: 601,
                                action: enums::ChannelAdminLogEventAction::ChangeTitle(
                                    types::ChannelAdminLogEventActionChangeTitle {
                                        prev_value: "A".into(),
                                        new_value: "Stale".into(),
                                    },
                                ),
                            }],
                            chats: vec![],
                            users: vec![sample_user(601, 60_100, "Admin Alice")],
                        }
                        .to_bytes(),
                    );
                }
                "fresh" => {
                    return Reply::Result(
                        types::channels::AdminLogResults {
                            events: vec![types::ChannelAdminLogEvent {
                                id: 900,
                                date: 1_700_000_100,
                                user_id: 601,
                                action: enums::ChannelAdminLogEventAction::ChangeTitle(
                                    types::ChannelAdminLogEventActionChangeTitle {
                                        prev_value: "A".into(),
                                        new_value: "Fresh".into(),
                                    },
                                ),
                            }],
                            chats: vec![],
                            users: vec![sample_user(601, 60_100, "Admin Alice")],
                        }
                        .to_bytes(),
                    );
                }
                _ => {}
            }
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));
    let chat = ChatId::Channel(985);

    // 1. "old_pending" stays in flight while "fresh" replies -> current generation MUST finish loading & set loaded=true!
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "old_pending".into(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "fresh".into(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().admin_log;
        s.loaded && !s.loading && s.query == "fresh"
    }));
    assert_eq!(app.client.snapshot_ref().admin_log.events.len(), 1);
    assert_eq!(app.client.snapshot_ref().admin_log.events[0].id, 900);

    // 2. Stale "old_ok" and "old_err" arriving while "new_pending" is active MUST be ignored without clobbering loading or error!
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "old_ok".into(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "old_err".into(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    app.client.dispatch(ClientCommand::OpenAdminLog {
        chat,
        query: "new_pending".into(),
        filter: AdminLogFilter::all(),
        admin_ids: Vec::new(),
    });
    for _ in 0..8 {
        app.client.tick();
    }
    let snap = &app.client.snapshot_ref().admin_log;
    assert_eq!(snap.query, "new_pending");
    assert!(snap.loading);
    assert!(!snap.loaded);
    assert!(snap.events.is_empty());
    assert!(snap.error.is_none());
}
