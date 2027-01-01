//! Headless UI tests for Parity Wave 3A (12 previously `Unverified` README rows):
//! - `L166` Restrict forwarding in a private chat (consent request card & profile toggle)
//! - `L232` Choose the default folder at launch
//! - `L263` Search for related channels from a result & compare global vs channel suggestions
//! - `L322` Edit complex rich text visually (heading, table, list, embedded media, undo after paste)
//! - `L480` Assign and reassign a checklist task via member picker
//! - `L481` Reply to one checklist item surviving task reorder
//! - `L506` Play synchronized interactive emoji (full motion, reduced motion, repeated taps)
//! - `L536` Edit an existing GIF before sending (opens MediaEditorDialog)
//! - `L616` Trim the start and end of a voice note (adjustable handles + final duration)
//! - `L775` Choose alternate topic tab layouts (Vertical List always available + Top Tabs / Bottom Strip)
//! - `L854` See a private bot response inside a group (Only visible to you + Dismiss)
//! - `L855` Confirm an interactive button destination (External URL, Copy Text, protected Bot Callback)

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ChatInfoView, ChatMessage, ChecklistItemView, ClientCommand, CommunityDiscoveryState,
    CommunityDiscoveryTab, DeliveryState, DialogSummary, EphemeralButton, EphemeralButtonAction,
    EphemeralMessageRole, EphemeralPostItem, FolderRule, ForumTopicLayout, ForumTopicSummary,
    GroupEphemeralState, InlineButtonAction, InlineKeyboardButton, InteractiveEmojiPlayback,
    MentionCandidate, MessageAttachment, MessageInlineKeyboard, PrivateNoForwardsState,
    RecommendedChannelSummary, ReplyExcerpt, RichDocumentComposer, RichDocumentsState,
    SavedGifItem, SharedMediaTab, VoiceRecorderSnapshot, VoiceRecordingPhase,
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{
    AccessibilityOptions, CompositionLocalProvider, local_accessibility_options, local_uri_handler,
};
use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
use cranpose_services::{UriHandler, UriHandlerError};
use cranpose_testing::{RobotTestRule, TestRenderer, create_headless_robot_test};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn sample_message(id: i64, outgoing: bool, text: &str) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: Some(if outgoing { ChatId::User(99) } else { CHAT }),
        sender_name: if outgoing { "You" } else { "Alice" }.into(),
        outgoing,
        text: text.into(),
        entities: vec![],
        date: 1_760_000_000 + id as i32,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Read,
        reactions: vec![],
        attachment: None,
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

fn render_with_custom_env(
    snapshot: crangram_client::AppSnapshot,
    overlays: PreviewOverlays,
    accessibility: AccessibilityOptions,
    record: impl Fn(ClientCommand) + 'static,
) -> RobotTestRule<TestRenderer> {
    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(record));
    let mut robot = create_headless_robot_test(480, 800, move || {
        CompositionLocalProvider(
            [local_accessibility_options().provides(accessibility)],
            || {
                ProvideViewModelStore(store.clone(), || {
                    CrangramPreview(snapshot.clone(), overlays);
                });
            },
        );
    });
    robot.wait_for_motion();
    robot
}

#[test]
fn private_chat_no_forwards_request_and_profile_card_dispatch_consent_and_reversal() {
    let mut snap = conversation();
    let mut req_msg = sample_message(40, false, "Requested to restrict sharing");
    req_msg.attachment = Some(MessageAttachment::NoForwardsRequest {
        prev_enabled: false,
        new_enabled: true,
        expired: false,
    });
    snap.active_messages = vec![req_msg];

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot
        .find_by_tag("noforwards-request-card-40")
        .assert_exists();
    assert!(robot.find_by_tag("noforwards-accept-40").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::TogglePrivateNoForwards {
            chat,
            enabled: true,
            request_msg_id: Some(40),
        } if *chat == CHAT
    )));
    drop(robot);

    // Profile card shows active protection and allows reversing it.
    let mut info_snap = conversation();
    let mut info = ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat: CHAT,
        title: "Alice".into(),
        username: Some("alice".into()),
        phone: None,
        bio: String::new(),
        member_count: None,
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 1,
    };
    info.extended.private_no_forwards = Some(PrivateNoForwardsState {
        my_enabled: true,
        peer_enabled: false,
        pending_request_msg_id: None,
    });
    info_snap.chat_info = Some(info);
    let cmds2 = Rc::new(RefCell::new(Vec::new()));
    let sink2 = Rc::clone(&cmds2);
    let mut robot2 = render(info_snap, move |cmd| sink2.borrow_mut().push(cmd));
    robot2.set_viewport(480, 960);
    robot2.wait_for_motion();
    scroll_to(&mut robot2, "private-noforwards-toggle", 820.0);
    robot2
        .find_by_tag("private-noforwards-card")
        .assert_exists();
    assert!(robot2.find_by_tag("private-noforwards-toggle").click());
    robot2.wait_for_motion();
    assert!(cmds2.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::TogglePrivateNoForwards {
            chat,
            enabled: false,
            request_msg_id: None,
        } if *chat == CHAT
    )));
}

