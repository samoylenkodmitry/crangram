//! End-to-end client tests for shared folder invitations, invite previews,
//! post-join updates, and selective leaving (`D02`).

use std::sync::{Arc, Mutex};

use crangram_client::{ChatId, ClientCommand};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{enums, functions, types},
};

use super::support::{Reply, SignedIn, blobs::lock};

fn sample_channel(id: i64, access_hash: i64, title: &str, username: &str) -> enums::Chat {
    enums::Chat::Channel(Box::new(types::Channel {
        creator: false,
        left: false,
        broadcast: true,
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
        broadcast_messages_allowed: false,
        monoforum: false,
        forum_tabs: false,
        in_news: false,
        forum_sidebar: false,
        id,
        access_hash: Some(access_hash),
        title: title.into(),
        username: Some(username.into()),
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

fn sample_dialog(peer: enums::Peer) -> enums::Dialog {
    enums::Dialog::Dialog(Box::new(types::Dialog {
        pinned: false,
        unread_mark: false,
        view_forum_as_messages: false,
        spam: false,
        peer,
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
        folder_id: None,
        ttl_period: None,
    }))
}

fn empty_updates() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_200,
        seq: 1,
    }))
    .to_bytes()
}

fn sample_filters() -> types::messages::DialogFilters {
    types::messages::DialogFilters {
        tags_enabled: false,
        filters: vec![
            enums::DialogFilter::Default(types::DialogFilterDefault),
            enums::DialogFilter::DialogFilter(Box::new(types::DialogFilter {
                contacts: false,
                non_contacts: false,
                groups: true,
                broadcasts: true,
                bots: false,
                exclude_muted: false,
                exclude_read: false,
                exclude_archived: false,
                title_noanimate: false,
                id: 2,
                title: types::TextWithEntities {
                    text: "Work".into(),
                    entities: vec![],
                },
                emoticon: None,
                color: None,
                pinned_peers: vec![],
                include_peers: vec![enums::InputPeer::Channel(types::InputPeerChannel {
                    channel_id: 801,
                    access_hash: 8010,
                })],
                exclude_peers: vec![],
            })),
            enums::DialogFilter::Chatlist(Box::new(types::DialogFilterChatlist {
                has_my_invites: true,
                title_noanimate: false,
                id: 3,
                title: types::TextWithEntities {
                    text: "Rust".into(),
                    entities: vec![],
                },
                emoticon: Some("🦀".into()),
                color: None,
                pinned_peers: vec![],
                include_peers: vec![enums::InputPeer::Channel(types::InputPeerChannel {
                    channel_id: 802,
                    access_hash: 8020,
                })],
            })),
        ],
    }
}

