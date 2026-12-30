//! Headless UI tests for CranGram's Watch Companion Settings dialog and
//! standalone `WatchCompanionApp` composable backed by `cranpose_services::wearable`.

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{
    cell::RefCell,
    io::Write,
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crangram_client::{
    ChatId, ClientCommand, WATCH_PATH_MARK_READ, WATCH_PATH_REPLY, WATCH_PATH_SYNC,
    WatchChatSummary, WatchLinkAvailability, WatchPeerSummary, WatchPushRequest, WatchSyncMode,
    WatchSyncPayload, decode_watch_command, decode_watch_sync, encode_watch_sync,
};
use crangram_ui::WatchCompanionApp;
use cranpose_services::{WearableError, WearableLink, WearablePeer, set_platform_wearable_link};
use cranpose_testing::create_headless_robot_test;
use scroll::scroll_to;
use support::{CHAT, Robot, conversation, render};

static WEARABLE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn wait_for_messages(
    robot: &mut Robot,
    link: &StubWearableLink,
    predicate: impl Fn(&[(String, String, Vec<u8>)]) -> bool,
) -> Vec<(String, String, Vec<u8>)> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let msgs = link.messages();
        if predicate(&msgs) {
            return msgs;
        }
        robot.advance_time(16_666_667);
        robot.wait_for_idle();
        thread::yield_now();
    }
    link.messages()
}

struct StubWearableLink {
    peers: Vec<WearablePeer>,
    sent: Mutex<Vec<(String, String, Vec<u8>)>>,
}

impl StubWearableLink {
    fn new(peers: Vec<WearablePeer>) -> Self {
        Self {
            peers,
            sent: Mutex::new(Vec::new()),
        }
    }

    fn messages(&self) -> Vec<(String, String, Vec<u8>)> {
        self.sent.lock().expect("stub sent lock").clone()
    }
}

impl WearableLink for StubWearableLink {
    fn peers(&self) -> Result<Vec<WearablePeer>, WearableError> {
        Ok(self.peers.clone())
    }

    fn send_message(&self, peer: &str, path: &str, data: &[u8]) -> Result<(), WearableError> {
        self.sent.lock().expect("stub sent lock").push((
            peer.to_owned(),
            path.to_owned(),
            data.to_vec(),
        ));
        Ok(())
    }

    fn open_stream(
        &self,
        _peer: &str,
        _path: &str,
    ) -> Result<Box<dyn Write + Send>, WearableError> {
        Err(WearableError::Unavailable)
    }

    fn open_url(&self, _peer: &str, _url: &str) -> Result<(), WearableError> {
        Ok(())
    }
}

struct WearableGuard;
impl Drop for WearableGuard {
    fn drop(&mut self) {
        set_platform_wearable_link(None);
    }
}