#[test]
fn default_launch_folder_selector_dispatches_set_and_reset() {
    let mut snap = conversation();
    snap.folder_rules = vec![FolderRule {
        id: 4,
        title: "Work".into(),
        contacts: true,
        ..FolderRule::default()
    }];
    snap.default_folder_id = Some(4);

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_custom_env(
        snap,
        PreviewOverlays {
            show_settings: true,
            ..PreviewOverlays::default()
        },
        AccessibilityOptions::default(),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    scroll_to(&mut robot, "settings-folders", 620.0);
    assert!(robot.find_by_tag("settings-folders").click());
    robot.wait_for_motion();

    robot
        .find_by_tag("default-launch-folder-section")
        .assert_exists();
    assert!(robot.find_by_tag("default-folder-4").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("default-folder-none").click());
    robot.wait_for_motion();

    let recorded = cmds.borrow();
    assert!(
        recorded
            .iter()
            .any(|c| matches!(c, ClientCommand::SetDefaultLaunchFolder(Some(4))))
    );
    assert!(
        recorded
            .iter()
            .any(|c| matches!(c, ClientCommand::SetDefaultLaunchFolder(None)))
    );
}

#[test]
fn related_channels_from_search_result_and_global_vs_channel_scope_switch() {
    let channel = ChatId::Channel(8100);
    let mut snap = conversation();
    snap.search_results = vec![DialogSummary {
        id: channel,
        title: "Rust Daily".into(),
        username: Some("rust_daily".into()),
        preview: "Channel".into(),
        preview_thumb_bytes: None,
        time_label: String::new(),
        last_date: 10,
        unread_count: 0,
        unread_mark: false,
        unread_mentions_count: 0,
        unread_reactions_count: 0,
        pinned: false,
        muted: false,
        online: false,
        activity_label: None,
        is_secret: false,
        secret_status: None,
        pending_secret_request: false,
        draft: None,
        avatar_color: 2,
        avatar_bytes: None,
        folder_id: 0,
        supports_calls: false,
        access_hash: 55,
        is_channel: true,
        can_post: false,
        verified: true,
        status_subtitle: String::new(),
    }];
    snap.community_discovery = CommunityDiscoveryState {
        open: true,
        active_tab: CommunityDiscoveryTab::SimilarChannels,
        source_channel: Some(channel),
        source_title: "Rust Daily".into(),
        recommendations: vec![RecommendedChannelSummary {
            channel_id: 8200,
            access_hash: 99,
            title: "Async Rust".into(),
            username: Some("async_rust".into()),
            subscribers_count: Some(1_200),
            verified: false,
            joined: false,
            linked_community_id: None,
        }],
        ..CommunityDiscoveryState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot
        .find_by_tag("discovery-scope-switcher")
        .assert_exists();
    assert!(robot.find_by_tag("discovery-scope-global").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("discovery-scope-channel").click());
    robot.wait_for_motion();

    let recorded = cmds.borrow();
    assert!(
        recorded
            .iter()
            .any(|c| matches!(c, ClientCommand::OpenSimilarChannels { channel: None }))
    );
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::OpenSimilarChannels { channel: Some(ch) } if *ch == channel
    )));
}

#[test]
fn rich_text_visual_composer_inserts_blocks_and_undoes_edits() {
    let mut snap = conversation();
    snap.rich_documents = RichDocumentsState {
        composer: Some(RichDocumentComposer {
            chat: CHAT,
            edit_message_id: None,
            initial_markdown: "Initial note".into(),
            initial_rtl: false,
            initial_buttons: vec![],
            saving: false,
            error: None,
        }),
        ..RichDocumentsState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot
        .find_by_tag("rich-doc-structure-preview")
        .assert_exists();
    assert!(robot.find_by_tag("rich-doc-insert-heading").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-insert-table").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-insert-list").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-insert-media").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-markdown-input").click());
    assert!(robot.shell_mut().on_paste("\nPasted text to undo"));
    robot.wait_for_motion();
    // Undo removes the pasted text while keeping heading/table/list/media.
    assert!(robot.find_by_tag("rich-doc-undo").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "rich-doc-composer-submit", 740.0);
    assert!(robot.find_by_tag("rich-doc-composer-submit").click());
    robot.wait_for_motion();

    let recorded = cmds.borrow();
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::SendRichDocument(draft)
            if draft.markdown.contains("# Section Heading")
                && draft.markdown.contains("| Column A | Column B |")
                && draft.markdown.contains("- First item")
                && draft.markdown.contains("tg://media?kind=photo")
                && !draft.markdown.contains("Pasted text to undo")
    )));
}

