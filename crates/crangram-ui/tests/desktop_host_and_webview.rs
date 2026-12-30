//! End-to-end verification of Cranpose-native Embedded Mini App WebView, Desktop System Tray,
//! native OS Menu Bar, and Multi-Window Popout Chat.

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc, sync::Mutex};

use coroflow::MutableStateFlow;
use crangram_client::{ActiveMiniAppSession, ClientCommand, MiniAppCloseGuard, MiniAppsState};
use crangram_ui::PreviewCommands;
use cranpose::menu_host;
use support::{CHAT, SENT, conversation, render, render_commands};

static MENU_HOST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn active_mini_app_embeds_webview_and_unmounts_it_for_close_confirmation() {
    let _guard = MENU_HOST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut snap = conversation();
    snap.mini_apps = MiniAppsState {
        active_session: Some(ActiveMiniAppSession {
            chat: CHAT,
            bot_id: 77_001,
            bot_name: "Portal Bot".into(),
            title: "Portal".into(),
            query_id: Some(98_765),
            url: "https://portal.example.org/app".into(),
            fullsize: true,
            fullscreen: false,
            same_origin: true,
            close_guard: MiniAppCloseGuard::RequireConfirm,
            close_confirmation_pending: false,
        }),
        ..MiniAppsState::default()
    };

    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(|_| {}).with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    robot.find_by_tag("mini-app-session-dialog").assert_exists();
    robot.find_by_tag("mini-app-webview").assert_exists();
    robot.find_by_tag("mini-app-webview-status").assert_exists();

    // When the close-confirmation overlay is shown, the native WebView unmounts so the
    // confirmation controls are never occluded.
    let mut confirm_snap = snap;
    confirm_snap
        .mini_apps
        .active_session
        .as_mut()
        .expect("active session")
        .close_confirmation_pending = true;
    snapshots.set(confirm_snap);
    robot.wait_for_motion();

    assert!(
        !robot.find_by_tag("mini-app-webview").exists(),
        "native WebView must unmount while the close-confirmation prompt is shown"
    );
    robot
        .find_by_tag("mini-app-close-confirm-card")
        .assert_exists();
}

#[test]
fn desktop_tray_menu_bar_and_popout_chat_window_work_end_to_end() {
    let _guard = MENU_HOST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.dialogs[0].title = "Alice".into();
    snap.dialogs[0].unread_count = 5;

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Cranpose Tray registers with the live unread tooltip and MenuBar registers File + Chat.
    let trays = menu_host::trays();
    let tooltips: Vec<&str> = trays.iter().map(|t| t.spec.tooltip.as_str()).collect();
    assert!(
        tooltips.contains(&"CranGram · 5 unread"),
        "expected Tray tooltip with live unread count, got: {tooltips:?}"
    );
    let bars = menu_host::menu_bars();
    assert!(
        bars.iter()
            .any(|bar| bar.menus.iter().any(|m| m.title == "File")
                && bar.menus.iter().any(|m| m.title == "Chat")),
        "expected native MenuBar with File and Chat menus"
    );

    // 2. Opening the chat menu and clicking "Open in new window" spawns a popout chat surface.
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Open in new window").click());
    robot.wait_for_motion();

    let key = CHAT.stable_key();
    let window_tag = format!("popout-chat-window-{key}");
    let input_tag = format!("popout-input-{key}");
    let send_tag = format!("popout-send-{key}");
    let close_tag = format!("popout-close-{key}");

    robot.find_by_tag(&window_tag).assert_exists();
    robot.find_by_text(SENT).assert_exists();

    // 3. Typing and sending inside the popout window dispatches SendText for that chat.
    assert!(robot.find_by_tag(&input_tag).click());
    assert!(robot.shell_mut().on_paste("Hello from popout"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag(&send_tag).click());
    robot.wait_for_motion();

    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SendText { chat, text, .. }
                if *chat == CHAT && text == "Hello from popout"
        )),
        "expected ClientCommand::SendText from popout chat window"
    );

    // 4. Closing the popout window removes it cleanly.
    assert!(robot.find_by_tag(&close_tag).click());
    robot.wait_for_motion();
    assert!(
        !robot.find_by_tag(&window_tag).exists(),
        "closing popout chat must remove the window"
    );
}
