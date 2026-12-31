//! End-to-end client tests for channel direct messages (monoforum inbox),
//! free suggested posts, posting identities, and free inbox permissions (`G09`).

use std::sync::{Arc, Mutex};

use crangram_client::{
    ChannelDirectMessageKind, ChannelInboxPermission, ChatId, ClientCommand, SuggestedPostDecision,
    SuggestedPostStatus,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use crate::support::{Reply, SignedIn};

const BROADCAST_ID: i64 = 7_100;
const MONOFORUM_ID: i64 = 7_700;
const SUBSCRIBER_ID: i64 = 4_200;

fn sample_channel(
    id: i64,
    title: &str,
    monoforum: bool,
    linked_monoforum_id: Option<i64>,
    paid_stars: Option<i64>,
) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: true,
        left: false,
        broadcast: !monoforum,
        verified: false,
        megagroup: false,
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
        broadcast_messages_allowed: !monoforum,
        monoforum,
        forum_tabs: false,
        in_news: false,
        forum_sidebar: false,
        id,
        access_hash: Some(id * 10),
        title: title.into(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_760_000_000,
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
        send_paid_messages_stars: paid_stars,
        linked_monoforum_id,
        linked_community_id: None,
        pinned_msg_id: None,
    }))
}

fn direct_message(
    id: i32,
    text: &str,
    suggested_post: Option<types::SuggestedPost>,
) -> enums::Message {
    enums::Message::Message(Box::new(types::Message {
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
        id,
        from_id: Some(enums::Peer::User(types::PeerUser {
            user_id: SUBSCRIBER_ID,
        })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: enums::Peer::Channel(types::PeerChannel {
            channel_id: MONOFORUM_ID,
        }),
        saved_peer_id: Some(enums::Peer::User(types::PeerUser {
            user_id: SUBSCRIBER_ID,
        })),
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        guestchat_via_from: None,
        reply_to: None,
        date: 1_760_000_200,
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
        suggested_post,
        schedule_repeat_period: None,
        summary_from_language: None,
        rich_message: None,
    }))
}

#[test]
fn channel_direct_inbox_threads_history_reply_and_free_suggested_post_review() {
    let seen_approval = Arc::new(Mutex::new(None::<(i32, bool, Option<i32>)>));
    let seen_send = Arc::new(Mutex::new(None::<(String, bool, bool)>));
    let seen_read = Arc::new(Mutex::new(0_i32));
    let app_slot = Arc::clone(&seen_approval);
    let send_slot = Arc::clone(&seen_send);
    let read_slot = Arc::clone(&seen_read);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(data) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel {
                            channel_id: BROADCAST_ID,
                        }),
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
                        pts: None,
                        draft: None,
                        folder_id: Some(0),
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    chats: vec![
                        sample_channel(
                            BROADCAST_ID,
                            "News Broadcast",
                            false,
                            Some(MONOFORUM_ID),
                            None,
                        ),
                        sample_channel(MONOFORUM_ID, "News Inbox", true, None, None),
                    ],
                    users: vec![super::member_directory::user(SUBSCRIBER_ID)],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if functions::messages::GetSavedDialogs::from_bytes(data).is_ok() {
            return Reply::Result(
                enums::messages::SavedDialogs::SavedDialogs(Box::new(
                    types::messages::SavedDialogs {
                        dialogs: vec![enums::SavedDialog::MonoForumDialog(Box::new(
                            types::MonoForumDialog {
                                unread_mark: false,
                                nopaid_messages_exception: false,
                                peer: enums::Peer::User(types::PeerUser {
                                    user_id: SUBSCRIBER_ID,
                                }),
                                top_message: 302,
                                read_inbox_max_id: 300,
                                read_outbox_max_id: 300,
                                unread_count: 2,
                                unread_reactions_count: 0,
                                draft: None,
                            },
                        ))],
                        messages: vec![],
                        chats: vec![],
                        users: vec![super::member_directory::user(SUBSCRIBER_ID)],
                    },
                ))
                .to_bytes(),
            );
        }
        if functions::messages::GetSavedHistory::from_bytes(data).is_ok() {
            let free_post = direct_message(
                301,
                "Community meetup announcement",
                Some(types::SuggestedPost {
                    accepted: false,
                    rejected: false,
                    price: None,
                    schedule_date: Some(1_760_500_000),
                }),
            );
            let mut own_post = direct_message(
                303,
                "My proposal",
                Some(types::SuggestedPost {
                    accepted: false,
                    rejected: false,
                    price: None,
                    schedule_date: None,
                }),
            );
            if let enums::Message::Message(row) = &mut own_post {
                row.out = true;
                row.paid_message_stars = Some(7);
            }
            let paid_post = direct_message(
                302,
                "Sponsored Stars post",
                Some(types::SuggestedPost {
                    accepted: false,
                    rejected: false,
                    price: Some(enums::StarsAmount::StarsAmount(types::StarsAmount {
                        amount: 100,
                        nanos: 0,
                    })),
                    schedule_date: None,
                }),
            );
            return Reply::Result(
                enums::messages::Messages::Messages(Box::new(types::messages::Messages {
                    messages: vec![free_post, paid_post, own_post],
                    topics: vec![],
                    chats: vec![],
                    users: vec![],
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::ReadSavedHistory::from_bytes(data) {
            *read_slot.lock().expect("lock") = req.max_id;
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::ToggleSuggestedPostApproval::from_bytes(data) {
            *app_slot.lock().expect("lock") = Some((req.msg_id, req.reject, req.schedule_date));
            if req.msg_id == 302 {
                return Reply::Result(true.to_bytes());
            }
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_300,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(data) {
            let is_monoforum_reply =
                matches!(req.reply_to, Some(enums::InputReplyTo::MonoForum(_)));
            let is_free_suggestion = req
                .suggested_post
                .as_ref()
                .is_some_and(|sp| sp.price.is_none())
                && req.allow_paid_stars.is_none();
            *send_slot.lock().expect("lock") =
                Some((req.message, is_monoforum_reply, is_free_suggestion));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_400,
                    seq: 2,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::Channel(BROADCAST_ID))
    }));

    app.client.dispatch(ClientCommand::OpenChannelDirectInbox {
        channel: ChatId::Channel(BROADCAST_ID),
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot().channel_direct_messages.threads.is_empty()));
    assert_eq!(
        app.client.snapshot().channel_direct_messages.threads[0].unread_count,
        2
    );

    app.client.dispatch(ClientCommand::OpenChannelDirectThread {
        peer: ChatId::User(SUBSCRIBER_ID),
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot().channel_direct_messages.messages.len() == 3));
    assert_eq!(*seen_read.lock().expect("lock"), 302);
    assert_eq!(
        app.client.snapshot().channel_direct_messages.threads[0].unread_count,
        0
    );

    let history = &app.client.snapshot_ref().channel_direct_messages.messages;
    assert_eq!(history[2].fee_label().as_deref(), Some("You paid 7 Stars"));
    assert!(
        history[1].fee_label().is_none(),
        "A proposed price is not a paid delivery fee"
    );
    // Only the recipient can respond to a pending suggestion.
    for id in [303, 404] {
        app.client.dispatch(ClientCommand::ReviewSuggestedPost {
            msg_id: id,
            decision: SuggestedPostDecision::Approve {
                schedule_date: None,
            },
        });
        app.client.dispatch(ClientCommand::ReviewSuggestedPost {
            msg_id: id,
            decision: SuggestedPostDecision::Reject { comment: None },
        });
    }
    app.client.tick();
    assert!(seen_approval.lock().expect("lock").is_none());
    // Approving paid Stars suggestion must be honestly refused client-side without RPC.
    app.client.dispatch(ClientCommand::ReviewSuggestedPost {
        msg_id: 302,
        decision: SuggestedPostDecision::Approve {
            schedule_date: None,
        },
    });
    app.client.tick();
    assert!(seen_approval.lock().expect("lock").is_none());
    assert!(
        app.client
            .snapshot()
            .channel_direct_messages
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Stars"))
    );

    // Approving free suggestion sends toggleSuggestedPostApproval and marks it Accepted.
    app.client.dispatch(ClientCommand::ReviewSuggestedPost {
        msg_id: 301,
        decision: SuggestedPostDecision::Approve {
            schedule_date: Some(1_760_500_000),
        },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot()
            .channel_direct_messages
            .messages
            .iter()
            .find(|m| m.id == 301)
            .and_then(|m| m.suggested_post)
            .is_some_and(|sp| sp.status == SuggestedPostStatus::Accepted)
    }));
    assert_eq!(
        *seen_approval.lock().expect("lock"),
        Some((301, false, Some(1_760_500_000)))
    );

    app.client.dispatch(ClientCommand::ReviewSuggestedPost {
        msg_id: 301,
        decision: SuggestedPostDecision::Reject { comment: None },
    });
    app.client.tick();
    assert_eq!(
        *seen_approval.lock().expect("lock"),
        Some((301, false, Some(1_760_500_000)))
    );
    // A malformed reply leaves the suggestion pending and allows another review.
    app.client.dispatch(ClientCommand::ReviewSuggestedPost {
        msg_id: 302,
        decision: SuggestedPostDecision::Reject { comment: None },
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        let state = &c.snapshot_ref().channel_direct_messages;
        state.reviewing_msg_id.is_none()
            && state
                .error
                .as_deref()
                .is_some_and(|text| text.contains("did not confirm"))
    }));
    assert!(app.client.snapshot_ref().channel_direct_messages.messages[1].can_review());

    // Submitting a free suggested post sets InputReplyTo::MonoForum and price: None.
    app.client
        .dispatch(ClientCommand::SendChannelDirectMessage {
            peer: ChatId::User(SUBSCRIBER_ID),
            text: "Weekend release recap".into(),
            kind: ChannelDirectMessageKind::FreeSuggestedPost {
                schedule_date: None,
            },
        });
    app.client.tick();
    assert!(app.tick_until(|_| seen_send.lock().expect("lock").is_some()));
    assert_eq!(
        seen_send.lock().expect("lock").clone(),
        Some(("Weekend release recap".into(), true, true))
    );
}

#[test]
fn channel_inbox_permission_keeps_zero_stars_and_paid_channel_is_refused() {
    let seen_perm = Arc::new(Mutex::new(None::<(bool, i64)>));
    let perm_slot = Arc::clone(&seen_perm);

    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(data) {
            if req.folder_id == Some(1) {
                return Reply::Result(
                    enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                        dialogs: vec![],
                        messages: vec![],
                        chats: vec![],
                        users: vec![],
                        topics: None,
                    }))
                    .to_bytes(),
                );
            }
            return Reply::Result(
                enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                    dialogs: vec![enums::Dialog::Dialog(Box::new(types::Dialog {
                        pinned: false,
                        unread_mark: false,
                        view_forum_as_messages: false,
                        spam: false,
                        peer: enums::Peer::Channel(types::PeerChannel {
                            channel_id: BROADCAST_ID,
                        }),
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
                        pts: None,
                        draft: None,
                        folder_id: Some(0),
                        ttl_period: None,
                    }))],
                    messages: vec![],
                    chats: vec![sample_channel(
                        BROADCAST_ID,
                        "Paid Gated Channel",
                        false,
                        Some(MONOFORUM_ID),
                        Some(50),
                    )],
                    users: vec![],
                    topics: None,
                }))
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::channels::UpdatePaidMessagesPrice::from_bytes(data) {
            *perm_slot.lock().expect("lock") =
                Some((req.broadcast_messages_allowed, req.send_paid_messages_stars));
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_760_000_500,
                    seq: 1,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        c.snapshot()
            .dialogs
            .iter()
            .any(|d| d.id == ChatId::Channel(BROADCAST_ID))
    }));

    app.client.dispatch(ClientCommand::OpenChannelDirectInbox {
        channel: ChatId::Channel(BROADCAST_ID),
    });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot()
            .channel_direct_messages
            .price_stars
            .map(std::num::NonZeroU64::get),
        Some(50)
    );

    // Sending to a paid Stars channel is refused honestly.
    app.client
        .dispatch(ClientCommand::SendChannelDirectMessage {
            peer: ChatId::User(SUBSCRIBER_ID),
            text: "Hello".into(),
            kind: ChannelDirectMessageKind::DirectMessage,
        });
    app.client.tick();
    assert!(
        app.client
            .snapshot()
            .channel_direct_messages
            .error
            .as_deref()
            .is_some_and(|e| e.contains("50 Stars"))
    );

    // The price of a linked inbox takes precedence over the broadcast record.
    app.deliver(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![sample_channel(
                MONOFORUM_ID,
                "Inbox",
                true,
                Some(BROADCAST_ID),
                Some(1),
            )],
            date: 1_760_000_499,
            seq: 0,
        }
        .to_bytes(),
    );
    assert!(app.tick_until(|c| {
        let inbox = &c.snapshot_ref().channel_direct_messages;
        inbox.price_notice().as_deref() == Some("1 Star per message.") && inbox.error.is_none()
    }));

    // Admin enabling free direct messages always sends send_paid_messages_stars = 0.
    app.client
        .dispatch(ClientCommand::SetChannelInboxPermission {
            channel: ChatId::Channel(BROADCAST_ID),
            permission: ChannelInboxPermission::FreeDirectMessages,
        });
    app.client.tick();
    assert!(app.tick_until(|_| seen_perm.lock().expect("lock").is_some()));
    assert_eq!(*seen_perm.lock().expect("lock"), Some((true, 0)));
    assert!(
        app.client
            .snapshot()
            .channel_direct_messages
            .price_stars
            .is_none()
    );
}

