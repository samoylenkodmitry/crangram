//! End-to-end verification of Cranpose-native Telegram parity features:
//! live animated `.tgs`/Lottie stickers, secret-chat screen privacy & screenshot reporting,
//! OS app icon unread badges, OS incoming share sheet routing, double-tap quick-react,
//! and swipe-to-reply.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc, sync::Mutex};

// Serialize tests in this binary because `CrangramPreview` drives process-global
// `cranpose_services` screen-privacy, badge, and incoming-share state.
static SERVICE_TEST_LOCK: Mutex<()> = Mutex::new(());

use crangram_client::{
    ChatId, ClientCommand, DialogSummary, MessageAttachment, ReactionCatalogView, ReactionKind,
    SharedBytes,
};
use cranpose::{
    IncomingContent, ScreenshotEvent, app_badge_count, clear_incoming_content,
    is_screen_capture_protected, publish_incoming_content, publish_screenshot_event,
};
use support::{CHAT, SENT, conversation, render};

const MINIMAL_LOTTIE_JSON: &[u8] = br#"{
  "v": "5.7.4",
  "fr": 60,
  "ip": 0,
  "op": 60,
  "w": 100,
  "h": 100,
  "layers": [
    {
      "ty": 4,
      "ind": 1,
      "ip": 0,
      "op": 60,
      "ks": {
        "o": { "a": 0, "k": 100 },
        "p": { "a": 0, "k": [50, 50] },
        "s": { "a": 0, "k": [100, 100] }
      },
      "shapes": [
        { "ty": "el", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [40, 40] } },
        { "ty": "fl", "c": { "a": 0, "k": [0.2, 0.6, 1.0, 1.0] }, "o": { "a": 0, "k": 100 } }
      ]
    }
  ]
}"#;

#[test]
fn live_animated_lottie_sticker_renders_without_static_fallback_badge() {
    let _guard = SERVICE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
    use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
    use cranpose_testing::create_headless_robot_test;

    let mut snap = conversation();
    snap.active_messages[0].text.clear();
    snap.active_messages[0].attachment = Some(MessageAttachment::Sticker {
        alt: "🔥".into(),
        bytes: Some(SharedBytes::from(MINIMAL_LOTTIE_JSON.to_vec())),
        animated: true,
    });

    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(|_| {}));
    let mut robot = create_headless_robot_test(480, 800, move || {
        ProvideViewModelStore(store.clone(), || {
            CrangramPreview(snap.clone(), PreviewOverlays::default());
        });
    });
    robot.wait_for_idle();
    robot.find_by_tag("animated-sticker-lottie").assert_exists();
    assert!(
        !robot.find_by_text("ANIMATED").exists(),
        "live Lottie rendering must replace the static ANIMATED fallback badge"
    );
}

#[test]
fn screen_privacy_app_badge_and_incoming_share_wire_cranpose_services() {
    let _guard = SERVICE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_incoming_content();

    // 1. Secret chat activates screen capture protection, reports OS screenshot events,
    //    and computes the OS unread badge from unmuted non-archived dialogs.
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let secret_chat = ChatId::Secret(77);
    let mut snap = conversation();
    snap.active_chat = Some(secret_chat);
    snap.dialogs = vec![
        DialogSummary {
            id: secret_chat,
            title: "Secret Alice".into(),
            unread_count: 3,
            muted: false,
            is_secret: true,
            can_post: true,
            folder_id: 0,
            ..snap.dialogs[0].clone()
        },
        DialogSummary {
            id: ChatId::User(2),
            title: "Marked Unread".into(),
            unread_count: 0,
            unread_mark: true,
            muted: false,
            can_post: true,
            folder_id: 0,
            ..snap.dialogs[0].clone()
        },
        DialogSummary {
            id: ChatId::User(3),
            title: "Muted Chat".into(),
            unread_count: 19,
            muted: true,
            can_post: true,
            folder_id: 0,
            ..snap.dialogs[0].clone()
        },
        DialogSummary {
            id: ChatId::User(4),
            title: "Archived Chat".into(),
            unread_count: 11,
            muted: false,
            can_post: true,
            folder_id: 1,
            ..snap.dialogs[0].clone()
        },
    ];

    {
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        assert!(
            is_screen_capture_protected(),
            "active secret chat must hold a Cranpose screen protection lease"
        );
        assert_eq!(
            app_badge_count(),
            4,
            "unread badge counts unmuted non-archived dialogs (3 + 1 marked unread)"
        );

        publish_screenshot_event(ScreenshotEvent::now());
        robot.wait_for_motion();
        assert!(
            commands.borrow().iter().any(|cmd| matches!(
                cmd,
                ClientCommand::ReportScreenshot { chat } if *chat == secret_chat
            )),
            "OS screenshot event must dispatch ClientCommand::ReportScreenshot for the active secret chat"
        );

        // 2. Incoming OS share item opens the destination picker and dispatches the attachment.
        let mut item = IncomingContent::from_bytes(b"hello shared file".to_vec());
        item.name = Some("note.txt".into());
        item.mime_type = Some("text/plain".into());
        publish_incoming_content(item);
        robot.wait_for_motion();

        robot.find_by_tag("incoming-share-dialog").assert_exists();
        let target_tag = format!("incoming-share-target-{}", ChatId::User(2).stable_key());
        assert!(robot.find_by_tag(&target_tag).click());
        robot.wait_for_motion();
        assert!(robot.find_by_tag("incoming-share-send").click());
        robot.wait_for_motion();

        assert!(
            !robot.find_by_tag("incoming-share-dialog").exists(),
            "picking a destination chat must dismiss the share picker"
        );
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::OpenChat(Some(chat)) if *chat == ChatId::User(2)
        )));
        assert!(commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SendSharedAttachment { target, file_name, .. }
                if target.chat == ChatId::User(2) && file_name == "note.txt"
        )));
    }

    assert!(
        !is_screen_capture_protected(),
        "screen protection lease must release once the secret chat shell disposes"
    );
    clear_incoming_content();
}

#[test]
fn double_tap_quick_reacts_and_swipe_left_enters_reply_without_dismissing() {
    let _guard = SERVICE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.reaction_catalog = ReactionCatalogView {
        default_reaction: ReactionKind::emoji("👍"),
        default_label: "👍".into(),
        ..ReactionCatalogView::default()
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    let bubble_center = robot
        .find_by_text("12:00")
        .center()
        .expect("message bubble timestamp bounds");

    // Rapid double-tap sends the default quick reaction without opening the action modal.
    assert!(robot.click_at(bubble_center.x, bubble_center.y));
    robot.advance_time(80_000_000);
    assert!(robot.click_at(bubble_center.x, bubble_center.y));
    robot.wait_for_motion();

    assert!(
        !robot.find_by_tag("reaction-quick-bar").exists(),
        "double-tap must not open the single-tap message actions dialog"
    );
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::ToggleReaction {
                chat,
                message_id: 1,
                reaction,
            } if *chat == CHAT && *reaction == ReactionKind::emoji("👍")
        )),
        "double-tap must toggle the user's default quick reaction"
    );

    // Swiping left past the threshold enters Reply mode while keeping the message in place.
    robot.drag(380.0, bubble_center.y, 120.0, bubble_center.y);
    robot.wait_for_motion();

    robot.find_by_text("Replying").assert_exists();
    robot.find_by_text(SENT).assert_exists();
}
