//! Exercises unread mentions and unread reactions discovery, jumping,
//! multi-chunk read-all clearing, rollback on error, topic scoping, and cross-device sync.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{ChatId, ClientCommand, UnreadAlertKind};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{
        enums,
        functions::{
            channels::ReadMessageContents as ChannelReadMessageContents,
            messages::{
                GetDialogs, GetForumTopics, GetUnreadMentions, GetUnreadReactions, ReadMentions,
                ReadMessageContents, ReadReactions,
            },
        },
        types,
    },
};

use crate::support::{CHAT, Reply, SignedIn, calls};

fn text_message(
    peer: enums::Peer,
    id: i32,
    text: &str,
    mentioned: bool,
    media_unread: bool,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
        out: false,
        mentioned,
        media_unread,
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

fn channel_peer(channel_id: i64) -> enums::Peer {
    enums::Peer::Channel(types::PeerChannel { channel_id })
}

fn empty_notify() -> types::PeerNotifySettings {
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

fn user_dialog_response(unread_mentions: i32, unread_reactions: i32) -> Reply {
    Reply::Result(
        types::messages::Dialogs {
            topics: None,
            dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                pinned: false,
                unread_mark: false,
                view_forum_as_messages: false,
                spam: false,
                peer: user_peer(77),
                top_message: 90,
                read_inbox_max_id: 80,
                read_outbox_max_id: 80,
                unread_count: 2,
                unread_mentions_count: unread_mentions,
                unread_reactions_count: unread_reactions,
                unread_poll_votes_count: 0,
                notify_settings: empty_notify(),
                pts: None,
                draft: None,
                folder_id: None,
                ttl_period: None,
            }))],
            messages: vec![],
            chats: vec![],
            users: vec![],
        }
        .to_bytes(),
    )
}

fn alert_messages(peer: enums::Peer, rows: &[(i32, &str)], mentioned: bool) -> Reply {
    let messages = rows
        .iter()
        .map(|&(id, text)| text_message(peer.clone(), id, text, mentioned, mentioned))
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

fn affected_messages(pts: i32) -> Reply {
    Reply::Result(types::messages::AffectedMessages { pts, pts_count: 1 }.to_bytes())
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

fn boxed_bool_true() -> Reply {
    let mut wire = TlWriter::new();
    wire.write_u32(0x9972_75b5);
    Reply::Result(wire.into_bytes())
}

fn forum_channel(channel_id: i64) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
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
        forum: true,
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
        id: channel_id,
        access_hash: Some(777),
        title: "Forum".to_owned(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(10),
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
fn unread_mentions_fetch_jump_sync_read_and_recover_on_error() {
    let fetch_attempts = Arc::new(AtomicUsize::new(0));
    let fetches = Arc::clone(&fetch_attempts);
    let read_ids = Arc::new(std::sync::Mutex::new(Vec::<i32>::new()));
    let reads = Arc::clone(&read_ids);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return user_dialog_response(2, 0);
        }
        if calls::<GetUnreadMentions>(data) {
            let n = fetches.fetch_add(1, Ordering::SeqCst);
            return if n == 0 {
                Reply::Error(500, "INTERNAL".to_owned())
            } else {
                alert_messages(
                    user_peer(77),
                    &[(50, "@you first"), (30, "@you second")],
                    true,
                )
            };
        }
        if let Ok(req) = ReadMessageContents::from_bytes(data) {
            reads.lock().expect("reads").extend(req.id);
            return affected_messages(12);
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 2));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        2
    );

    // First fetch fails cleanly without losing unread count.
    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.error.is_some()));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_mentions, 2);

    // Retry fetches [50, 30], jumps to 50, syncs readMessageContents([50]).
    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(50)));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_mentions, 1);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        1
    );

    // Second jump uses queued ID 30 without another getUnreadMentions call.
    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(30)));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_mentions, 0);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        0
    );
    assert_eq!(fetch_attempts.load(Ordering::SeqCst), 2);
    assert_eq!(*read_ids.lock().expect("reads"), [50, 30]);
}

#[test]
fn unread_reactions_jump_through_queue_and_sync_read_reactions_at_end() {
    let read_reaction_calls = Arc::new(AtomicUsize::new(0));
    let reads = Arc::clone(&read_reaction_calls);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return user_dialog_response(0, 2);
        }
        if calls::<GetUnreadReactions>(data) {
            return alert_messages(user_peer(77), &[(70, "Nice!"), (60, "Shipped")], false);
        }
        if calls::<ReadReactions>(data) {
            let n = reads.fetch_add(1, Ordering::SeqCst);
            return if n == 0 {
                affected_history(20, 5)
            } else {
                affected_history(21, 0)
            };
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_reactions == 2));

    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Reactions,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().jump_target_message_id == Some(70)));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_reactions, 1);
    assert_eq!(read_reaction_calls.load(Ordering::SeqCst), 0);

    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Reactions,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().jump_target_message_id == Some(60)
            && !c.snapshot_ref().unread_alerts.reactions_busy
            && reads_count(&read_reaction_calls) == 2
    }));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_reactions, 0);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_reactions_count,
        0
    );
}