fn inbox_update(stars: i64) -> Vec<u8> {
    let mut chats = vec![
        sample_channel(BROADCAST_ID, "Channel", false, Some(MONOFORUM_ID), None),
        sample_channel(MONOFORUM_ID, "Inbox", true, Some(BROADCAST_ID), Some(stars)),
    ];
    for chat in &mut chats {
        if let enums::Chat::Channel(channel) = chat {
            channel.creator = false;
        }
    }
    types::Updates {
        updates: vec![],
        users: vec![],
        chats,
        date: 1_760_000_501,
        seq: 0,
    }
    .to_bytes()
}

fn inbox_price_reply(id: i64, stars: Option<i64>) -> Reply {
    let mut reply = super::reactions::channel_full_with_reactions(id, None);
    let enums::ChatFull::ChannelFull(channel) = &mut reply.full_chat else {
        unreachable!()
    };
    channel.send_paid_messages_stars = stars;
    reply.chats.clear();
    Reply::Result(reply.to_bytes())
}

fn open_subscriber_inbox(app: &mut SignedIn) {
    app.deliver(inbox_update(50));
    app.client.dispatch(ClientCommand::OpenChannelDirectInbox {
        channel: ChatId::Channel(BROADCAST_ID),
    });
    app.client.tick();
    assert_eq!(
        app.client
            .snapshot_ref()
            .channel_direct_messages
            .active_peer,
        Some(ChatId::User(crate::support::ACCOUNT))
    );
}

