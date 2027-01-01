//! Exercises topic-scoped pinned message paging, real Telegram permissions,
//! multi-chunk unpin-all, server-error rollback, and local banner dismissal.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{ChatId, ClientCommand, MessagePinAction, SearchPhase};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{
        enums,
        functions::{
            messages::{GetDialogs, GetHistory, Search, UnpinAllMessages, UpdatePinnedMessage},
            users::GetFullUser,
        },
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, calls};

fn text_message(peer: enums::Peer, id: i32, text: &str, pinned: bool) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
        mentioned: false,
        media_unread: false,
        silent: false,
        post: false,
        from_scheduled: false,
        legacy: false,
        edit_hide: false,
        pinned,
        noforwards: false,
        invert_media: false,
        offline: false,
        video_processing_pending: false,
        paid_suggested_post_stars: false,
        paid_suggested_post_ton: false,
        id,
        from_id: None,
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_000 + id,
        message: text.to_owned(),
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
    }))
}

fn user_peer(user_id: i64) -> enums::Peer {
    enums::Peer::User(types::PeerUser { user_id })
}

fn pinned_slice(count: i32, rows: &[(i32, &str)]) -> Reply {
    let messages = rows
        .iter()
        .map(|&(id, text)| text_message(user_peer(77), id, text, true))
        .collect();
    Reply::Result(
        types::messages::MessagesSlice {
            inexact: false,
            count,
            next_rate: None,
            offset_id_offset: None,
            search_flood: None,
            messages,
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn history_messages(rows: &[(i32, &str, bool)]) -> Reply {
    let messages = rows
        .iter()
        .map(|&(id, text, pinned)| text_message(user_peer(77), id, text, pinned))
        .collect();
    Reply::Result(
        types::messages::Messages {
            messages,
            topics: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn affected_history(pts: i32, offset: i32) -> Reply {
    Reply::Result(
        types::messages::AffectedHistory {
            pts,
            pts_count: 1,
            offset,
        }
        .to_bytes(),
    )
}

fn boxed_updates(updates: Vec<enums::Update>) -> Vec<u8> {
    let mut wire = TlWriter::new();
    enums::Updates::Updates(Box::new(types::Updates {
        updates,
        users: vec![],
        chats: vec![],
        date: 1_700_000_500,
        seq: 1,
    }))
    .serialize_boxed(&mut wire);
    wire.into_bytes()
}

fn empty_notify_settings() -> types::PeerNotifySettings {
    types::PeerNotifySettings {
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
    }
}

fn channel_dialog(channel_id: i64) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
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
        notify_settings: empty_notify_settings(),
        pts: Some(1),
        draft: None,
        folder_id: None,
        ttl_period: None,
    }))
}

#[test]
fn giveaway_setup_uses_admin_status_without_requiring_promotion_rights() {
    use crangram_client::updates::extract_chat_record;

    let can_manage = |chat: &enums::Chat| {
        extract_chat_record(chat)
            .expect("channel")
            .can_manage_giveaways
    };
    for broadcast in [false, true] {
        let mut chat = channel_record(723, broadcast, !broadcast, false, true, false);
        assert!(can_manage(&chat));
        if let enums::Chat::Channel(ch) = &mut chat {
            ch.min = true;
        }
        assert!(!can_manage(&chat));
        if let enums::Chat::Channel(ch) = &mut chat {
            ch.min = false;
            ch.left = true;
        }
        assert!(!can_manage(&chat));
        let member = channel_record(723, broadcast, !broadcast, false, false, false);
        assert!(!can_manage(&member));
    }
}

fn channel_record(
    id: i64,
    broadcast: bool,
    megagroup: bool,
    creator: bool,
    admin_pin: bool,
    default_ban_pin: bool,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator,
        left: false,
        broadcast,
        verified: false,
        megagroup,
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
        access_hash: Some(900 + id),
        title: format!("Channel {id}"),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: admin_pin.then_some(types::ChatAdminRights {
            change_info: false,
            post_messages: broadcast,
            edit_messages: false,
            delete_messages: false,
            ban_users: false,
            invite_users: false,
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
            manage_linked_peers: false,
            manage_welcome_messages: false,
        }),
        banned_rights: None,
        default_banned_rights: default_ban_pin.then_some(types::ChatBannedRights {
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
            pin_messages: true,
            manage_topics: false,
            send_photos: false,
            send_videos: false,
            send_roundvideos: false,
            send_audios: false,
            send_voices: false,
            send_docs: false,
            send_plain: false,
            edit_rank: false,
            send_reactions: false,
            manage_linked_peers: false,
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

#[test]
fn pinned_list_pages_deduplicates_and_recovers_after_failure() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    let mut app = SignedIn::new(move |data| {
        let Ok(req) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if !matches!(
            req.filter,
            enums::MessagesFilter::InputMessagesFilterPinned(_)
        ) {
            return Reply::Silence;
        }
        let n = seen.fetch_add(1, Ordering::SeqCst);
        match (n, req.offset_id) {
            (0, 0) => Reply::Error(500, "INTERNAL".to_owned()),
            (1, 0) => pinned_slice(3, &[(30, "Third pin"), (20, "Second pin")]),
            (2, 20) => pinned_slice(3, &[(20, "Second pin"), (10, "First pin")]),
            other => panic!("unexpected pinned search request {other:?}"),
        }
    });

    assert!(
        app.tick_until(|client| { client.snapshot_ref().pinned_list.phase == SearchPhase::Failed })
    );
    assert!(app.client.snapshot_ref().pinned_messages.is_empty());
    assert!(app.client.snapshot_ref().pinned_list.error.is_some());

    app.client
        .dispatch(ClientCommand::RefreshPinnedMessages { chat: CHAT });
    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_list.phase == SearchPhase::Ready
            && client.snapshot_ref().pinned_messages.len() == 2
    }));
    let snap = app.client.snapshot_ref();
    assert_eq!(snap.pinned_list.total_count, 3);
    assert_eq!(
        snap.pinned_list.next_offset.map(core::num::NonZeroI32::get),
        Some(20)
    );
    assert!(snap.pinned_list.error.is_none());

    app.client
        .dispatch(ClientCommand::LoadOlderPinnedMessages { chat: CHAT });
    assert!(app.tick_until(|client| { client.snapshot_ref().pinned_messages.len() == 3 }));
    let snap = app.client.snapshot_ref();
    let ids: Vec<i64> = snap.pinned_messages.iter().map(|m| m.message_id).collect();
    assert_eq!(ids, [30, 20, 10]);
    assert_eq!(snap.pinned_list.total_count, 3);
    assert_eq!(snap.pinned_list.next_offset, None);
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
}

#[test]
fn pinned_list_scopes_separately_per_forum_topic() {
    let mut app = SignedIn::new(move |data| {
        let Ok(req) = Search::from_bytes(data) else {
            return Reply::Silence;
        };
        if !matches!(
            req.filter,
            enums::MessagesFilter::InputMessagesFilterPinned(_)
        ) {
            return Reply::Silence;
        }
        match req.top_msg_id {
            None => pinned_slice(1, &[(100, "Parent pin")]),
            Some(42) => pinned_slice(2, &[(420, "Topic pin 2"), (410, "Topic pin 1")]),
            other => panic!("unexpected topic scope {other:?}"),
        }
    });

    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_messages.len() == 1
            && client.snapshot_ref().pinned_messages[0].message_id == 100
    }));

    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: Some(42),
    });
    assert!(app.tick_until(|client| {
        let ids: Vec<i64> = client
            .snapshot_ref()
            .pinned_messages
            .iter()
            .map(|m| m.message_id)
            .collect();
        ids == [420, 410]
    }));

    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: CHAT,
        topic_id: None,
    });
    assert!(app.tick_until(|client| {
        let ids: Vec<i64> = client
            .snapshot_ref()
            .pinned_messages
            .iter()
            .map(|m| m.message_id)
            .collect();
        ids == [100]
    }));
}