fn reads_count(counter: &AtomicUsize) -> usize {
    counter.load(Ordering::SeqCst)
}

#[test]
fn read_all_mentions_and_reactions_loop_over_offsets_and_preserve_on_error() {
    let mention_calls = Arc::new(AtomicUsize::new(0));
    let m_calls = Arc::clone(&mention_calls);
    let reaction_calls = Arc::new(AtomicUsize::new(0));
    let r_calls = Arc::clone(&reaction_calls);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return user_dialog_response(3, 4);
        }
        if calls::<ReadMentions>(data) {
            let n = m_calls.fetch_add(1, Ordering::SeqCst);
            return match n {
                0 => Reply::Error(400, "FLOOD_WAIT_3".to_owned()),
                1 => affected_history(30, 10),
                2 => affected_history(31, 0),
                other => panic!("unexpected readMentions call {other}"),
            };
        }
        if calls::<ReadReactions>(data) {
            let n = r_calls.fetch_add(1, Ordering::SeqCst);
            return if n == 0 {
                affected_history(32, 4)
            } else {
                affected_history(33, 0)
            };
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let a = &c.snapshot_ref().unread_alerts;
        a.unread_mentions == 3 && a.unread_reactions == 4
    }));

    // Failure preserves counts and displays error.
    app.client.dispatch(ClientCommand::ReadAllUnreadAlerts {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| {
        let a = &c.snapshot_ref().unread_alerts;
        !a.mentions_busy && a.error.is_some()
    }));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_mentions, 3);

    // Retry loops across AffectedHistory offset chunks and clears mentions.
    app.client.dispatch(ClientCommand::ReadAllUnreadAlerts {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| {
        let a = &c.snapshot_ref().unread_alerts;
        a.unread_mentions == 0 && !a.mentions_busy
    }));
    assert_eq!(mention_calls.load(Ordering::SeqCst), 3);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        0
    );

    // Clear all reactions loops across chunks and clears reactions.
    app.client.dispatch(ClientCommand::ReadAllUnreadAlerts {
        chat: CHAT,
        kind: UnreadAlertKind::Reactions,
    });
    assert!(app.tick_until(|c| {
        let a = &c.snapshot_ref().unread_alerts;
        a.unread_reactions == 0 && !a.reactions_busy
    }));
    assert_eq!(reaction_calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_reactions_count,
        0
    );
}

#[test]
fn single_mention_read_failure_rolls_back_count_and_queue() {
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return user_dialog_response(1, 0);
        }
        if calls::<GetUnreadMentions>(data) {
            return alert_messages(user_peer(77), &[(55, "@you ping")], true);
        }
        if calls::<ReadMessageContents>(data) {
            return Reply::Error(500, "INTERNAL".to_owned());
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 1));
    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: CHAT,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.error.is_some()));
    assert_eq!(app.client.snapshot_ref().unread_alerts.unread_mentions, 1);
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        1
    );
}

#[test]
fn cross_device_updates_sync_mentions_and_reactions_bidirectionally() {
    let step = Arc::new(AtomicUsize::new(0));
    let phase = Arc::clone(&step);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return user_dialog_response(0, 0);
        }
        if calls::<crangram_tl::api::functions::messages::ToggleDialogPin>(data) {
            let n = phase.fetch_add(1, Ordering::SeqCst);
            return match n {
                0 => Reply::Update(boxed_updates(vec![enums::Update::NewMessage(
                    types::UpdateNewMessage {
                        message: text_message(user_peer(77), 91, "@you live", true, true),
                        pts: 40,
                        pts_count: 1,
                    },
                )])),
                1 => Reply::Update(boxed_updates(vec![enums::Update::ReadMessagesContents(
                    Box::new(types::UpdateReadMessagesContents {
                        messages: vec![91],
                        pts: 41,
                        pts_count: 1,
                        date: None,
                    }),
                )])),
                2 => Reply::Update(boxed_updates(vec![enums::Update::MessageReactions(
                    Box::new(types::UpdateMessageReactions {
                        peer: user_peer(77),
                        msg_id: 91,
                        top_msg_id: None,
                        saved_peer_id: None,
                        reactions: types::MessageReactions {
                            min: false,
                            can_see_list: false,
                            reactions_as_tags: false,
                            results: vec![],
                            recent_reactions: Some(vec![types::MessagePeerReaction {
                                big: false,
                                unread: true,
                                my: false,
                                peer_id: user_peer(77),
                                date: 1_700_000_600,
                                reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                                    emoticon: "❤️".to_owned(),
                                }),
                            }]),
                            top_reactors: None,
                        },
                    }),
                )])),
                _ => Reply::Update(boxed_updates(vec![enums::Update::MessageReactions(
                    Box::new(types::UpdateMessageReactions {
                        peer: user_peer(77),
                        msg_id: 91,
                        top_msg_id: None,
                        saved_peer_id: None,
                        reactions: types::MessageReactions {
                            min: false,
                            can_see_list: false,
                            reactions_as_tags: false,
                            results: vec![],
                            recent_reactions: Some(vec![types::MessagePeerReaction {
                                big: false,
                                unread: false,
                                my: false,
                                peer_id: user_peer(77),
                                date: 1_700_000_600,
                                reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                                    emoticon: "❤️".to_owned(),
                                }),
                            }]),
                            top_reactors: None,
                        },
                    }),
                )])),
            };
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| !c.snapshot_ref().dialogs.is_empty()));

    let trigger = |app: &mut SignedIn| {
        app.client.dispatch(ClientCommand::PinDialog {
            chat: CHAT,
            pinned: true,
        });
    };

    // 1. Live unread mention arrives -> count becomes 1.
    trigger(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 1));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        1
    );

    // 2. Another device reads mention 91 -> UpdateReadMessagesContents clears count to 0.
    trigger(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 0));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_mentions_count,
        0
    );

    // 3. Live unread reaction arrives -> count becomes 1.
    trigger(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_reactions == 1));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_reactions_count,
        1
    );

    // 4. Another device reads reactions -> UpdateMessageReactions(unread=false) clears count to 0.
    trigger(&mut app);
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_reactions == 0));
    assert_eq!(
        app.client.snapshot_ref().dialogs[0].unread_reactions_count,
        0
    );
}