fn sent_update() -> Reply {
    Reply::Result(
        types::Updates {
            updates: vec![],
            users: vec![],
            chats: vec![],
            date: 1_760_000_502,
            seq: 0,
        }
        .to_bytes(),
    )
}

#[test]
fn subscriber_exemption_allows_a_first_message_without_charging_or_admin_routing() {
    let mut app = SignedIn::new(move |data| {
        if let Ok(req) = functions::channels::GetFullChannel::from_bytes(data) {
            assert!(
                matches!(req.channel, enums::InputChannel::InputChannel(ref ch) if ch.channel_id == MONOFORUM_ID)
            );
            return inbox_price_reply(MONOFORUM_ID, Some(0));
        }
        assert!(functions::messages::GetSavedDialogs::from_bytes(data).is_err());
        assert!(functions::messages::GetSavedHistory::from_bytes(data).is_err());
        if functions::messages::GetHistory::from_bytes(data).is_ok() {
            return Reply::Result(crate::support::history(&[]));
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(data) {
            assert!(
                matches!(req.peer, enums::InputPeer::Channel(ref ch) if ch.channel_id == MONOFORUM_ID)
            );
            assert!(req.reply_to.is_none() && req.send_as.is_none());
            assert_eq!(req.allow_paid_stars, None);
            assert_eq!(req.message, "First message");
            return sent_update();
        }
        Reply::Silence
    });
    open_subscriber_inbox(&mut app);
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .channel_direct_messages
            .price_stars
            .is_none()
    }));
    app.client
        .dispatch(ClientCommand::SendChannelDirectMessage {
            peer: ChatId::User(crate::support::ACCOUNT),
            text: "First message".into(),
            kind: ChannelDirectMessageKind::DirectMessage,
        });
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .channel_direct_messages
            .status_message
            .as_deref()
            == Some("Direct message sent.")
    }));
}