#[test]
fn local_banner_dismissal_stays_local_and_reappears_on_newer_pin() {
    let pin_mutations = Arc::new(AtomicUsize::new(0));
    let mutations = Arc::clone(&pin_mutations);
    let mut app = SignedIn::new(move |data| {
        if calls::<UpdatePinnedMessage>(data) {
            mutations.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(boxed_updates(vec![enums::Update::PinnedMessages(
                Box::new(types::UpdatePinnedMessages {
                    pinned: true,
                    peer: user_peer(77),
                    messages: vec![45],
                    pts: 10,
                    pts_count: 1,
                }),
            )]));
        }
        if calls::<UnpinAllMessages>(data) {
            mutations.fetch_add(1, Ordering::SeqCst);
            return affected_history(10, 0);
        }
        if calls::<GetHistory>(data) {
            return history_messages(&[
                (45, "Brand new pin", false),
                (30, "Current top pin", true),
                (20, "Older pin", true),
            ]);
        }
        if let Ok(req) = Search::from_bytes(data)
            && matches!(
                req.filter,
                enums::MessagesFilter::InputMessagesFilterPinned(_)
            )
        {
            return pinned_slice(2, &[(30, "Current top pin"), (20, "Older pin")]);
        }
        Reply::Silence
    });

    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_messages.len() == 2
            && client.snapshot_ref().active_messages.len() == 3
    }));
    assert!(!app.client.snapshot_ref().pinned_list.banner_dismissed);

    app.client
        .dispatch(ClientCommand::DismissPinnedBanner { chat: CHAT });
    app.client.tick();
    assert!(app.client.snapshot_ref().pinned_list.banner_dismissed);
    assert_eq!(app.client.snapshot_ref().pinned_messages.len(), 2);
    assert_eq!(pin_mutations.load(Ordering::SeqCst), 0);

    app.client
        .dispatch(ClientCommand::RestorePinnedBanner { chat: CHAT });
    app.client.tick();
    assert!(!app.client.snapshot_ref().pinned_list.banner_dismissed);
    assert_eq!(pin_mutations.load(Ordering::SeqCst), 0);

    app.client
        .dispatch(ClientCommand::DismissPinnedBanner { chat: CHAT });
    app.client.tick();
    assert!(app.client.snapshot_ref().pinned_list.banner_dismissed);

    app.client.dispatch(ClientCommand::UpdateMessagePin {
        chat: CHAT,
        message_id: 45,
        action: MessagePinAction::Pin,
    });
    assert!(app.tick_until(|client| {
        client
            .snapshot_ref()
            .pinned_messages
            .first()
            .is_some_and(|item| item.message_id == 45)
    }));
    assert!(!app.client.snapshot_ref().pinned_list.banner_dismissed);
}