#[test]
fn channel_mentions_use_channel_read_contents_and_topic_scoping() {
    let forum = ChatId::Channel(601);
    let channel_read_ids = Arc::new(std::sync::Mutex::new(Vec::<i32>::new()));
    let reads = Arc::clone(&channel_read_ids);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = GetDialogs::from_bytes(data)
            && req.folder_id != Some(1)
        {
            return Reply::Result(
                types::messages::Dialogs {
                    topics: None,
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: channel_peer(601),
                        top_message: 500,
                        read_inbox_max_id: 400,
                        read_outbox_max_id: 400,
                        unread_count: 5,
                        unread_mentions_count: 2,
                        unread_reactions_count: 0,
                        unread_poll_votes_count: 0,
                        notify_settings: empty_notify(),
                        pts: Some(50),
                        draft: None,
                        folder_id: None,
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    chats: vec![forum_channel(601)],
                    users: vec![],
                }
                .to_bytes(),
            );
        }
        if calls::<GetForumTopics>(data) {
            return Reply::Result(
                types::messages::ForumTopics {
                    order_by_create_date: false,
                    top_icons: None,
                    count: 1,
                    topics: vec![enums::ForumTopic::ForumTopic(Box::new(types::ForumTopic {
                        my: false,
                        closed: false,
                        pinned: false,
                        short: false,
                        hidden: false,
                        title_missing: false,
                        id: 42,
                        date: 1_700_000_100,
                        peer: channel_peer(601),
                        title: "Releases".to_owned(),
                        icon_color: 0,
                        icon_emoji_id: None,
                        top_message: 420,
                        read_inbox_max_id: 400,
                        read_outbox_max_id: 400,
                        unread_count: 2,
                        unread_mentions_count: 2,
                        unread_reactions_count: 0,
                        unread_poll_votes_count: 0,
                        from_id: user_peer(5),
                        notify_settings: empty_notify(),
                        draft: None,
                    }))],
                    messages: vec![],
                    chats: vec![],
                    users: vec![],
                    pts: 50,
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = GetUnreadMentions::from_bytes(data) {
            assert_eq!(req.top_msg_id, Some(42));
            return alert_messages(
                channel_peer(601),
                &[(420, "@you in Releases"), (410, "@you earlier")],
                true,
            );
        }
        if let Ok(req) = ChannelReadMessageContents::from_bytes(data) {
            reads.lock().expect("channel reads").extend(req.id);
            return boxed_bool_true();
        }
        if calls::<crangram_tl::api::functions::messages::ToggleDialogPin>(data) {
            return Reply::Update(boxed_updates(vec![
                enums::Update::ChannelReadMessagesContents(Box::new(
                    types::UpdateChannelReadMessagesContents {
                        channel_id: 601,
                        top_msg_id: Some(42),
                        saved_peer_id: None,
                        messages: vec![410],
                    },
                )),
            ]));
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot_ref().dialogs.iter().any(|d| d.id == forum)));
    app.client.dispatch(ClientCommand::OpenChat(Some(forum)));
    assert!(app.tick_until(|c| !c.snapshot_ref().forum_topics.is_empty()));
    app.client.dispatch(ClientCommand::SelectForumTopic {
        chat: forum,
        topic_id: Some(42),
    });
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 2));

    app.client.dispatch(ClientCommand::JumpNextUnreadAlert {
        chat: forum,
        kind: UnreadAlertKind::Mentions,
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().unread_alerts.unread_mentions == 1
            && !channel_read_ids.lock().expect("channel reads").is_empty()
    }));
    assert_eq!(*channel_read_ids.lock().expect("channel reads"), [420]);

    // Cross-device channel read clears the remaining topic mention 410.
    app.client.dispatch(ClientCommand::PinDialog {
        chat: forum,
        pinned: true,
    });
    assert!(app.tick_until(|c| c.snapshot_ref().unread_alerts.unread_mentions == 0));
}
