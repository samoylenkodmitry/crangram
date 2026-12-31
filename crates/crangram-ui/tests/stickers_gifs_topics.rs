//! Headless UI tests for stickers & saved GIFs picker, forum topic switching, and group read-by receipts.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    ChatId, ClientCommand, ExpressionPickerState, ForumTopicSummary, MessageReadByState,
    ReadReceiptParticipant, SavedGifItem, StickerItem, StickerSetSummary,
};
use support::{CHAT, conversation, render};

#[test]
fn expression_picker_loads_and_sends_stickers_and_saved_gifs() {
    let mut snap = conversation();
    snap.expression_picker = ExpressionPickerState {
        sticker_sets: vec![
            StickerSetSummary {
                id: 501,
                access_hash: 11,
                title: "Cranberry Pack".into(),
                short_name: "cranberry".into(),
                count: 12,
            },
            StickerSetSummary {
                id: 502,
                access_hash: 22,
                title: "Rust Crabs".into(),
                short_name: "rust_crabs".into(),
                count: 8,
            },
        ],
        selected_set_id: Some(501),
        stickers: vec![StickerItem {
            doc_id: 9001,
            access_hash: 77,
            file_reference: vec![1, 2, 3],
            emoji: "🦀".into(),
            mime_type: "image/webp".into(),
            thumb_bytes: None,
        }],
        saved_gifs: vec![SavedGifItem {
            doc_id: 9002,
            access_hash: 88,
            file_reference: vec![4, 5],
            width: 320,
            height: 240,
            mime_type: "video/mp4".into(),
            thumb_bytes: None,
        }],
        loading_stickers: false,
        loading_gifs: false,
    };

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Open expression picker -> switch to Stickers -> select second set -> send sticker.
    assert!(robot.find_by_tag("composer-emoji-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("expression-picker").assert_exists();

    assert!(robot.find_by_tag("expr-tab-stickers").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadStickerSets))
    );

    assert!(robot.find_by_tag("sticker-set-502").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectStickerSet {
            set_id: 502,
            access_hash: 22,
        }
    )));

    assert!(robot.find_by_tag("sticker-tile-9001").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendExistingDocument {
            chat,
            doc_id: 9001,
            access_hash: 77,
            ..
        } if *chat == CHAT
    )));

    // Switch to GIFs -> send saved GIF.
    assert!(robot.find_by_tag("expr-tab-gifs").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadSavedGifs))
    );

    assert!(robot.find_by_tag("gif-tile-9002").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SendExistingDocument {
            chat,
            doc_id: 9002,
            access_hash: 88,
            ..
        } if *chat == CHAT
    )));
}

#[test]
fn a_forum_topic_and_group_seen_by_dispatch_commands() {
    let forum_chat = ChatId::Channel(700);
    let mut snap = conversation();
    snap.dialogs[0].id = forum_chat;
    snap.dialogs[0].title = "Rust Forum".into();
    snap.dialogs[0].is_channel = true;
    snap.active_chat = Some(forum_chat);
    snap.forum_topics = vec![
        ForumTopicSummary {
            mute_override: false,
            snooze_until: None,
            muted: false,
            draft: None,
            id: 1,
            title: "General".into(),
            top_message: 50,
            unread_count: 3,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            pinned: true,
            closed: false,
            read_max_id: 47,
            colour: 0x6F_B9_F0,
            preview: "Alice: Hello".into(),
            time_label: "11:58".into(),
        },
        ForumTopicSummary {
            mute_override: false,
            snooze_until: None,
            muted: false,
            draft: None,
            id: 42,
            title: "Announcements".into(),
            top_message: 49,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            pinned: false,
            closed: false,
            read_max_id: 49,
            colour: 0xFF_93_B2,
            preview: "You: Published".into(),
            time_label: "Mon".into(),
        },
    ];
    snap.message_read_by = Some(MessageReadByState {
        chat: forum_chat,
        message_id: 1,
        loading: false,
        readers: vec![ReadReceiptParticipant {
            user_id: 10,
            name: "Bob".into(),
            read_time_label: "12:05".into(),
        }],
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Switch forum topic.
    robot.find_by_tag("forum-topics").assert_exists();
    assert!(robot.find_by_tag("forum-topic-42").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectForumTopic {
            chat,
            topic_id: Some(42),
        } if *chat == forum_chat
    )));

    // Open outgoing message actions -> Seen by shows Bob and dispatches LoadMessageReadBy.
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    robot.find_by_tag("msg-read-by-panel").assert_exists();
    robot.find_by_text("Bob · 12:05").assert_exists();
    assert!(robot.find_by_tag("msg-action-seen-by").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMessageReadBy {
            chat,
            message_id: 1,
        } if *chat == forum_chat
    )));
}