#[test]
fn unpin_all_loops_over_affected_history_offsets_and_preserves_state_on_failure() {
    let calls_seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls_seen);
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = UnpinAllMessages::from_bytes(data) {
            assert_eq!(req.top_msg_id, None);
            let n = counter.fetch_add(1, Ordering::SeqCst);
            return match n {
                0 => Reply::Error(400, "CHAT_ADMIN_REQUIRED".to_owned()),
                1 => affected_history(11, 15),
                2 => affected_history(12, 0),
                other => panic!("unexpected unpinAllMessages call {other}"),
            };
        }
        if calls::<GetHistory>(data) {
            return history_messages(&[(30, "Top pin", true), (20, "Second pin", true)]);
        }
        if let Ok(req) = Search::from_bytes(data)
            && matches!(
                req.filter,
                enums::MessagesFilter::InputMessagesFilterPinned(_)
            )
        {
            return pinned_slice(2, &[(30, "Top pin"), (20, "Second pin")]);
        }
        Reply::Silence
    });

    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_messages.len() == 2
            && client.snapshot_ref().active_messages.len() == 2
    }));

    // Failure keeps local pinned items and message flags intact.
    app.client
        .dispatch(ClientCommand::UnpinAllMessages { chat: CHAT });
    assert!(app.tick_until(|client| {
        let state = &client.snapshot_ref().pinned_list;
        !state.unpinning_all && state.error.is_some()
    }));
    assert_eq!(app.client.snapshot_ref().pinned_messages.len(), 2);
    assert!(
        app.client
            .snapshot_ref()
            .active_messages
            .iter()
            .all(|m| m.pinned)
    );

    // Retry succeeds across two AffectedHistory chunks (offset=15, then offset=0).
    app.client
        .dispatch(ClientCommand::UnpinAllMessages { chat: CHAT });
    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_messages.is_empty()
            && !client.snapshot_ref().pinned_list.unpinning_all
    }));
    let snap = app.client.snapshot_ref();
    assert_eq!(calls_seen.load(Ordering::SeqCst), 3);
    assert_eq!(snap.pinned_list.total_count, 0);
    assert!(snap.pinned_list.error.is_none());
    assert!(snap.active_messages.iter().all(|m| !m.pinned));
}