#[test]
fn shared_folder_export_edit_revoke_and_invite_preview_join() {
    let exported_calls = Arc::new(Mutex::new(Vec::<(String, usize)>::new()));
    let edited_calls = Arc::new(Mutex::new(Vec::<(String, Option<String>)>::new()));
    let deleted_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let joined_calls = Arc::new(Mutex::new(Vec::<(String, usize)>::new()));

    let exp_srv = Arc::clone(&exported_calls);
    let edit_srv = Arc::clone(&edited_calls);
    let del_srv = Arc::clone(&deleted_calls);
    let join_srv = Arc::clone(&joined_calls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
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
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![
                    sample_dialog(enums::Peer::Channel(types::PeerChannel { channel_id: 801 })),
                    sample_dialog(enums::Peer::Channel(types::PeerChannel { channel_id: 802 })),
                ],
                messages: vec![],
                chats: vec![
                    sample_channel(801, 8010, "Work News", "work_news"),
                    sample_channel(802, 8020, "Rust Lang", "rust_lang"),
                ],
                users: vec![],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if functions::messages::GetDialogFilters::from_bytes(query).is_ok() {
            return Reply::Result(sample_filters().to_bytes());
        }

        if functions::chatlists::GetExportedInvites::from_bytes(query).is_ok() {
            let resp = types::chatlists::ExportedInvites {
                invites: vec![types::ExportedChatlistInvite {
                    title: "Initial".into(),
                    url: "https://t.me/addlist/old_slug".into(),
                    peers: vec![enums::Peer::Channel(types::PeerChannel { channel_id: 801 })],
                }],
                chats: vec![sample_channel(801, 8010, "Work News", "work_news")],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::chatlists::ExportChatlistInvite::from_bytes(query) {
            lock(&exp_srv).push((req.title.clone(), req.peers.len()));
            let resp = types::chatlists::ExportedChatlistInvite {
                filter: enums::DialogFilter::Chatlist(Box::new(types::DialogFilterChatlist {
                    has_my_invites: true,
                    title_noanimate: false,
                    id: 2,
                    title: types::TextWithEntities {
                        text: "Work".into(),
                        entities: vec![],
                    },
                    emoticon: None,
                    color: None,
                    pinned_peers: vec![],
                    include_peers: vec![],
                })),
                invite: types::ExportedChatlistInvite {
                    title: req.title,
                    url: "https://t.me/addlist/new_slug".into(),
                    peers: vec![enums::Peer::Channel(types::PeerChannel { channel_id: 801 })],
                },
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::chatlists::EditExportedInvite::from_bytes(query) {
            lock(&edit_srv).push((req.slug.clone(), req.title.clone()));
            let resp = types::ExportedChatlistInvite {
                title: req.title.unwrap_or_default(),
                url: format!("https://t.me/addlist/{}", req.slug),
                peers: vec![enums::Peer::Channel(types::PeerChannel { channel_id: 801 })],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::chatlists::DeleteExportedInvite::from_bytes(query) {
            lock(&del_srv).push(req.slug);
            return Reply::Result(true.to_bytes());
        }

        if functions::chatlists::CheckChatlistInvite::from_bytes(query).is_ok() {
            let resp = enums::chatlists::ChatlistInvite::ChatlistInvite(Box::new(
                types::chatlists::ChatlistInvite {
                    title_noanimate: false,
                    title: types::TextWithEntities {
                        text: "Design Inspo".into(),
                        entities: vec![],
                    },
                    emoticon: Some("🎨".into()),
                    peers: vec![enums::Peer::Channel(types::PeerChannel { channel_id: 901 })],
                    chats: vec![sample_channel(901, 9010, "UI Daily", "ui_daily")],
                    users: vec![],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::chatlists::JoinChatlistInvite::from_bytes(query) {
            lock(&join_srv).push((req.slug, req.peers.len()));
            return Reply::Result(empty_updates());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        s.folders.iter().any(|f| f.id == 2)
            && s.shared_folders.chatlist_filter_ids.contains(&3)
            && s.dialogs.iter().any(|d| d.id == ChatId::Channel(801))
    }));

    // Load invites for folder 2.
    app.client.dispatch(ClientCommand::LoadFolderInvites(2));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.loading_invites
            && s.shared_folders
                .exported_invites
                .iter()
                .any(|inv| inv.slug == "old_slug")
    }));

    // Overlong label and empty peers rejected locally.
    app.client.dispatch(ClientCommand::ExportFolderInvite {
        filter_id: 2,
        title: "x".repeat(40),
        peers: vec![ChatId::Channel(801)],
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().shared_folders.error.is_some());
    assert!(lock(&exported_calls).is_empty());

    // Export a valid invite link for folder 2.
    app.client.dispatch(ClientCommand::ExportFolderInvite {
        filter_id: 2,
        title: "Work Team".into(),
        peers: vec![ChatId::Channel(801)],
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy
            && s.shared_folders
                .exported_invites
                .iter()
                .any(|inv| inv.slug == "new_slug" && inv.title == "Work Team")
    }));
    assert_eq!(lock(&exported_calls).as_slice(), &[("Work Team".into(), 1)]);

    // Edit invite title in place.
    app.client.dispatch(ClientCommand::EditFolderInvite {
        filter_id: 2,
        slug: "new_slug".into(),
        title: Some("Core Team".into()),
        peers: None,
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy
            && s.shared_folders
                .exported_invites
                .iter()
                .any(|inv| inv.slug == "new_slug" && inv.title == "Core Team")
    }));
    assert_eq!(
        lock(&edited_calls).as_slice(),
        &[("new_slug".into(), Some("Core Team".into()))]
    );

    // Revoke invite link.
    app.client.dispatch(ClientCommand::DeleteFolderInvite {
        filter_id: 2,
        slug: "new_slug".into(),
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy
            && !s
                .shared_folders
                .exported_invites
                .iter()
                .any(|inv| inv.slug == "new_slug")
    }));
    assert_eq!(lock(&deleted_calls).as_slice(), &["new_slug"]);

    // Preview an incoming folder link and join selected chat.
    app.client.dispatch(ClientCommand::PreviewFolderInvite(
        "https://t.me/addlist/join_abc".into(),
    ));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .shared_folders
            .invite_preview
            .as_ref()
            .is_some_and(|p| {
                p.slug == "join_abc"
                    && p.title == "Design Inspo"
                    && p.missing_peers.len() == 1
                    && p.missing_peers[0].chat == ChatId::Channel(901)
            })
    }));

    app.client.dispatch(ClientCommand::JoinFolderInvite {
        slug: "join_abc".into(),
        peers: vec![ChatId::Channel(901)],
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy && s.shared_folders.invite_preview.is_none()
    }));
    assert_eq!(lock(&joined_calls).as_slice(), &[("join_abc".into(), 1)]);
}