fn verified_quote(app: &mut SignedIn, expected: u64) -> crangram_client::ChannelMessageQuote {
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .channel_direct_messages
            .quote
            .is_some_and(|q| q.stars.get() == expected)
    }));
    app.client
        .snapshot_ref()
        .channel_direct_messages
        .quote
        .expect("subscriber quote")
}

#[test]
fn price_change_requires_new_approval_and_each_approval_can_fund_only_one_message() {
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&attempts);
    let mut prices = [12, 17, 17, 17].into_iter();
    let mut app = SignedIn::new(move |data| {
        if functions::channels::GetFullChannel::from_bytes(data).is_ok() {
            return inbox_price_reply(MONOFORUM_ID, prices.next());
        }
        if let Ok(req) = functions::messages::SendMessage::from_bytes(data) {
            assert!(
                matches!(req.peer, enums::InputPeer::Channel(ref ch) if ch.channel_id == MONOFORUM_ID)
            );
            assert!(
                req.reply_to.is_none() && req.send_as.is_none() && req.suggested_post.is_none()
            );
            let mut sent = log.lock().expect("attempts");
            sent.push((req.message, req.allow_paid_stars));
            return if sent.len() == 1 {
                Reply::Error(403, "ALLOW_PAYMENT_REQUIRED_17".into())
            } else {
                sent_update()
            };
        }
        Reply::Silence
    });
    open_subscriber_inbox(&mut app);
    let original = verified_quote(&mut app, 12);
    let confirm = |quote| ClientCommand::ConfirmChannelMessage {
        quote,
        text: "My draft".into(),
    };
    app.client
        .dispatch(ClientCommand::SendChannelDirectMessage {
            peer: original.sender,
            text: "No consent".into(),
            kind: ChannelDirectMessageKind::DirectMessage,
        });
    let mut wrong = original;
    wrong.inbox = ChatId::Channel(BROADCAST_ID);
    app.client.dispatch(confirm(wrong));
    app.client.tick();
    assert!(attempts.lock().expect("attempts").is_empty());
    app.client.dispatch(confirm(original));
    app.client.dispatch(confirm(original));
    let new_price = verified_quote(&mut app, 17);
    assert!(
        app.client
            .snapshot_ref()
            .channel_direct_messages
            .error
            .as_deref()
            .is_some_and(|e| e.contains("price changed"))
    );
    assert_eq!(
        attempts.lock().expect("attempts").as_slice(),
        &[("My draft".into(), Some(12))]
    );
    app.client.dispatch(confirm(original));
    app.client.dispatch(confirm(new_price));
    assert!(app.tick_until(|c| c.snapshot_ref().channel_direct_messages.last_sent.is_some()));
    let next = verified_quote(&mut app, 17);
    assert_ne!(new_price, next);
    app.client.dispatch(confirm(new_price));
    app.client.tick();
    app.client.dispatch(ClientCommand::CloseChannelDirectInbox);
    app.client.dispatch(ClientCommand::OpenChannelDirectInbox {
        channel: original.channel,
    });
    app.client.tick();
    assert_ne!(next, verified_quote(&mut app, 17));
    app.client.dispatch(confirm(next));
    app.client.tick();
    assert_eq!(
        attempts.lock().expect("attempts").as_slice(),
        &[("My draft".into(), Some(12)), ("My draft".into(), Some(17))]
    );
}