#[test]
fn single_unpin_rolls_back_optimistic_state_on_rpc_error() {
    let mut app = SignedIn::new(move |data| {
        if calls::<UpdatePinnedMessage>(data) {
            return Reply::Error(400, "CHAT_ADMIN_REQUIRED".to_owned());
        }
        if calls::<GetHistory>(data) {
            return history_messages(&[(30, "Top pin", true), (20, "Second pin", true)]);
        }
        if let Ok(req) = Search::from_bytes(data)
            && matches!(
                req.filter,
                enums::MessagesFilter::InputMessagesFilterPinned(_)
            )
        {
            return pinned_slice(2, &[(30, "Top pin"), (20, "Second pin")]);
        }
        Reply::Silence
    });

    assert!(app.tick_until(|client| {
        client.snapshot_ref().pinned_messages.len() == 2
            && client.snapshot_ref().active_messages.len() == 2
    }));

    app.client.dispatch(ClientCommand::UpdateMessagePin {
        chat: CHAT,
        message_id: 30,
        action: MessagePinAction::Unpin,
    });
    assert!(app.tick_until(|client| client.snapshot_ref().pinned_list.error.is_some()));

    let snap = app.client.snapshot_ref();
    let ids: Vec<i64> = snap.pinned_messages.iter().map(|m| m.message_id).collect();
    assert_eq!(ids, [30, 20]);
    assert_eq!(snap.pinned_list.total_count, 2);
    assert!(
        snap.active_messages
            .iter()
            .find(|m| m.id == 30)
            .is_some_and(|m| m.pinned)
    );
}