#[test]
fn shared_folder_already_joined_preview_updates_leave_and_home_dc_migration() {
    let join_updates = Arc::new(Mutex::new(Vec::<usize>::new()));
    let hide_updates = Arc::new(Mutex::new(0usize));
    let left_peers = Arc::new(Mutex::new(Vec::<usize>::new()));
    let updates_calls = Arc::new(Mutex::new(0usize));

    let join_srv = Arc::clone(&join_updates);
    let hide_srv = Arc::clone(&hide_updates);
    let leave_srv = Arc::clone(&left_peers);
    let upd_srv = Arc::clone(&updates_calls);

    let mut app = SignedIn::new(move |query| {
        if let Ok(req) = functions::messages::GetDialogs::from_bytes(query) {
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
            let dialogs = enums::messages::Dialogs::Dialogs(Box::new(types::messages::Dialogs {
                dialogs: vec![sample_dialog(enums::Peer::Channel(types::PeerChannel {
                    channel_id: 802,
                }))],
                messages: vec![],
                chats: vec![sample_channel(802, 8020, "Rust Lang", "rust_lang")],
                users: vec![],
                topics: None,
            }));
            return Reply::Result(dialogs.to_bytes());
        }

        if functions::messages::GetDialogFilters::from_bytes(query).is_ok() {
            return Reply::Result(sample_filters().to_bytes());
        }

        if functions::chatlists::CheckChatlistInvite::from_bytes(query).is_ok() {
            let resp = enums::chatlists::ChatlistInvite::Already(Box::new(
                types::chatlists::ChatlistInviteAlready {
                    filter_id: 3,
                    already_peers: vec![enums::Peer::Channel(types::PeerChannel {
                        channel_id: 802,
                    })],
                    missing_peers: vec![enums::Peer::Channel(types::PeerChannel {
                        channel_id: 902,
                    })],
                    chats: vec![
                        sample_channel(802, 8020, "Rust Lang", "rust_lang"),
                        sample_channel(902, 9020, "Async Rust", "async_rust"),
                    ],
                    users: vec![],
                },
            ));
            return Reply::Result(resp.to_bytes());
        }

        if functions::chatlists::GetChatlistUpdates::from_bytes(query).is_ok() {
            let mut n = lock(&upd_srv);
            *n += 1;
            if *n == 3 {
                return Reply::Error(303, "USER_MIGRATE_3".into());
            }
            let resp = types::chatlists::ChatlistUpdates {
                missing_peers: vec![enums::Peer::Channel(types::PeerChannel { channel_id: 902 })],
                chats: vec![sample_channel(902, 9020, "Async Rust", "async_rust")],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }

        if let Ok(req) = functions::chatlists::JoinChatlistUpdates::from_bytes(query) {
            lock(&join_srv).push(req.peers.len());
            return Reply::Result(empty_updates());
        }

        if functions::chatlists::HideChatlistUpdates::from_bytes(query).is_ok() {
            *lock(&hide_srv) += 1;
            return Reply::Result(true.to_bytes());
        }

        if functions::chatlists::GetLeaveChatlistSuggestions::from_bytes(query).is_ok() {
            let peers = vec![enums::Peer::Channel(types::PeerChannel { channel_id: 802 })];
            return Reply::Result(peers.to_bytes());
        }

        if let Ok(req) = functions::chatlists::LeaveChatlist::from_bytes(query) {
            lock(&leave_srv).push(req.peers.len());
            return Reply::Result(empty_updates());
        }

        Reply::Silence
    });

    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .shared_folders
            .chatlist_filter_ids
            .contains(&3)
    }));

    // 1. Preview already-joined shared folder invite via tg://addlist?slug=...
    app.client.dispatch(ClientCommand::PreviewFolderInvite(
        "tg://addlist?slug=already_xyz".into(),
    ));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .shared_folders
            .invite_preview
            .as_ref()
            .is_some_and(|p| {
                p.existing_filter_id == Some(3)
                    && p.already_peers.len() == 1
                    && p.missing_peers.len() == 1
            })
    }));
    app.client
        .dispatch(ClientCommand::DismissFolderInvitePreview);
    app.client.tick();
    assert!(
        app.client
            .snapshot_ref()
            .shared_folders
            .invite_preview
            .is_none()
    );

    // 2. Check updates for folder 3 and join newly added channel 902.
    app.client.dispatch(ClientCommand::CheckFolderUpdates(3));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .shared_folders
            .updates
            .as_ref()
            .is_some_and(|u| u.filter_id == 3 && u.missing_peers.len() == 1)
    }));
    app.client.dispatch(ClientCommand::JoinFolderUpdates {
        filter_id: 3,
        peers: vec![ChatId::Channel(902)],
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy && s.shared_folders.updates.is_none()
    }));
    assert_eq!(lock(&join_updates).as_slice(), &[1]);

    // 3. Check updates again and dismiss them with HideChatlistUpdates.
    app.client.dispatch(ClientCommand::CheckFolderUpdates(3));
    assert!(app.tick_until(|c| c.snapshot_ref().shared_folders.updates.is_some()));
    app.client.dispatch(ClientCommand::HideFolderUpdates(3));
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy && s.shared_folders.updates.is_none()
    }));
    assert_eq!(*lock(&hide_updates), 1);

    // 4. Load leave suggestions and leave shared folder with selected channel 802.
    app.client
        .dispatch(ClientCommand::LoadLeaveFolderSuggestions(3));
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .shared_folders
            .leave_suggestions
            .as_ref()
            .is_some_and(|l| l.filter_id == 3 && l.suggested_peers.len() == 1)
    }));
    app.client.dispatch(ClientCommand::LeaveSharedFolder {
        filter_id: 3,
        peers: vec![ChatId::Channel(802)],
    });
    assert!(app.tick_until(|c| {
        let s = c.snapshot_ref();
        !s.shared_folders.busy && s.shared_folders.leave_suggestions.is_none()
    }));
    assert_eq!(lock(&left_peers).as_slice(), &[1]);

    // 5. Home DC migration clears loading_updates via auth::migrate_home_dc.
    app.client.dispatch(ClientCommand::CheckFolderUpdates(3));
    assert!(app.tick_until(|c| {
        c.snapshot_ref().active_dc_id == 3 && !c.snapshot_ref().shared_folders.loading_updates
    }));
}