#[test]
fn checklist_assign_reassign_and_reply_link_survives_task_reorder() {
    let mut snap = conversation();
    snap.active_chat_participants = vec![MentionCandidate {
        user_id: 77,
        display_name: "Bob".into(),
        username: Some("bob".into()),
        in_active_chat: true,
    }];
    // Task IDs reordered: #2 is now first, #1 is second.
    let mut list_msg = sample_message(10, true, "");
    list_msg.attachment = Some(MessageAttachment::Checklist {
        title: "Launch Tasks".into(),
        items: vec![
            ChecklistItemView {
                id: 2,
                title: "Verify APK [Assigned: @alice]".into(),
                completed: false,
                completed_by: None,
                completed_by_name: None,
                completed_date: None,
            },
            ChecklistItemView {
                id: 1,
                title: "Cut tag".into(),
                completed: false,
                completed_by: None,
                completed_by_name: None,
                completed_date: None,
            },
        ],
        others_can_append: true,
        others_can_complete: true,
    });
    let mut reply_msg = sample_message(11, false, "Testing APK right now");
    reply_msg.reply_to_id = Some(10);
    reply_msg.reply_preview = Some(ReplyExcerpt::for_todo_item(2, "Old stale label"));
    snap.active_messages = vec![list_msg, reply_msg];

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Reply chip dynamically resolves stable task #2 even after task reordering.
    robot.find_by_tag("reply-todo-link-11-2").assert_exists();
    robot.find_by_text("Task #2: Verify APK").assert_exists();

    // Reassign task #2 from @alice to @bob via member picker.
    robot.find_by_tag("checklist-assignee-10-2").assert_exists();
    assert!(robot.find_by_tag("checklist-assign-btn-10-2").click());
    robot.wait_for_motion();
    robot.find_by_tag("checklist-assign-dialog").assert_exists();
    assert!(robot.find_by_tag("checklist-assign-member-77").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::AssignChecklistItem {
            chat,
            message_id: 10,
            item_id: 2,
            assignee_name: Some(who),
        } if *chat == CHAT && who == "@bob"
    )));

    // Open task reply dialog on task #1 and send a targeted task reply.
    assert!(robot.find_by_tag("checklist-reply-btn-10-1").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("checklist-task-reply-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("checklist-task-reply-input").click());
    assert!(robot.shell_mut().on_paste("Tag ready"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("checklist-task-reply-send").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SendChecklistItemReply {
            chat,
            reply_to_msg_id: 10,
            todo_item_id: 1,
            text,
            ..
        } if *chat == CHAT && text == "Tag ready"
    )));
}

#[test]
fn interactive_emoji_plays_repeated_taps_and_respects_reduced_motion() {
    let mut snap = conversation();
    snap.active_messages = vec![sample_message(20, false, "🎉")];
    snap.interactive_emoji = Some(InteractiveEmojiPlayback {
        chat: CHAT,
        message_id: 20,
        emoticon: "🎉".into(),
        tap_count: 2,
        seen_by_peer: true,
        from_peer: false,
        updated_at_ms: 1_000,
    });

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_custom_env(
        snap,
        PreviewOverlays::default(),
        AccessibilityOptions {
            reduce_motion: true,
            ..AccessibilityOptions::default()
        },
        move |cmd| sink.borrow_mut().push(cmd),
    );
    robot.set_viewport(960, 720);
    robot.wait_for_motion();

    robot
        .find_by_tag("interactive-emoji-effect-20")
        .assert_exists();
    robot.find_by_text("Reduced motion").assert_exists();
    robot.find_by_text("Watched together").assert_exists();
    assert!(robot.find_by_tag("interactive-emoji-20").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::TriggerInteractiveEmoji {
            chat,
            message_id: 20,
            emoticon,
        } if *chat == CHAT && emoticon == "🎉"
    )));
}

