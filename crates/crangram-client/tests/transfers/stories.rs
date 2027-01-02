//! Telegram Stories tray, viewer, replies, reactions, read receipts, view counts, mute, reporting
//! (`B04`), plus media-uploaded publishing, editing, deletion, archive, highlights, and paginated
//! viewer lists (`B05`) exercised through public `TelegramClient` commands.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::{
    ChatId, ClientCommand, DEFAULT_STORY_PERIOD_SECS, StoryAudience, StoryCollectionKind,
    StoryDraft, StoryEditDraft, StoryMuteAction, StoryPinAction, StoryStepDirection,
    StoryViewersPage,
};
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::SendMessage,
            stories::{
                DeleteStories, EditStory, GetAllStories, GetPinnedStories, GetStoriesArchive,
                GetStoryViewsList, IncrementStoryViews, ReadStories, Report, SendReaction,
                SendStory, TogglePeerStoriesHidden, TogglePinned,
            },
            upload::SaveFilePart,
        },
        types,
    },
};

use super::support::{Reply, SignedIn};

fn sample_user(id: i64, first: &str, self_user: bool) -> enums::User {
    enums::User::User(Box::new(types::User {
        self_: self_user,
        contact: !self_user,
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
        access_hash: Some(id * 100),
        first_name: Some(first.into()),
        last_name: None,
        username: Some(first.to_ascii_lowercase()),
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

pub(super) fn broadcast_story(id: i32, now: i32, media: enums::MessageMedia) -> enums::StoryItem {
    let mut story = sample_story(id, "Broadcast", true, true);
    if let enums::StoryItem::StoryItem(row) = &mut story {
        row.date = now;
        row.expire_date = now + DEFAULT_STORY_PERIOD_SECS;
        *row.media = media;
    }
    story
}

fn sample_story(id: i32, caption: &str, out: bool, pinned: bool) -> enums::StoryItem {
    let now = cranpose_services::unix_time_secs() as i32;
    enums::StoryItem::StoryItem(Box::new(types::StoryItem {
        pinned,
        public: true,
        close_friends: false,
        min: false,
        noforwards: false,
        edited: false,
        contacts: false,
        selected_contacts: false,
        out,
        id,
        date: now,
        from_id: None,
        fwd_from: None,
        expire_date: now + DEFAULT_STORY_PERIOD_SECS,
        caption: Some(caption.to_owned()),
        entities: None,
        media: Box::new(enums::MessageMedia::Empty(types::MessageMediaEmpty)),
        media_areas: None,
        privacy: None,
        views: Some(types::StoryViews {
            has_viewers: out,
            views_count: 14,
            forwards_count: Some(2),
            reactions: None,
            reactions_count: Some(3),
            recent_viewers: None,
        }),
        sent_reaction: None,
        albums: None,
        music: None,
    }))
}

fn expired_item(id: i32) -> enums::StoryItem {
    let mut item = sample_story(id, "Edited caption", true, true);
    if let enums::StoryItem::StoryItem(row) = &mut item {
        row.expire_date = cranpose_services::unix_time_secs() as i32 - 1;
        row.date = row.expire_date - DEFAULT_STORY_PERIOD_SECS;
    }
    item
}

fn empty_updates_bytes() -> Vec<u8> {
    enums::Updates::Updates(Box::new(types::Updates {
        updates: vec![],
        users: vec![],
        chats: vec![],
        date: 1_700_000_200,
        seq: 1,
    }))
    .to_bytes()
}

fn default_stealth() -> types::StoriesStealthMode {
    types::StoriesStealthMode {
        active_until_date: None,
        cooldown_until_date: None,
    }
}

#[test]
fn stories_tray_viewer_read_views_react_reply_mute_and_report() {
    let read_calls = Arc::new(AtomicUsize::new(0));
    let view_inc_calls = Arc::new(AtomicUsize::new(0));
    let reply_calls = Arc::new(AtomicUsize::new(0));
    let read_dc = Arc::clone(&read_calls);
    let view_dc = Arc::clone(&view_inc_calls);
    let reply_dc = Arc::clone(&reply_calls);

    let alice_id = 401i64;
    let alice = ChatId::User(alice_id);

    let mut app = SignedIn::new(move |data| {
        if GetAllStories::from_bytes(data).is_ok() {
            let resp =
                enums::stories::AllStories::AllStories(Box::new(types::stories::AllStories {
                    has_more: false,
                    count: 1,
                    state: "tray_v1".into(),
                    peer_stories: vec![types::PeerStories {
                        peer: enums::Peer::User(types::PeerUser { user_id: alice_id }),
                        max_read_id: Some(10),
                        stories: vec![
                            sample_story(10, "Already read", false, false),
                            sample_story(11, "Fresh sunrise", false, false),
                        ],
                    }],
                    chats: vec![],
                    users: vec![sample_user(alice_id, "Alice", false)],
                    stealth_mode: default_stealth(),
                }));
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = ReadStories::from_bytes(data) {
            assert_eq!(req.max_id, 11);
            read_dc.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(vec![11i32].to_bytes());
        }
        if let Ok(req) = IncrementStoryViews::from_bytes(data) {
            assert_eq!(req.id, vec![11]);
            view_dc.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendReaction::from_bytes(data) {
            assert_eq!(req.story_id, 11);
            assert!(matches!(
                req.reaction,
                enums::Reaction::Emoji(ref e) if e.emoticon == "🔥"
            ));
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = SendMessage::from_bytes(data) {
            assert_eq!(req.message, "Awesome shot!");
            assert!(matches!(
                req.reply_to,
                Some(enums::InputReplyTo::Story(ref s)) if s.story_id == 11
            ));
            reply_dc.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = TogglePeerStoriesHidden::from_bytes(data) {
            assert!(req.hidden);
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = Report::from_bytes(data) {
            assert_eq!(req.id, vec![11]);
            assert_eq!(req.message, "Spam link");
            return Reply::Result(
                enums::ReportResult::Reported(types::ReportResultReported).to_bytes(),
            );
        }
        Reply::Silence
    });

    // 1. Load stories tray.
    app.client.dispatch(ClientCommand::LoadStoriesTray {
        hidden: false,
        next_page: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().stories.peers.is_empty()));
    assert_eq!(app.client.snapshot_ref().stories.peers[0].title, "Alice");
    assert!(app.client.snapshot_ref().stories.peers[0].has_unread());

    // 2. Opening viewer focuses first unread story (#11), marks read, and increments views.
    app.client.dispatch(ClientCommand::OpenStoryViewer {
        peer: alice,
        story_id: None,
    });
    app.client.tick();
    assert!(app.tick_until(|_| {
        read_calls.load(Ordering::SeqCst) == 1 && view_inc_calls.load(Ordering::SeqCst) == 1
    }));
    assert_eq!(
        app.client
            .snapshot_ref()
            .stories
            .viewer
            .as_ref()
            .map(|v| v.story_index),
        Some(1)
    );
    assert!(!app.client.snapshot_ref().stories.peers[0].has_unread());

    // 3. React, reply, mute, and report.
    app.client.dispatch(ClientCommand::ReactToStory {
        peer: alice,
        story_id: 11,
        emoji: Some("🔥".into()),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().stories.peers[0].stories[1]
            .sent_reaction
            .as_deref()
            == Some("🔥")
    }));

    app.client.dispatch(ClientCommand::ReplyToStory {
        peer: alice,
        story_id: 11,
        text: "Awesome shot!".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        reply_calls.load(Ordering::SeqCst) == 1
            && c.snapshot_ref()
                .stories
                .viewer
                .as_ref()
                .is_some_and(|v| !v.reply_sending)
    }));

    app.client.dispatch(ClientCommand::SetPeerStoriesMuted {
        peer: alice,
        action: StoryMuteAction::Mute,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().stories.peers[0].muted));

    app.client.dispatch(ClientCommand::ReportStory {
        peer: alice,
        story_id: 11,
        message: "Spam link".into(),
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .viewer
            .as_ref()
            .is_some_and(|v| v.report_submitted)
    }));

    // 4. Stepping past the last story closes viewer.
    app.client.dispatch(ClientCommand::StepStoryViewer {
        direction: StoryStepDirection::Next,
    });
    app.client.tick();
    assert!(app.client.snapshot_ref().stories.viewer.is_none());
}

#[test]
fn stories_publish_edit_pin_archive_highlights_viewers_pagination_and_delete() {
    let self_id = 5i64;
    let self_peer = ChatId::User(self_id);
    let published_count = Arc::new(AtomicUsize::new(0));
    let pub_dc = Arc::clone(&published_count);

    let mut app = SignedIn::new(move |data| {
        if SaveFilePart::from_bytes(data).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if let Ok(req) = SendStory::from_bytes(data) {
            assert!(req.pinned);
            assert!(req.noforwards);
            assert_eq!(req.period, Some(DEFAULT_STORY_PERIOD_SECS));
            assert_eq!(req.caption.as_deref(), Some("CranGram Launch"));
            assert!(matches!(
                req.privacy_rules.first(),
                Some(enums::InputPrivacyRule::InputPrivacyValueAllowCloseFriends(
                    _
                ))
            ));
            pub_dc.fetch_add(1, Ordering::SeqCst);
            return Reply::Result(empty_updates_bytes());
        }
        if GetAllStories::from_bytes(data).is_ok() {
            let resp =
                enums::stories::AllStories::AllStories(Box::new(types::stories::AllStories {
                    has_more: false,
                    count: 1,
                    state: "self_v1".into(),
                    peer_stories: vec![types::PeerStories {
                        peer: enums::Peer::User(types::PeerUser { user_id: self_id }),
                        max_read_id: Some(77),
                        stories: vec![
                            expired_item(76),
                            sample_story(77, "Original caption", true, false),
                        ],
                    }],
                    chats: vec![],
                    users: vec![sample_user(self_id, "Me", true)],
                    stealth_mode: default_stealth(),
                }));
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = EditStory::from_bytes(data) {
            assert_eq!(req.id, 77);
            assert_eq!(req.caption.as_deref(), Some("Edited caption"));
            assert!(matches!(
                req.privacy_rules.as_ref().and_then(|r| r.first()),
                Some(enums::InputPrivacyRule::InputPrivacyValueAllowContacts(_))
            ));
            return Reply::Result(empty_updates_bytes());
        }
        if let Ok(req) = TogglePinned::from_bytes(data) {
            assert_eq!(req.id, vec![77]);
            assert!(req.pinned);
            return Reply::Result(vec![77i32].to_bytes());
        }
        if GetStoriesArchive::from_bytes(data).is_ok() {
            let resp = types::stories::Stories {
                count: 1,
                stories: vec![sample_story(50, "Archived memory", true, false)],
                pinned_to_top: None,
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        if GetPinnedStories::from_bytes(data).is_ok() {
            let resp = types::stories::Stories {
                count: 1,
                stories: vec![sample_story(77, "Edited caption", true, true)],
                pinned_to_top: Some(vec![77]),
                chats: vec![],
                users: vec![],
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = GetStoryViewsList::from_bytes(data) {
            assert_eq!(req.id, 77);
            let resp = if req.offset.is_empty() {
                types::stories::StoryViewsList {
                    count: 2,
                    views_count: 2,
                    forwards_count: 0,
                    reactions_count: 1,
                    views: vec![enums::StoryView::StoryView(types::StoryView {
                        blocked: false,
                        blocked_my_stories_from: false,
                        user_id: 901,
                        date: 1_700_000_500,
                        reaction: Some(enums::Reaction::Emoji(types::ReactionEmoji {
                            emoticon: "❤️".into(),
                        })),
                    })],
                    chats: vec![],
                    users: vec![sample_user(901, "ViewerOne", false)],
                    next_offset: Some("v_page2".into()),
                }
            } else {
                assert_eq!(req.offset, "v_page2");
                types::stories::StoryViewsList {
                    count: 2,
                    views_count: 2,
                    forwards_count: 0,
                    reactions_count: 1,
                    views: vec![
                        enums::StoryView::StoryView(types::StoryView {
                            blocked: false,
                            blocked_my_stories_from: false,
                            user_id: 901,
                            date: 1_700_000_500,
                            reaction: None,
                        }),
                        enums::StoryView::StoryView(types::StoryView {
                            blocked: false,
                            blocked_my_stories_from: false,
                            user_id: 902,
                            date: 1_700_000_600,
                            reaction: None,
                        }),
                    ],
                    chats: vec![],
                    users: vec![sample_user(902, "ViewerTwo", false)],
                    next_offset: None,
                }
            };
            return Reply::Result(resp.to_bytes());
        }
        if let Ok(req) = DeleteStories::from_bytes(data) {
            assert_eq!(req.id, vec![77]);
            return Reply::Result(vec![77i32].to_bytes());
        }
        Reply::Silence
    });

    // 1. Publish a photo story through the real chunked upload queue.
    app.client
        .dispatch(ClientCommand::PublishStory(Box::new(StoryDraft {
            media_bytes: vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4],
            file_name: "launch.png".into(),
            mime_type: "image/png".into(),
            caption: "CranGram Launch".into(),
            audience: StoryAudience::CloseFriends,
            period_secs: DEFAULT_STORY_PERIOD_SECS,
            pinned: true,
            noforwards: true,
            overlays: Default::default(),
            repost_source: None,
        })));
    app.client.tick();
    assert!(app.tick_until(|c| {
        published_count.load(Ordering::SeqCst) == 1
            && c.snapshot_ref().stories.publish_completed_seq == 1
            && !c.snapshot_ref().stories.publishing
    }));

    // 2. Load self story into tray, open viewer, edit caption + audience, and pin to highlights.
    app.client.dispatch(ClientCommand::LoadStoriesTray {
        hidden: false,
        next_page: false,
    });
    app.client.tick();
    assert!(app.tick_until(|c| !c.snapshot_ref().stories.peers.is_empty()));

    app.client.dispatch(ClientCommand::OpenStoryViewer {
        peer: self_peer,
        story_id: Some(77),
    });
    app.client.tick();

    app.client
        .dispatch(ClientCommand::EditStory(Box::new(StoryEditDraft {
            peer: self_peer,
            story_id: 77,
            caption: "Edited caption".into(),
            audience: StoryAudience::Contacts,
            overlays: Default::default(),
        })));
    app.client.tick();
    assert!(app.tick_until(|c| {
        let s = &c.snapshot_ref().stories.peers[0].stories[0];
        s.edited && s.caption == "Edited caption" && s.audience == StoryAudience::Contacts
    }));

    app.client.dispatch(ClientCommand::ToggleStoryHighlight {
        peer: self_peer,
        story_id: 77,
        action: StoryPinAction::Pin,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().stories.peers[0].stories[0].pinned));

    // 3. Load paginated viewer list (page 1 + page 2 with deduplication).
    app.client.dispatch(ClientCommand::LoadStoryViewers {
        peer: self_peer,
        story_id: 77,
        page: StoryViewersPage::FirstPage,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .viewer
            .as_ref()
            .and_then(|v| v.viewers.as_ref())
            .is_some_and(|vs| !vs.loading && vs.viewers.len() == 1)
    }));
    assert_eq!(
        app.client
            .snapshot_ref()
            .stories
            .viewer
            .as_ref()
            .and_then(|v| v.viewers.as_ref())
            .expect("viewers page 1")
            .viewers[0]
            .display_name,
        "ViewerOne"
    );

    app.client.dispatch(ClientCommand::LoadStoryViewers {
        peer: self_peer,
        story_id: 77,
        page: StoryViewersPage::NextPage,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref()
            .stories
            .viewer
            .as_ref()
            .and_then(|v| v.viewers.as_ref())
            .is_some_and(|vs| !vs.loading_more && vs.next_offset.is_none())
    }));
    let vs = app
        .client
        .snapshot_ref()
        .stories
        .viewer
        .as_ref()
        .and_then(|v| v.viewers.as_ref())
        .expect("viewers page 2");
    assert_eq!(vs.viewers.len(), 2);
    assert_eq!(vs.viewers[1].display_name, "ViewerTwo");

    // 4. Archive & Highlights collections load cleanly.
    app.client.dispatch(ClientCommand::OpenStoryCollection {
        kind: StoryCollectionKind::Archive,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().stories.archive_stories.len() == 1));
    assert_eq!(
        app.client.snapshot_ref().stories.archive_stories[0].caption,
        "Archived memory"
    );

    app.client.dispatch(ClientCommand::OpenStoryCollection {
        kind: StoryCollectionKind::Highlights,
    });
    app.client.tick();
    assert!(app.tick_until(|c| c.snapshot_ref().stories.highlight_stories.len() == 1));

    // Expiry withdraws the active copy. A saved story opens independently.
    app.deliver(
        types::UpdateShort {
            date: cranpose_services::unix_time_secs() as i32,
            update: types::UpdateStory {
                peer: enums::Peer::User(types::PeerUser { user_id: self_id }),
                story: expired_item(77),
            }
            .into(),
        }
        .to_bytes(),
    );
    let state = &app.client.snapshot_ref().stories;
    assert!(state.peers.is_empty());
    assert!(state.viewer.is_none());
    assert_eq!(state.highlight_stories[0].id, 77);
    app.client.dispatch(ClientCommand::OpenStoryViewer {
        peer: self_peer,
        story_id: Some(77),
    });
    app.client.tick();
    let state = &app.client.snapshot_ref().stories;
    assert!(state.peers.is_empty());
    let viewer = state.viewer.as_ref().expect("saved story");
    assert_eq!(
        viewer.source(&state.peers).expect("highlight").stories[viewer.story_index].id,
        77
    );

    // An explicit deletion also closes the saved viewer.
    app.client.dispatch(ClientCommand::DeleteStory {
        peer: self_peer,
        story_id: 77,
    });
    app.client.tick();
    assert!(app.tick_until(|c| {
        c.snapshot_ref().stories.peers.is_empty()
            && c.snapshot_ref().stories.highlight_stories.is_empty()
            && c.snapshot_ref().stories.viewer.is_none()
    }));
}

#[test]
fn tray_refresh_preserves_the_selected_broadcast_and_drops_an_ended_call() {
    let peer = ChatId::User(401);
    let owner = || enums::Peer::User(types::PeerUser { user_id: 401 });
    let now = cranpose_services::unix_time_secs() as i32;
    let stream = |id, date| {
        let media = types::MessageMediaVideoStream {
            rtmp_stream: true,
            call: enums::InputGroupCall::InputGroupCall(types::InputGroupCall {
                id: 950,
                access_hash: 951,
            }),
        }
        .into();
        let mut story = broadcast_story(id, date, media);
        if let enums::StoryItem::StoryItem(row) = &mut story {
            row.out = false;
        }
        story
    };
    let mut page = 0;
    let mut app = SignedIn::new(move |data| {
        if GetAllStories::from_bytes(data).is_err() {
            return Reply::Silence;
        }
        page += 1;
        let mut stories = vec![stream(21, now), stream(22, now - DEFAULT_STORY_PERIOD_SECS)];
        if page > 1 {
            stories.insert(0, sample_story(20, "Before the stream", false, false));
        }
        let result = enums::stories::AllStories::AllStories(Box::new(types::stories::AllStories {
            has_more: false,
            count: 1,
            state: format!("page-{page}"),
            peer_stories: vec![types::PeerStories {
                peer: owner(),
                max_read_id: Some(19),
                stories,
            }],
            chats: vec![],
            users: vec![sample_user(401, "Alice", false)],
            stealth_mode: default_stealth(),
        }))
        .to_bytes();
        if page == 3 {
            let ended = types::UpdateShort {
                update: types::UpdateGroupCall {
                    live_story: true,
                    peer: Some(owner()),
                    call: enums::GroupCall::Discarded(types::GroupCallDiscarded {
                        id: 950,
                        access_hash: 951,
                        duration: 90,
                    }),
                }
                .into(),
                date: now,
            }
            .to_bytes();
            return Reply::UpdateAndResult(ended, result);
        }
        Reply::Result(result)
    });
    let load = || ClientCommand::LoadStoriesTray {
        hidden: false,
        next_page: false,
    };
    app.client.dispatch(load());
    assert!(
        app.tick_until(|c| c.snapshot_ref().stories.tray_state_token.as_deref() == Some("page-1"))
    );
    let row = &app.client.snapshot_ref().stories.peers[0];
    let broadcast = row.live_story().expect("incoming stream");
    assert_eq!(broadcast.target.id, 21);
    app.client.dispatch(ClientCommand::OpenStoryViewer {
        peer,
        story_id: Some(broadcast.target.id),
    });
    app.client.dispatch(load());
    assert!(
        app.tick_until(|c| c.snapshot_ref().stories.tray_state_token.as_deref() == Some("page-2"))
    );
    let state = &app.client.snapshot_ref().stories;
    assert_eq!(state.viewer.as_ref().expect("stream").story_index, 1);
    assert!(!app.client.snapshot_ref().group_call.open);
    app.client.dispatch(load());
    assert!(
        app.tick_until(|c| c.snapshot_ref().stories.tray_state_token.as_deref() == Some("page-3"))
    );
    let state = &app.client.snapshot_ref().stories;
    assert!(state.viewer.is_none());
    assert!(state.peers[0].live_story().is_none());
    assert_eq!(state.peers[0].stories.len(), 1);
    assert_eq!(state.peers[0].stories[0].id, 20);
}
