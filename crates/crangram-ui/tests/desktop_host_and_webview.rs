//! End-to-end verification of Cranpose-native Embedded Mini App WebView, Desktop System Tray,
//! native OS Menu Bar, and Multi-Window Popout Chat.

#![cfg(feature = "preview")]

#[expect(
    dead_code,
    reason = "shared preview test helpers used across integration test binaries"
)]
mod support;

use std::{cell::RefCell, rc::Rc, sync::Mutex};

use coroflow::MutableStateFlow;
use crangram_client::{
    ActiveMiniAppSession, ChatId, ClientCommand, ForumTopicSummary, MiniAppCloseGuard,
    MiniAppsState, client::DispatchFeedback,
};
use crangram_ui::PreviewCommands;
use cranpose::menu_host;
use support::{CHAT, SENT, conversation, render_commands};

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
    let reject_popout = Rc::new(RefCell::new(true));
    let reject_check = Rc::clone(&reject_popout);

    let mut snap = conversation();
    let forum = ChatId::Channel(700);
    snap.active_chat = Some(forum);
    snap.dialogs[0].id = forum;
    snap.dialogs[0].title = "Forum".into();
    snap.dialogs[0].unread_count = 5;
    snap.active_forum_topic_id = Some(42);
    snap.forum_topics = vec![
        ForumTopicSummary {
            id: 42,
            title: "Topic A".into(),
            top_message: 10,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            muted: false,
            mute_override: false,
            snooze_until: None,
            pinned: false,
            closed: false,
            read_max_id: 10,
            colour: 0x6F_B9_F0,
            draft: None,
            preview: String::new(),
            time_label: "12:00".into(),
        },
        ForumTopicSummary {
            id: 99,
            title: "Topic B".into(),
            top_message: 11,
            unread_count: 0,
            unread_mentions_count: 0,
            unread_reactions_count: 0,
            muted: false,
            mute_override: false,
            snooze_until: None,
            pinned: false,
            closed: false,
            read_max_id: 11,
            colour: 0x6F_B9_F0,
            draft: None,
            preview: String::new(),
            time_label: "12:01".into(),
        },
    ];

    let snapshots = MutableStateFlow::new(snap.clone());
    let observer = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow())
        .with_feedback(move |cmd| {
            if matches!(cmd, ClientCommand::SendPopoutText { .. }) && *reject_check.borrow() {
                DispatchFeedback::KeepDraft
            } else {
                DispatchFeedback::Handled
            }
        });
    let mut robot = render_commands(snap.clone(), observer, None);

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

    // 2. Opening the chat menu while viewing Topic 42 spawns a popout chat pinned to Topic 42.
    assert!(robot.find_by_tag("chat-menu-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Open in new window").click());
    robot.wait_for_motion();

    let key = forum.stable_key();
    let window_tag = format!("popout-chat-window-{key}");
    let input_tag = format!("popout-input-{key}");
    let send_tag = format!("popout-send-{key}");
    let close_tag = format!("popout-close-{key}");

    robot.find_by_tag(&window_tag).assert_exists();
    robot.find_by_text(SENT).assert_exists();

    // Switch the main pane to Topic 99 after opening the popout; the popout must stay on Topic 42.
    let mut switched = snap;
    switched.active_forum_topic_id = Some(99);
    snapshots.set(switched);
    robot.wait_for_motion();

    // 3. A rejected send preserves the popout composer text so retrying dispatches the exact text.
    assert!(robot.find_by_tag(&input_tag).click());
    assert!(robot.shell_mut().on_paste("Hello from popout"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag(&send_tag).click());
    robot.wait_for_motion();

    // Allow the retry to succeed without retyping: the popout composer must have preserved the text.
    *reject_popout.borrow_mut() = false;
    assert!(robot.find_by_tag(&send_tag).click());
    robot.wait_for_motion();

    let popout_sends: Vec<(ChatId, Option<i32>, String)> = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SendPopoutText {
                chat,
                topic_id,
                text,
            } => Some((*chat, *topic_id, text.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        popout_sends.len(),
        2,
        "rejected popout send must keep composer text so retry sends again; got: {popout_sends:?}"
    );
    assert!(
        popout_sends.iter().all(|(chat, tid, text)| *chat == forum
            && *tid == Some(42)
            && text == "Hello from popout"),
        "popout must keep captured topic 42 even after main pane switched to 99; got: {popout_sends:?}"
    );

    // After the accepted send cleared the composer, clicking Send again must not dispatch a 3rd time.
    assert!(robot.find_by_tag(&send_tag).click());
    robot.wait_for_motion();
    let count_after_clear = commands
        .borrow()
        .iter()
        .filter(|cmd| matches!(cmd, ClientCommand::SendPopoutText { .. }))
        .count();
    assert_eq!(
        count_after_clear, 2,
        "accepted popout send must clear the popout composer"
    );

    // 4. Closing the popout window removes it cleanly.
    assert!(robot.find_by_tag(&close_tag).click());
    robot.wait_for_motion();
    assert!(
        !robot.find_by_tag(&window_tag).exists(),
        "closing popout chat must remove the window"
    );
}

#[test]
fn mini_app_webview_js_bridge_handles_bidirectional_telegram_webapp_protocol() {
    use crangram_ui::{CrangramPreview, PreviewOverlays};
    use cranpose::native_view::NativeViewHost;
    use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
    use cranpose_testing::create_headless_robot_test;

    let _guard = MENU_HOST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.mini_apps = MiniAppsState {
        active_session: Some(ActiveMiniAppSession {
            chat: CHAT,
            bot_id: 77_002,
            bot_name: "Bridge Bot".into(),
            title: "Bridge App".into(),
            query_id: Some(12_345),
            url: "https://bridge.example.org/app".into(),
            fullsize: false,
            fullscreen: false,
            same_origin: true,
            close_guard: MiniAppCloseGuard::RequireConfirm,
            close_confirmation_pending: false,
        }),
        ..MiniAppsState::default()
    };

    let host = NativeViewHost::default();
    let content_host = host.clone();
    let store = ViewModelStore::default();
    store.put(
        (),
        PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd)),
    );
    let mut robot = create_headless_robot_test(480, 800, move || {
        let host = content_host.clone();
        let snap = snap.clone();
        let store = store.clone();
        host.provide(move || {
            ProvideViewModelStore(store.clone(), move || {
                CrangramPreview(snap, PreviewOverlays::default());
            });
        });
    });
    robot.wait_for_idle();

    let views = host.layout(robot.shell_mut().layout_tree());
    assert_eq!(views.len(), 1, "expected mounted Mini App WebView slot");
    let view_id = views[0].id;
    let init_script = host.init_script(view_id).expect("init_script registered");
    assert!(
        init_script.contains("TelegramWebviewProxy")
            && init_script.contains("window.cranpose.postMessage"),
        "expected TelegramWebviewProxy init script, got: {init_script}"
    );

    // 1. Page load pushes initial theme_changed and viewport_changed to the WebView.
    assert!(host.dispatch(view_id, "loaded:https://bridge.example.org/app"));
    robot.wait_for_motion();
    let mut js_sent = Vec::new();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    assert!(
        js_sent.iter().any(|s| s.contains("\"theme_changed\"")),
        "page load must push theme_changed, got: {js_sent:?}"
    );
    assert!(
        js_sent.iter().any(|s| s.contains("\"viewport_changed\"")),
        "page load must push viewport_changed, got: {js_sent:?}"
    );

    // 2. Incoming web_app_ready updates status badge and pushes theme/viewport.
    assert!(host.dispatch(view_id, r#"message:{"eventType":"web_app_ready"}"#));
    robot.wait_for_motion();
    robot
        .find_by_text("Ready · bridge.example.org")
        .assert_exists();
    js_sent.clear();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    assert!(js_sent.iter().any(|s| s.contains("\"theme_changed\"")));

    // 3. Incoming web_app_setup_closing_behavior updates close guard via MiniAppsViewModel.
    assert!(host.dispatch(
        view_id,
        r#"message:{"eventType":"web_app_setup_closing_behavior","eventData":"{\"need_confirmation\":false}"}"#
    ));
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetMiniAppCloseGuard(MiniAppCloseGuard::AllowImmediate)
    )));

    // 4. Incoming web_app_setup_back_button shows native Back button; clicking sends back_button_pressed.
    assert!(host.dispatch(
        view_id,
        r#"message:{"eventType":"web_app_setup_back_button","eventData":"{\"is_visible\":true}"}"#
    ));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mini-app-back-btn").click());
    robot.wait_for_motion();
    js_sent.clear();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    assert!(
        js_sent
            .iter()
            .any(|s| s.contains("\"back_button_pressed\"")),
        "clicking native Back button must send back_button_pressed, got: {js_sent:?}"
    );

    // 5. Incoming web_app_setup_main_button decodes UTF-16 JSON surrogate pairs (non-BMP emoji),
    // renders the native CTA, and clicking sends main_button_pressed.
    assert!(host.dispatch(
        view_id,
        r#"message:{"eventType":"web_app_setup_main_button","eventData":"{\"is_visible\":true,\"is_active\":true,\"text\":\"\\uD83D\\uDE80 Submit Order\"}"}"#
    ));
    robot.wait_for_motion();
    robot.find_by_text("🚀 Submit Order").assert_exists();
    assert!(robot.find_by_tag("mini-app-main-btn").click());
    robot.wait_for_motion();
    js_sent.clear();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    assert!(
        js_sent
            .iter()
            .any(|s| s.contains("\"main_button_pressed\"")),
        "clicking native Main button must send main_button_pressed, got: {js_sent:?}"
    );

    // 6. Resizing to a short/narrow viewport constrains the WebView slot and emits viewport_changed
    // with the actual laid-out height (not a fixed 280/420), both on resize and on web_app_expand.
    robot.set_viewport(320, 420);
    robot.wait_for_motion();
    let resized_views = host.layout(robot.shell_mut().layout_tree());
    assert_eq!(resized_views.len(), 1);
    let constrained_h = resized_views[0].bounds.height.round() as i64;
    assert!(
        constrained_h < 280,
        "expected WebView height constrained below 280 on 320x420 viewport, got {constrained_h}"
    );
    js_sent.clear();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    let expected_resize = format!("\"height\":{constrained_h}");
    assert!(
        js_sent.iter().any(|s| s.contains("\"viewport_changed\"")
            && s.contains(&expected_resize)
            && s.contains("\"is_expanded\":false")),
        "resizing viewport must emit viewport_changed with actual height {constrained_h}, got: {js_sent:?}"
    );

    // Expanding while constrained must still report the real constrained height alongside is_expanded:true.
    assert!(host.dispatch(view_id, r#"message:{"eventType":"web_app_expand"}"#));
    robot.wait_for_motion();
    let expanded_views = host.layout(robot.shell_mut().layout_tree());
    let expanded_h = expanded_views[0].bounds.height.round() as i64;
    assert_eq!(expanded_h, constrained_h);
    js_sent.clear();
    host.drain_commands(view_id, |script| js_sent.push(script.to_owned()));
    let expected_expand = format!("\"height\":{expanded_h}");
    assert!(
        js_sent.iter().any(|s| s.contains("\"viewport_changed\"")
            && s.contains(&expected_expand)
            && s.contains("\"is_expanded\":true")),
        "expanding on constrained viewport must emit actual height {expanded_h} and is_expanded:true, got: {js_sent:?}"
    );

    // 7. Incoming web_app_open_tg_link & web_app_close dispatch client commands.
    assert!(host.dispatch(
        view_id,
        r#"message:{"eventType":"web_app_open_tg_link","eventData":"{\"path_full\":\"/leetcode_daily\"}"}"#
    ));
    assert!(host.dispatch(view_id, r#"message:{"eventType":"web_app_close"}"#));
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(link) if link == "https://t.me/leetcode_daily"
    )));
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::RequestCloseMiniApp))
    );
}