#[test]
fn permissions_refuse_unauthorized_pin_actions_without_sending_rpcs() {
    let readonly_channel = ChatId::Channel(501);
    let restricted_group = ChatId::Channel(502);
    let admin_group = ChatId::Channel(503);
    let rpc_mutations = Arc::new(AtomicUsize::new(0));
    let mutations = Arc::clone(&rpc_mutations);

    let mut app = SignedIn::new(move |data| {
        if calls::<UpdatePinnedMessage>(data) || calls::<UnpinAllMessages>(data) {
            mutations.fetch_add(1, Ordering::SeqCst);
            return affected_history(20, 0);
        }
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            let dialogs = vec![
                channel_dialog(501),
                channel_dialog(502),
                channel_dialog(503),
            ];
            let bytes = types::messages::Dialogs {
                dialogs,
                messages: vec![],
                topics: None,
                chats: vec![
                    channel_record(501, true, false, false, false, false),
                    channel_record(502, false, true, false, false, true),
                    channel_record(503, false, true, false, true, true),
                ],
                users: vec![enums::User::User(Box::new(types::User {
                    self_: false,
                    contact: false,
                    mutual_contact: false,
                    deleted: false,
                    bot: true,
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
                    id: 77,
                    access_hash: Some(77),
                    first_name: Some("ServiceBot".to_owned()),
                    last_name: None,
                    username: None,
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
            }
            .to_bytes();
            enums::messages::Dialogs::from_bytes(&bytes).expect("dialogs roundtrip");
            return Reply::Result(bytes);
        }
        if calls::<GetFullUser>(data) {
            return Reply::Result(
                types::users::UserFull {
                    full_user: types::UserFull {
                        blocked: false,
                        phone_calls_available: false,
                        phone_calls_private: false,
                        can_pin_message: false,
                        has_scheduled: false,
                        video_calls_available: false,
                        voice_messages_forbidden: false,
                        translations_disabled: false,
                        stories_pinned_available: false,
                        blocked_my_stories_from: false,
                        wallpaper_overridden: false,
                        contact_require_premium: false,
                        read_dates_private: false,
                        sponsored_enabled: false,
                        can_view_revenue: false,
                        bot_can_manage_emoji_status: false,
                        display_gifts_button: false,
                        noforwards_my_enabled: false,
                        noforwards_peer_enabled: false,
                        unofficial_security_risk: false,
                        id: 77,
                        about: None,
                        settings: types::PeerSettings {
                            report_spam: false,
                            add_contact: false,
                            block_contact: false,
                            share_contact: false,
                            need_contacts_exception: false,
                            report_geo: false,
                            autoarchived: false,
                            invite_members: false,
                            request_chat_broadcast: false,
                            business_bot_paused: false,
                            business_bot_can_reply: false,
                            spam: false,
                            geo_distance: None,
                            request_chat_title: None,
                            request_chat_date: None,
                            business_bot_id: None,
                            business_bot_manage_url: None,
                            charge_paid_message_stars: None,
                            registration_month: None,
                            phone_country: None,
                            name_change_date: None,
                            photo_change_date: None,
                            bot_inviter_id: None,
                            bot_owner_id: None,
                        },
                        personal_photo: None,
                        profile_photo: None,
                        fallback_photo: None,
                        notify_settings: empty_notify_settings(),
                        bot_info: None,
                        pinned_msg_id: None,
                        common_chats_count: 0,
                        folder_id: None,
                        ttl_period: None,
                        theme: None,
                        private_forward_name: None,
                        bot_group_admin_rights: None,
                        bot_broadcast_admin_rights: None,
                        wallpaper: None,
                        stories: None,
                        business_work_hours: None,
                        business_location: None,
                        business_greeting_message: None,
                        business_away_message: None,
                        business_intro: None,
                        birthday: None,
                        personal_channel_id: None,
                        personal_channel_message: None,
                        stargifts_count: None,
                        starref_program: None,
                        bot_verification: None,
                        send_paid_messages_stars: None,
                        disallowed_gifts: None,
                        stars_rating: None,
                        stars_my_pending_rating: None,
                        stars_my_pending_rating_date: None,
                        main_tab: None,
                        saved_music: None,
                        note: None,
                        bot_manager_id: None,
                        wallet_card: None,
                        share_theme: None,
                        bot_profile_widget: None,
                    },
                    chats: vec![],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|client| client.snapshot_ref().dialogs.len() >= 3));

    // Read-only broadcast channel: can_pin == false, refuses mutation without RPC.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(readonly_channel)));
    app.client.tick();
    assert!(!app.client.snapshot_ref().pinned_list.can_pin);
    app.client.dispatch(ClientCommand::UnpinAllMessages {
        chat: readonly_channel,
    });
    app.client.tick();
    assert_eq!(rpc_mutations.load(Ordering::SeqCst), 0);
    assert!(app.client.snapshot_ref().pinned_list.error.is_some());

    // Supergroup with default_banned_rights.pin_messages == true and no admin rights: can_pin == false.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(restricted_group)));
    app.client.tick();
    assert!(!app.client.snapshot_ref().pinned_list.can_pin);
    app.client.dispatch(ClientCommand::UpdateMessagePin {
        chat: restricted_group,
        message_id: 1,
        action: MessagePinAction::Pin,
    });
    app.client.tick();
    assert_eq!(rpc_mutations.load(Ordering::SeqCst), 0);

    // Supergroup with admin_rights.pin_messages == true overrides default ban: can_pin == true.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(admin_group)));
    app.client.tick();
    assert!(app.client.snapshot_ref().pinned_list.can_pin);

    // UserFull.can_pin_message == false updates private chat permissions and blocks unpin-all.
    app.client.dispatch(ClientCommand::OpenChat(Some(CHAT)));
    app.client.dispatch(ClientCommand::OpenChatInfo(CHAT));
    assert!(app.tick_until(|client| !client.snapshot_ref().pinned_list.can_pin));
    app.client
        .dispatch(ClientCommand::UnpinAllMessages { chat: CHAT });
    app.client.tick();
    assert_eq!(rpc_mutations.load(Ordering::SeqCst), 0);

    // Secret chats never allow server-side pinning.
    app.client
        .dispatch(ClientCommand::OpenChat(Some(ChatId::Secret(9))));
    app.client.tick();
    assert!(!app.client.snapshot_ref().pinned_list.can_pin);
}