#[test]
fn gif_picker_edit_opens_media_editor_and_voice_trim_adjusts_handles() {
    // 1. GIF picker Edit opens MediaEditorDialog.
    let mut gif_snap = conversation();
    gif_snap.expression_picker.saved_gifs = vec![SavedGifItem {
        doc_id: 901,
        access_hash: 11,
        file_reference: vec![1, 2],
        mime_type: "video/mp4".into(),
        width: 320,
        height: 240,
        thumb_bytes: None,
    }];
    let mut robot = render(gif_snap, |_| {});
    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("expr-tab-gifs").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("gif-edit-901").click());
    robot.wait_for_motion();
    robot.find_by_tag("media-editor-dialog").assert_exists();
    drop(robot);

    // 2. Voice trim controls adjust start & end handles and show final trimmed duration.
    let mut voice_snap = conversation();
    voice_snap.recording_voice = true;
    voice_snap.recording_secs = 10;
    voice_snap.voice_recorder = VoiceRecorderSnapshot {
        phase: VoiceRecordingPhase::Paused,
        locked: true,
        has_cuts: false,
        audio_duration: std::time::Duration::from_secs(10),
        duration_secs: 10,
        trimmed_duration_secs: 6,
        trim_start: 0.2,
        trim_end: 0.8,
        level: 0.0,
        preview_progress: 0.0,
        waveform: vec![0.5; 32],
        has_audio: true,
    };
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot2 = render(voice_snap, move |cmd| sink.borrow_mut().push(cmd));
    robot2.set_viewport(420, 844);
    robot2.wait_for_motion();

    robot2.find_by_tag("voice-trim-controls").assert_exists();
    robot2.find_by_text("Trimmed 6.0s of 10.0s").assert_exists();
    assert!(robot2.find_by_tag("voice-trim-start").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-trim-end").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-trim-start-plus").click());
    robot2.wait_for_motion();
    assert!(robot2.find_by_tag("voice-trim-end-minus").click());
    robot2.wait_for_motion();
    for (left, right) in [(0.5, 0.8), (0.2, 0.5), (0.2, 0.79)] {
        assert!(cmds.borrow().iter().any(|c| matches!(
            c,
            ClientCommand::SetVoiceRecordingTrim { start, end }
                if (*start - left).abs() < 0.005 && (*end - right).abs() < 0.005
        )));
    }
    assert!(robot2.find_by_tag("voice-trim-reset").click());
    robot2.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetVoiceRecordingTrim { start, end } if (*start - 0.21).abs() < 0.001 && (*end - 0.8).abs() < 0.001
    )));
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetVoiceRecordingTrim { start, end } if *start == 0.0 && *end == 1.0
    )));
}

#[test]
fn forum_topic_layouts_keep_vertical_list_available_and_toggle_strips() {
    let forum = ChatId::Channel(4_400);
    let mut snap = conversation();
    snap.active_chat = Some(forum);
    snap.dialogs[0].id = forum;
    snap.dialogs[0].title = "Cranpose Forum".into();
    snap.forum_topic_layout = ForumTopicLayout::TopTabs;
    snap.forum_topics = vec![
        ForumTopicSummary {
            id: 1,
            title: "General".into(),
            top_message: 10,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            read_max_id: 10,
            colour: 0,
            pinned: true,
            closed: false,
            unread_count: 0,
            muted: false,
            mute_override: false,
            snooze_until: None,
            preview: "Welcome".into(),
            time_label: "12:00".into(),
            draft: None,
        },
        ForumTopicSummary {
            id: 2,
            title: "Releases".into(),
            top_message: 20,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            read_max_id: 18,
            colour: 1,
            pinned: false,
            closed: false,
            unread_count: 2,
            muted: false,
            mute_override: false,
            snooze_until: None,
            preview: "v0.1.24".into(),
            time_label: "12:05".into(),
            draft: None,
        },
    ];

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_tag("forum-top-tabs-strip").assert_exists();
    assert!(robot.find_by_tag("topic-order").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Topic layout").click());
    robot.wait_for_motion();
    for layout in ["forum-layout-bottom-strip", "forum-layout-vertical"] {
        assert!(robot.find_by_tag(layout).click(), "no {layout}");
        robot.wait_for_motion();
    }

    let recorded = cmds.borrow();
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::SetForumTopicLayout(ForumTopicLayout::BottomStrip)
    )));
    assert!(recorded.iter().any(|c| matches!(
        c,
        ClientCommand::SetForumTopicLayout(ForumTopicLayout::VerticalList)
    )));
}

