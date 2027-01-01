//! Exercises chat-level allowed reactions, custom emoji resolution and sending,
//! recent/available reaction catalogs, paginated participant lists, and default quick reaction (`M06`).

mod star_review;

use std::sync::{Arc, Mutex};

use crangram_client::{AllowedReactions, ChatId, ClientCommand, ReactionKind};
use crangram_tl::{
    TlDeserialize, TlSerialize, TlWriter,
    api::{enums, functions, types},
};

use super::support::{CHAT, Reply, SignedIn};

fn text_message(
    peer: enums::Peer,
    id: i32,
    text: &str,
    reactions: Option<types::MessageReactions>,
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
        from_id: Some(enums::Peer::User(types::PeerUser { user_id: 77 })),
        from_boosts_applied: None,
        from_rank: None,
        peer_id: peer,
        saved_peer_id: None,
        fwd_from: None,
        via_bot_id: None,
        via_business_bot_id: None,
        reply_to: None,
        date: 1_700_000_100,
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
        reactions,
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

fn channel_record(id: i64, title: &str) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: false,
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
        access_hash: Some(id * 19),
        title: title.to_owned(),
        username: None,
        photo: enums::ChatPhoto::Empty(types::ChatPhotoEmpty),
        date: 1_700_000_000,
        restriction_reason: None,
        admin_rights: None,
        banned_rights: None,
        default_banned_rights: None,
        participants_count: Some(40),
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

pub(super) fn channel_full_with_reactions(
    id: i64,
    available_reactions: Option<enums::ChatReactions>,
) -> types::messages::ChatFull {
    types::messages::ChatFull {
        full_chat: enums::ChatFull::ChannelFull(Box::new(types::ChannelFull {
            can_view_participants: false,
            can_set_username: false,
            can_set_stickers: false,
            hidden_prehistory: false,
            can_set_location: false,
            has_scheduled: false,
            can_view_stats: false,
            blocked: false,
            can_delete_channel: false,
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
            id,
            about: "Reactions policy test".to_owned(),
            participants_count: Some(40),
            admins_count: None,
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
            available_reactions,
            reactions_limit: Some(1),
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
        chats: vec![channel_record(id, "Reactions Lab")],
        users: Vec::new(),
    }
}

fn custom_emoji_doc(id: i64, alt: &str) -> enums::Document {
    enums::Document::Document(Box::new(types::Document {
        id,
        access_hash: id * 7,
        file_reference: vec![1, 2, 3],
        date: 1_700_000_000,
        mime_type: "image/webp".to_owned(),
        size: 128,
        thumbs: None,
        video_thumbs: None,
        dc_id: 2,
        attributes: vec![enums::DocumentAttribute::CustomEmoji(
            types::DocumentAttributeCustomEmoji {
                free: true,
                text_color: false,
                alt: alt.to_owned(),
                stickerset: enums::InputStickerSet::Empty(types::InputStickerSetEmpty),
            },
        )],
    }))
}

fn available_reaction_entry(
    emoji: &str,
    title: &str,
    inactive: bool,
    premium: bool,
) -> types::AvailableReaction {
    let empty_doc = enums::Document::Empty(types::DocumentEmpty { id: 0 });
    types::AvailableReaction {
        inactive,
        premium,
        reaction: emoji.to_owned(),
        title: title.to_owned(),
        static_icon: empty_doc.clone(),
        appear_animation: empty_doc.clone(),
        select_animation: empty_doc.clone(),
        activate_animation: empty_doc.clone(),
        effect_animation: empty_doc,
        around_animation: None,
        center_icon: None,
    }
}

fn serialize_doc_vector(docs: &[enums::Document]) -> Vec<u8> {
    let mut w = TlWriter::new();
    w.write_vector(docs);
    w.into_bytes()
}

fn sample_user(id: i64, first_name: &str) -> enums::User {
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
        access_hash: Some(id * 11),
        first_name: Some(first_name.to_owned()),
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

fn star_reactions(total: i32) -> types::MessageReactions {
    types::MessageReactions {
        min: false,
        can_see_list: false,
        reactions_as_tags: false,
        results: vec![
            types::ReactionCount {
                chosen_order: Some(0),
                reaction: enums::Reaction::Paid(types::ReactionPaid),
                count: total,
            },
            types::ReactionCount {
                chosen_order: None,
                reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                    emoticon: "⭐".to_owned(),
                }),
                count: 2,
            },
        ],
        recent_reactions: None,
        top_reactors: Some(vec![
            types::MessageReactor {
                top: true,
                my: false,
                anonymous: true,
                peer_id: None,
                count: 12,
            },
            types::MessageReactor {
                top: false,
                my: true,
                anonymous: true,
                peer_id: None,
                count: 5,
            },
        ]),
    }
}

#[test]
fn star_totals_survive_toggling_the_free_star_emoji() {
    const CHANNEL: i64 = 913;
    let chat = ChatId::Channel(CHANNEL);
    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            let peer = enums::Peer::Channel(types::PeerChannel {
                channel_id: CHANNEL,
            });
            let mut channel = channel_record(CHANNEL, "News");
            if let enums::Chat::Channel(c) = &mut channel {
                c.broadcast = true;
                c.megagroup = false;
            }
            if !matches!(req.peer, enums::InputPeer::Channel(ref ch) if ch.channel_id == CHANNEL) {
                return Reply::Result(
                    types::messages::Messages {
                        messages: vec![],
                        topics: vec![],
                        chats: vec![channel],
                        users: vec![],
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::ChannelMessages {
                    inexact: false,
                    pts: 1,
                    count: 1,
                    offset_id_offset: None,
                    messages: vec![text_message(peer, 42, "News", Some(star_reactions(17)))],
                    topics: Vec::new(),
                    chats: vec![channel],
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::messages::SendReaction::from_bytes(body) {
            assert!(
                matches!(req.reaction.as_deref(), Some([enums::Reaction::Emoji(e)]) if e.emoticon == "⭐")
            );
            return Reply::Result(
                types::Updates {
                    updates: vec![],
                    users: vec![],
                    chats: vec![],
                    date: 1_700_000_200,
                    seq: 0,
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    assert!(app.tick_until(|c| c.snapshot_ref().active_chat == Some(CHAT)));
    app.client.dispatch(ClientCommand::OpenChat(Some(chat)));
    assert!(app.tick_until(|c| c.snapshot_ref().active_messages.iter().any(|m| m.id == 42)));
    let post = &app.client.snapshot_ref().active_messages[0];
    assert_eq!(
        post.reactions.len(),
        2,
        "paid Stars and the free star emoji are separate"
    );
    app.client.dispatch(ClientCommand::ToggleReaction {
        chat,
        message_id: 42,
        reaction: ReactionKind::emoji("⭐"),
    });
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_messages[0]
            .reactions
            .iter()
            .any(|r| r.count == 3 && r.chosen)
    }));
    let post = &app.client.snapshot_ref().active_messages[0];
    assert!(post.reactions.iter().any(|r| r.count == 17 && r.chosen));
    assert!(post.reactions.iter().any(|r| matches!(
        r.source, crangram_client::ReactionSource::PaidStars { mine: Some(amount) }
        if amount.get() == 5 && r.reaction_kind().is_none()
    )));
    let mut totals = star_reactions(30);
    totals.results[0].chosen_order = None;
    totals
        .top_reactors
        .as_mut()
        .expect("leaders")
        .retain(|entry| !entry.my);
    let update = types::UpdateMessageReactions {
        peer: enums::Peer::Channel(types::PeerChannel {
            channel_id: CHANNEL,
        }),
        msg_id: 42,
        top_msg_id: None,
        saved_peer_id: None,
        reactions: totals,
    };
    app.deliver(
        enums::Updates::Updates(Box::new(types::Updates {
            updates: vec![enums::Update::MessageReactions(Box::new(update))],
            users: vec![],
            chats: vec![],
            date: 1_700_000_201,
            seq: 0,
        }))
        .to_bytes(),
    );
    let post = &app.client.snapshot_ref().active_messages[0];
    assert!(post.reactions.iter().any(|r| matches!(
        r.source, crangram_client::ReactionSource::PaidStars { mine: None }
        if r.count == 30 && !r.chosen
    )));
}

#[test]
fn the_secret_log_never_restores_a_paid_total_as_a_free_star() {
    use std::collections::HashMap;

    use crangram_client::{
        storage::{StoredSecretMessage, load_secret_messages, save_secret_messages},
        updates::extract_chat_message,
    };
    let _dc = SignedIn::new(|_| Reply::Silence);
    let mut reactions = star_reactions(17);
    reactions.results.push(types::ReactionCount {
        chosen_order: None,
        reaction: enums::Reaction::CustomEmoji(types::ReactionCustomEmoji { document_id: 77 }),
        count: 4,
    });
    let item = text_message(
        enums::Peer::User(types::PeerUser { user_id: 12 }),
        10,
        "Test",
        Some(reactions),
    );
    let message = extract_chat_message(&item, &HashMap::new(), &HashMap::new(), 0)
        .expect("message")
        .message;
    assert!(message.reactions[0].is_paid());
    let stored = StoredSecretMessage {
        message,
        expires_at_ms: None,
    };
    save_secret_messages(42, std::slice::from_ref(&stored)).expect("save");
    let rows = load_secret_messages(42).expect("restore");
    assert_eq!(rows[0].message.reactions, stored.message.reactions[1..]);
}

#[test]
fn invalid_paid_reaction_amounts_never_claim_a_personal_contribution() {
    use crangram_client::{ReactionSource, updates::extract_reactions};
    for total in [-1, 0] {
        assert!(
            extract_reactions(&star_reactions(total))
                .iter()
                .all(|r| !r.is_paid())
        );
    }
    let rows = extract_reactions(&star_reactions(4));
    assert!(matches!(
        rows[0].source,
        ReactionSource::PaidStars { mine: None }
    ));
}

#[test]
fn chat_allowed_reactions_guard_disallowed_and_resolve_custom_emoji() {
    const RESTRICTED_CH: i64 = 910;
    const DISABLED_CH: i64 = 911;
    const CUSTOM_ID: i64 = 777_001;
    let restricted = ChatId::Channel(RESTRICTED_CH);
    let disabled = ChatId::Channel(DISABLED_CH);

    let sent_reactions = Arc::new(Mutex::new(Vec::<Vec<enums::Reaction>>::new()));
    let sent_dc = Arc::clone(&sent_reactions);
    let chats = vec![
        channel_record(RESTRICTED_CH, "Restricted Group"),
        channel_record(DISABLED_CH, "Silent Channel"),
    ];

    let mut app = SignedIn::new(move |body| {
        if let Ok(req) = functions::messages::GetHistory::from_bytes(body) {
            if let enums::InputPeer::Channel(ch) = req.peer {
                let peer = enums::Peer::Channel(types::PeerChannel {
                    channel_id: ch.channel_id,
                });
                let initial_rx =
                    (ch.channel_id == RESTRICTED_CH).then(|| types::MessageReactions {
                        min: false,
                        can_see_list: true,
                        reactions_as_tags: false,
                        results: vec![types::ReactionCount {
                            chosen_order: None,
                            reaction: enums::Reaction::CustomEmoji(types::ReactionCustomEmoji {
                                document_id: CUSTOM_ID,
                            }),
                            count: 2,
                        }],
                        recent_reactions: None,
                        top_reactors: None,
                    });
                return Reply::Result(
                    types::messages::ChannelMessages {
                        inexact: false,
                        pts: 1,
                        count: 1,
                        offset_id_offset: None,
                        messages: vec![text_message(peer, 42, "Post", initial_rx)],
                        topics: Vec::new(),
                        chats: chats.clone(),
                        users: Vec::new(),
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::Messages {
                    messages: Vec::new(),
                    topics: Vec::new(),
                    chats: chats.clone(),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if let Ok(req) = functions::channels::GetFullChannel::from_bytes(body) {
            let cid = match req.channel {
                enums::InputChannel::InputChannel(c) => c.channel_id,
                _ => 0,
            };
            let policy = if cid == RESTRICTED_CH {
                Some(enums::ChatReactions::Some(types::ChatReactionsSome {
                    reactions: vec![
                        enums::Reaction::Emoji(types::ReactionEmoji {
                            emoticon: "🔥".to_owned(),
                        }),
                        enums::Reaction::CustomEmoji(types::ReactionCustomEmoji {
                            document_id: CUSTOM_ID,
                        }),
                    ],
                }))
            } else {
                Some(enums::ChatReactions::None(types::ChatReactionsNone))
            };
            return Reply::Result(channel_full_with_reactions(cid, policy).to_bytes());
        }
        if let Ok(req) = functions::messages::GetCustomEmojiDocuments::from_bytes(body) {
            let docs: Vec<enums::Document> = req
                .document_id
                .into_iter()
                .map(|id| custom_emoji_doc(id, "🚀"))
                .collect();
            return Reply::Result(serialize_doc_vector(&docs));
        }
        if let Ok(req) = functions::messages::SendReaction::from_bytes(body) {
            sent_dc
                .lock()
                .expect("lock")
                .push(req.reaction.unwrap_or_default());
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_700_000_200,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(CHAT)));
    app.client
        .dispatch(ClientCommand::OpenChat(Some(restricted)));
    assert!(app.tick_until(|c| {
        c.snapshot().active_chat == Some(restricted)
            && c.snapshot()
                .active_messages
                .first()
                .and_then(|m| m.reactions.first())
                .is_some_and(|r| r.custom_emoji_id() == Some(CUSTOM_ID) && r.emoji == "🚀")
    }));

    // Load policy via chat info -> verifies AllowedReactions::Some and blocks disallowed emoji.
    app.client.dispatch(ClientCommand::OpenChatInfo(restricted));
    assert!(app.tick_until(|c| {
        matches!(
            c.snapshot().active_chat_reactions,
            AllowedReactions::Some(ref list) if list.len() == 2
        )
    }));

    app.client.dispatch(ClientCommand::ToggleReaction {
        chat: restricted,
        message_id: 42,
        reaction: ReactionKind::emoji("👍"),
    });
    app.client.tick();
    assert!(sent_reactions.lock().expect("lock").is_empty());
    assert!(
        app.client
            .snapshot()
            .status_banner
            .as_deref()
            .is_some_and(|b| b.contains("not allowed"))
    );

    // Allowed custom emoji sends ReactionCustomEmoji and updates local count + chosen state.
    app.client.dispatch(ClientCommand::ToggleReaction {
        chat: restricted,
        message_id: 42,
        reaction: ReactionKind::CustomEmoji(CUSTOM_ID),
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .active_messages
            .first()
            .and_then(|m| m.reactions.first())
            .is_some_and(|r| r.chosen && r.count == 3 && r.emoji == "🚀")
    }));
    assert_eq!(sent_reactions.lock().expect("lock").len(), 1);
    assert!(matches!(
        sent_reactions.lock().expect("lock")[0].as_slice(),
        [enums::Reaction::CustomEmoji(c)] if c.document_id == CUSTOM_ID
    ));

    // Disabled chat blocks reactions locally with zero SendReaction RPCs.
    app.client.dispatch(ClientCommand::OpenChat(Some(disabled)));
    assert!(app.tick_until(|c| c.snapshot().active_chat == Some(disabled)));
    app.client.dispatch(ClientCommand::OpenChatInfo(disabled));
    assert!(app.tick_until(|c| c.snapshot().active_chat_reactions == AllowedReactions::None));

    app.client.dispatch(ClientCommand::ToggleReaction {
        chat: disabled,
        message_id: 42,
        reaction: ReactionKind::emoji("🔥"),
    });
    app.client.tick();
    assert_eq!(sent_reactions.lock().expect("lock").len(), 1);
}

#[test]
fn catalog_default_reaction_and_paginated_participant_list_handle_filters_and_errors() {
    let fail_default = Arc::new(Mutex::new(true));
    let fail_def_dc = Arc::clone(&fail_default);
    let fail_page2 = Arc::new(Mutex::new(true));
    let fail_p2_dc = Arc::clone(&fail_page2);
    let seen_filters = Arc::new(Mutex::new(Vec::<Option<enums::Reaction>>::new()));
    let filters_dc = Arc::clone(&seen_filters);

    let mut app = SignedIn::new(move |body| {
        if functions::messages::GetAvailableReactions::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::AvailableReactions::AvailableReactions(
                    types::messages::AvailableReactions {
                        hash: 99,
                        reactions: vec![
                            available_reaction_entry("👍", "Thumbs Up", false, false),
                            available_reaction_entry("🔥", "Fire", false, false),
                            available_reaction_entry("🤩", "Premium Star", false, true),
                            available_reaction_entry("💤", "Inactive", true, false),
                        ],
                    },
                )
                .to_bytes(),
            );
        }
        if functions::messages::GetRecentReactions::from_bytes(body).is_ok() {
            return Reply::Result(
                enums::messages::Reactions::Reactions(types::messages::Reactions {
                    hash: 77,
                    reactions: vec![enums::Reaction::Emoji(types::ReactionEmoji {
                        emoticon: "🔥".to_owned(),
                    })],
                })
                .to_bytes(),
            );
        }
        if functions::messages::SetDefaultReaction::from_bytes(body).is_ok() {
            let mut fail = fail_def_dc.lock().expect("lock");
            if *fail {
                *fail = false;
                return Reply::Error(400, "REACTION_INVALID".to_owned());
            }
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = functions::messages::GetMessageReactionsList::from_bytes(body) {
            filters_dc.lock().expect("lock").push(req.reaction.clone());
            if req.reaction.is_some() {
                return Reply::Result(
                    types::messages::MessageReactionsList {
                        count: 1,
                        reactions: vec![types::MessagePeerReaction {
                            big: false,
                            unread: false,
                            my: false,
                            peer_id: enums::Peer::User(types::PeerUser { user_id: 202 }),
                            date: 1_700_000_500,
                            reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                                emoticon: "🔥".to_owned(),
                            }),
                        }],
                        chats: Vec::new(),
                        users: vec![sample_user(202, "Mila")],
                        next_offset: None,
                    }
                    .to_bytes(),
                );
            }
            if req.offset.as_deref() == Some("cursor_2") {
                let mut fail = fail_p2_dc.lock().expect("lock");
                if *fail {
                    *fail = false;
                    return Reply::Error(500, "RPC_CALL_FAIL".to_owned());
                }
                return Reply::Result(
                    types::messages::MessageReactionsList {
                        count: 2,
                        reactions: vec![types::MessagePeerReaction {
                            big: false,
                            unread: false,
                            my: false,
                            peer_id: enums::Peer::User(types::PeerUser { user_id: 202 }),
                            date: 1_700_000_500,
                            reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                                emoticon: "🔥".to_owned(),
                            }),
                        }],
                        chats: Vec::new(),
                        users: vec![sample_user(202, "Mila")],
                        next_offset: None,
                    }
                    .to_bytes(),
                );
            }
            return Reply::Result(
                types::messages::MessageReactionsList {
                    count: 2,
                    reactions: vec![types::MessagePeerReaction {
                        big: false,
                        unread: false,
                        my: true,
                        peer_id: enums::Peer::User(types::PeerUser { user_id: 5 }),
                        date: 1_700_000_400,
                        reaction: enums::Reaction::Emoji(types::ReactionEmoji {
                            emoticon: "👍".to_owned(),
                        }),
                    }],
                    chats: Vec::new(),
                    users: vec![sample_user(5, "Self")],
                    next_offset: Some("cursor_2".to_owned()),
                }
                .to_bytes(),
            );
        }
        Reply::Silence
    });

    // 1. Catalog loads recent + available reactions (excluding inactive, flagging premium).
    app.client.dispatch(ClientCommand::LoadReactionCatalog);
    assert!(app.tick_until(|c| {
        let cat = &c.snapshot().reaction_catalog;
        !cat.loading && cat.recent.len() == 1 && cat.available.len() == 3
    }));
    let free_defaults = app.client.snapshot().reaction_catalog.default_choices();
    assert_eq!(free_defaults.len(), 2);

    // 2. Default quick reaction keeps prior value on error, updates + persists on confirmation.
    app.client
        .dispatch(ClientCommand::SetDefaultReaction(ReactionKind::emoji("🔥")));
    assert!(app.tick_until(|c| {
        let cat = &c.snapshot().reaction_catalog;
        !cat.saving_default && cat.error.is_some()
    }));
    assert_eq!(
        app.client.snapshot().reaction_catalog.default_reaction,
        ReactionKind::emoji("👍")
    );

    app.client
        .dispatch(ClientCommand::SetDefaultReaction(ReactionKind::emoji("🔥")));
    assert!(app.tick_until(|c| {
        let cat = &c.snapshot().reaction_catalog;
        !cat.saving_default
            && cat.error.is_none()
            && cat.default_reaction == ReactionKind::emoji("🔥")
    }));
    assert_eq!(
        crangram_client::storage::load_default_reaction().expect("stored default"),
        Some(ReactionKind::emoji("🔥"))
    );

    // 3. Participant list paginates, preserves page 1 on page 2 error, and supports emoji filter.
    app.client.dispatch(ClientCommand::LoadMessageReactions {
        chat: CHAT,
        message_id: 12,
        filter: None,
        offset: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot().message_reactions.as_ref().is_some_and(|v| {
            !v.loading && v.entries.len() == 1 && v.next_offset.as_deref() == Some("cursor_2")
        })
    }));

    // Page 2 error preserves page 1 entry and exposes error.
    app.client.dispatch(ClientCommand::LoadMessageReactions {
        chat: CHAT,
        message_id: 12,
        filter: None,
        offset: Some("cursor_2".to_owned()),
    });
    assert!(app.tick_until(|c| {
        c.snapshot()
            .message_reactions
            .as_ref()
            .is_some_and(|v| !v.loading && v.error.is_some() && v.entries.len() == 1)
    }));

    // Retry page 2 appends second participant cleanly.
    app.client.dispatch(ClientCommand::LoadMessageReactions {
        chat: CHAT,
        message_id: 12,
        filter: None,
        offset: Some("cursor_2".to_owned()),
    });
    assert!(app.tick_until(|c| {
        c.snapshot().message_reactions.as_ref().is_some_and(|v| {
            !v.loading && v.error.is_none() && v.entries.len() == 2 && v.next_offset.is_none()
        })
    }));

    // Filtering by 🔥 sends filtered RPC and replaces list with matching reactor.
    app.client.dispatch(ClientCommand::LoadMessageReactions {
        chat: CHAT,
        message_id: 12,
        filter: Some(ReactionKind::emoji("🔥")),
        offset: None,
    });
    assert!(app.tick_until(|c| {
        c.snapshot().message_reactions.as_ref().is_some_and(|v| {
            !v.loading
                && v.filter == Some(ReactionKind::emoji("🔥"))
                && v.entries.len() == 1
                && v.entries[0].display_name == "Mila"
        })
    }));
    assert!(matches!(
        seen_filters.lock().expect("lock").last(),
        Some(Some(enums::Reaction::Emoji(e))) if e.emoticon == "🔥"
    ));
}

#[test]
fn visible_inline_emoji_resolve_once_and_publish_embedded_previews_only_for_requested_ids() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&requests);
    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetCustomEmojiDocuments::from_bytes(query) {
            calls.lock().expect("calls").push(req.document_id);
            let documents = [93, 94].map(|id| {
                let mut doc = custom_emoji_doc(id, "🍀");
                if let enums::Document::Document(d) = &mut doc {
                    d.thumbs = Some(vec![enums::PhotoSize::PhotoCachedSize(Box::new(
                        types::PhotoCachedSize {
                            r#type: "s".into(),
                            w: 24,
                            h: 24,
                            bytes: vec![2, 4, 8],
                        },
                    ))]);
                }
                doc
            });
            return Reply::Result(serialize_doc_vector(&documents));
        }
        Reply::Silence
    });
    let load = |chat| ClientCommand::LoadInlineEmoji {
        chat,
        documents: vec![93, 93],
    };
    app.client.dispatch(load(ChatId::Secret(1)));
    app.client.tick();
    assert!(requests.lock().expect("requests").is_empty());
    app.client.dispatch(load(CHAT));
    app.client.dispatch(load(CHAT));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .effects_dice_emoji
            .inline_thumbnails
            .contains_key(&93)
    }));
    app.client.dispatch(load(CHAT));
    app.client.tick();
    let snap = app.client.snapshot_ref();
    let previews = &snap.effects_dice_emoji.inline_thumbnails;
    assert_eq!(previews.len(), 1);
    assert_eq!(previews[&93].as_slice(), &[2, 4, 8]);
    assert_eq!(requests.lock().expect("requests").as_slice(), &[vec![93]]);
}