#[test]
fn settings_watch_companion_dialog_displays_peers_edits_quick_replies_and_syncs() {
    let _lock = WEARABLE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let link = Arc::new(StubWearableLink::new(vec![WearablePeer {
        id: "watch-apple".into(),
        name: "Apple Watch Ultra".into(),
        has_app: true,
    }]));
    set_platform_wearable_link(Some(Arc::clone(&link) as _));
    let _guard = WearableGuard;

    let preview_payload = WatchSyncPayload {
        total_unread: 3,
        synced_at_secs: 1_770_000_000,
        chats: vec![WatchChatSummary {
            chat: CHAT,
            title: "Alice".into(),
            preview: "See you soon!".into(),
            unread_count: 3,
            last_message_id: 55,
            muted: false,
            timestamp_label: "12:00".into(),
        }],
        quick_replies: vec!["On my way".into(), "OK 👍".into()],
    };
    let encoded_push = encode_watch_sync(&preview_payload);

    let mut snap = conversation();
    snap.active_chat = None;
    snap.watch_companion.availability = WatchLinkAvailability::Available;
    snap.watch_companion.sync_mode = WatchSyncMode::Enabled;
    snap.watch_companion.peers = vec![WatchPeerSummary {
        id: "watch-apple".into(),
        name: "Apple Watch Ultra".into(),
        has_app: true,
    }];
    snap.watch_companion.quick_replies = preview_payload.quick_replies.clone();
    snap.watch_companion.latest_snapshot = preview_payload;
    snap.watch_companion.pending_push = Some(WatchPushRequest {
        seq: 1,
        target_peer: None,
        payload_bytes: encoded_push.into(),
        chat_count: 1,
    });

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();

    // Open Settings -> Watch Companion.
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    let sheet = robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet bounds");
    scroll_to(
        &mut robot,
        "settings-watch-companion",
        sheet.y + sheet.height - 16.0,
    );
    assert!(robot.find_by_tag("settings-watch-companion").click());
    robot.wait_for_motion();

    robot.find_by_tag("watch-companion-dialog").assert_exists();
    robot.find_by_tag("watch-peer-watch-apple").assert_exists();

    // Toggle auto-sync and tap Sync Now.
    assert!(robot.find_by_tag("watch-sync-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("watch-sync-now-btn").click());
    robot.wait_for_motion();

    // Add a custom quick reply.
    let dialog = robot
        .find_by_tag("watch-companion-dialog")
        .bounds()
        .expect("watch dialog bounds");
    scroll_to(
        &mut robot,
        "watch-reply-add-input",
        dialog.y + dialog.height - 16.0,
    );
    assert!(robot.find_by_tag("watch-reply-add-input").click());
    assert!(robot.shell_mut().on_paste("In a meeting"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("watch-reply-add-btn").click());
    robot.wait_for_motion();

    assert!(
        commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SetWatchSyncMode(WatchSyncMode::Disabled)))
    );
    assert!(
        commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SyncWatchCompanion))
    );
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetWatchQuickReplies(list) if list.iter().any(|r| r == "In a meeting")
    )));

    // Verify off-thread wearable delivery sent the encoded sync packet to the watch peer.
    let delivered = wait_for_messages(&mut robot, &link, |msgs| {
        msgs.iter()
            .any(|(peer, path, _)| peer == "watch-apple" && path == WATCH_PATH_SYNC)
    });
    assert!(
        delivered.iter().any(|(peer, path, bytes)| {
            peer == "watch-apple"
                && path == WATCH_PATH_SYNC
                && decode_watch_sync(bytes).is_ok_and(|p| p.total_unread == 3)
        }),
        "expected sync packet to be delivered to paired watch, got: {delivered:?}"
    );
}

#[test]
fn standalone_watch_companion_app_sends_quick_reply_and_mark_read_over_wearable() {
    let _lock = WEARABLE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let link = Arc::new(StubWearableLink::new(vec![WearablePeer {
        id: "phone-1".into(),
        name: "iPhone 17".into(),
        has_app: true,
    }]));
    set_platform_wearable_link(Some(Arc::clone(&link) as _));
    let _guard = WearableGuard;

    let initial = WatchSyncPayload {
        total_unread: 2,
        synced_at_secs: 1_770_000_000,
        chats: vec![WatchChatSummary {
            chat: ChatId::User(99),
            title: "Bob".into(),
            preview: "Lunch?".into(),
            unread_count: 2,
            last_message_id: 404,
            muted: false,
            timestamp_label: "12:15".into(),
        }],
        quick_replies: vec!["On my way".into(), "Call you back".into()],
    };

    let mut robot = create_headless_robot_test(220, 260, move || {
        WatchCompanionApp(Some(initial.clone()));
    });
    robot.wait_for_motion();

    robot.find_by_tag("watch-companion-app").assert_exists();
    let row_tag = format!("watch-chat-row-{}", ChatId::User(99).stable_key());
    assert!(robot.find_by_tag(&row_tag).click());
    robot.wait_for_motion();

    robot.find_by_tag("watch-chat-detail").assert_exists();
    assert!(robot.find_by_tag("watch-detail-mark-read-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("watch-quick-reply-0").click());
    robot.wait_for_motion();

    let sent = wait_for_messages(&mut robot, &link, |msgs| {
        msgs.iter().any(|(_, path, _)| path == WATCH_PATH_MARK_READ)
            && msgs.iter().any(|(_, path, _)| path == WATCH_PATH_REPLY)
    });
    assert!(
        sent.iter().any(|(peer, path, bytes)| {
            peer == "phone-1"
                && path == WATCH_PATH_MARK_READ
                && decode_watch_command(path, bytes).is_ok()
        }),
        "expected mark-read packet to paired phone, got: {sent:?}"
    );
    assert!(
        sent.iter().any(|(peer, path, bytes)| {
            peer == "phone-1"
                && path == WATCH_PATH_REPLY
                && matches!(
                    decode_watch_command(path, bytes),
                    Ok(crangram_client::WatchCommand::Reply { text, .. }) if text == "On my way"
                )
        }),
        "expected quick-reply packet to paired phone, got: {sent:?}"
    );
}