#[test]
fn private_bot_response_banner_and_interactive_button_confirmation_prompts_work() {
    let group = ChatId::Channel(9_001);
    let mut snap = conversation();
    snap.active_chat = Some(group);
    snap.dialogs[0].id = group;
    snap.dialogs[0].title = "Dev Group".into();
    snap.group_ephemeral = GroupEphemeralState {
        temporary_posts: vec![EphemeralPostItem {
            id: 501,
            chat: group,
            from: ChatId::User(999),
            receiver_id: 42,
            outgoing: false,
            role: EphemeralMessageRole::TemporaryPost,
            date: 1_760_000_000,
            text: "Private bot help response".into(),
            noforwards: false,
            anchor_msg_id: None,
            buttons: vec![EphemeralButton {
                label: "Docs".into(),
                action: EphemeralButtonAction::Url("https://docs.example.org/help".into()),
            }],
            expires_at_secs: Some(1_999_999_999),
        }],
        ..GroupEphemeralState::default()
    };
    snap.bot_inline_keyboards.push((
        1,
        MessageInlineKeyboard {
            rows: vec![vec![
                InlineKeyboardButton {
                    text: "Visit".into(),
                    action: InlineButtonAction::Url("https://verify.example.org/path".into()),
                },
                InlineKeyboardButton {
                    text: "Copy Code".into(),
                    action: InlineButtonAction::CopyText("SECRET-42".into()),
                },
                InlineKeyboardButton {
                    text: "Protected".into(),
                    action: InlineButtonAction::Callback {
                        data: b"admin:confirm".to_vec(),
                        requires_password: true,
                    },
                },
            ]],
        },
    ));

    struct RecordingUri(Rc<RefCell<Vec<String>>>);
    impl UriHandler for RecordingUri {
        fn open_uri(&self, uri: &str) -> Result<(), UriHandlerError> {
            self.0.borrow_mut().push(uri.to_owned());
            Ok(())
        }
    }

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let opened_urls = Rc::new(RefCell::new(Vec::new()));
    let uri_handler: Rc<dyn UriHandler> = Rc::new(RecordingUri(Rc::clone(&opened_urls)));
    let store = ViewModelStore::default();
    store.put(
        (),
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd)),
    );
    let mut robot = create_headless_robot_test(480, 800, move || {
        CompositionLocalProvider(
            [local_uri_handler().provides(Rc::clone(&uri_handler))],
            || {
                ProvideViewModelStore(store.clone(), || {
                    CrangramPreview(snap.clone(), PreviewOverlays::default());
                });
            },
        );
    });
    robot.wait_for_motion();

    // Private bot response shows inline with "Only visible to you" badge and Dismiss.
    robot
        .find_by_tag("private-bot-response-501")
        .assert_exists();
    robot.find_by_text("Only visible to you").assert_exists();

    // 1. External URL button asks for destination confirmation before opening.
    assert!(robot.find_by_tag("inline-btn-1-0-0").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("inline-btn-confirm-dialog")
        .assert_exists();
    robot
        .find_by_text("https://verify.example.org/path")
        .assert_exists();
    assert!(opened_urls.borrow().is_empty());
    assert!(robot.find_by_tag("inline-btn-confirm-accept").click());
    robot.wait_for_motion();
    assert_eq!(
        *opened_urls.borrow(),
        vec!["https://verify.example.org/path".to_owned()]
    );

    // 2. Copy Text button shows exact payload and lets user cancel cleanly.
    assert!(robot.find_by_tag("inline-btn-1-0-1").click());
    robot.wait_for_motion();
    robot.find_by_text("SECRET-42").assert_exists();
    assert!(robot.find_by_tag("inline-btn-confirm-cancel").click());
    robot.wait_for_motion();

    // 3. Protected Bot Callback shows destination payload and dispatches on Accept.
    assert!(robot.find_by_tag("inline-btn-1-0-2").click());
    robot.wait_for_motion();
    robot.find_by_text("admin:confirm").assert_exists();
    assert!(robot.find_by_tag("inline-btn-confirm-accept").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::InvokeInlineCallback {
            chat,
            message_id: 1,
            data,
            ..
        } if *chat == group && data == b"admin:confirm"
    )));

    // 4. Dismiss removes the private bot response via DeleteTemporaryEphemeralPost.
    assert!(robot.find_by_tag("private-bot-dismiss-501").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::DeleteTemporaryEphemeralPost {
            chat,
            msg_id: 501,
            receiver_user_id: Some(42),
        } if *chat == group
    )));
}