#[test]
fn mismatched_price_and_negative_price_need_manual_retry_and_public_updates_invalidate_consent() {
    let mut replies = [
        (BROADCAST_ID, 1),
        (MONOFORUM_ID, -1),
        (MONOFORUM_ID, 6),
        (MONOFORUM_ID, 9),
    ]
    .into_iter();
    let mut app = SignedIn::new(move |data| {
        if functions::channels::GetFullChannel::from_bytes(data).is_ok() {
            let (id, amount) = replies.next().expect("no automatic retry");
            return inbox_price_reply(id, Some(amount));
        }
        assert!(functions::messages::SendMessage::from_bytes(data).is_err());
        Reply::Silence
    });
    open_subscriber_inbox(&mut app);
    for _ in 0..2 {
        assert!(app.tick_until(|c| c.snapshot_ref().channel_direct_messages.price_failed));
        assert!(
            app.client
                .snapshot_ref()
                .channel_direct_messages
                .quote
                .is_none()
        );
        app.client
            .dispatch(ClientCommand::RefreshChannelMessagePrice);
        app.client.tick();
    }
    let old = verified_quote(&mut app, 6);
    app.deliver(inbox_update(9));
    let current = verified_quote(&mut app, 9);
    app.client.dispatch(ClientCommand::ConfirmChannelMessage {
        quote: old,
        text: "Old".into(),
    });
    app.client.tick();
    assert_eq!(
        app.client.snapshot_ref().channel_direct_messages.quote,
        Some(current)
    );
}
