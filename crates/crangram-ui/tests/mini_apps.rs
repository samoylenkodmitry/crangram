//! Headless UI tests for Telegram Mini App launches, explicit permission prompts,
//! close confirmation guards, and attachment-menu bot management (`B02`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    ActiveMiniAppSession, AttachMenuBotEntry, AttachMenuPeerScope, AttachMenuToggleAction,
    BotMenuAction, ClientCommand, MiniAppCloseGuard, MiniAppLaunchSource, MiniAppPermissionPrompt,
    MiniAppsState, WriteAccessConsent,
};
use crangram_ui::PreviewCommands;
use scroll::scroll_to;
use support::{CHAT, conversation, render, render_commands};

#[test]
fn mini_app_webapp_menu_permission_prompt_and_close_confirmation_flow() {
    let mut snap = conversation();
    snap.bot_chat.menu_button = BotMenuAction::WebApp {
        text: "Portal".into(),
        url: "https://portal.example.org/app".into(),
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    // 1. Tapping WebApp menu button opens permission prompt via PromptMiniAppLaunch.
    assert!(robot.find_by_tag("bot-menu-webapp").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::PromptMiniAppLaunch(req)
            if req.chat == CHAT
                && req.source == MiniAppLaunchSource::BotMenuButton
                && req.url.as_deref() == Some("https://portal.example.org/app")
    )));

    // 2. Push permission prompt -> toggle write access -> confirm launch.
    let mut prompt_snap = snap.clone();
    prompt_snap.mini_apps = MiniAppsState {
        permission_prompt: Some(MiniAppPermissionPrompt {
            chat: CHAT,
            bot_id: 77_001,
            bot_name: "Portal Bot".into(),
            title: "Portal".into(),
            url: Some("https://portal.example.org/app".into()),
            start_param: None,
            source: MiniAppLaunchSource::BotMenuButton,
            requests_write_access: true,
            needs_attach_install: false,
            side_menu_disclaimer: false,
        }),
        ..MiniAppsState::default()
    };
    snapshots.set(prompt_snap);
    robot.wait_for_motion();

    robot
        .find_by_tag("mini-app-permission-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("mini-app-write-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mini-app-permission-confirm").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::ConfirmMiniAppLaunch(WriteAccessConsent::Granted)
    )));

    // 3. Push active session with close confirmation pending -> verify close confirmation controls.
    let mut session_snap = snap;
    session_snap.mini_apps = MiniAppsState {
        active_session: Some(ActiveMiniAppSession {
            chat: CHAT,
            bot_id: 77_001,
            bot_name: "Portal Bot".into(),
            title: "Portal".into(),
            query_id: Some(98_765),
            url: "https://portal.example.org/app?auth=1".into(),
            fullsize: true,
            fullscreen: false,
            same_origin: true,
            close_guard: MiniAppCloseGuard::RequireConfirm,
            close_confirmation_pending: true,
        }),
        ..MiniAppsState::default()
    };
    snapshots.set(session_snap);
    robot.wait_for_motion();

    robot.find_by_tag("mini-app-session-dialog").assert_exists();
    robot
        .find_by_tag("mini-app-close-confirm-card")
        .assert_exists();
    assert!(robot.find_by_tag("mini-app-prolong-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mini-app-close-confirm-btn").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::ProlongMiniAppSession)),
        "expected ProlongMiniAppSession, got {cmds:?}"
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::ConfirmCloseMiniApp)),
        "expected ConfirmCloseMiniApp, got {cmds:?}"
    );
}

#[test]
fn attach_menu_bots_settings_dialog_toggles_and_launches() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.mini_apps = MiniAppsState {
        attach_menu_bots: vec![AttachMenuBotEntry {
            bot_id: 77_001,
            access_hash: 888,
            short_name: "Docs".into(),
            display_name: "Docs Bot".into(),
            username: Some("docs_bot".into()),
            inactive: true,
            has_settings: true,
            request_write_access: true,
            show_in_attach_menu: false,
            show_in_side_menu: true,
            side_menu_disclaimer_needed: false,
            peer_scopes: vec![AttachMenuPeerScope::PrivateChat],
        }],
        ..MiniAppsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-mini-apps", 600.0);
    assert!(robot.find_by_tag("settings-mini-apps").click());
    robot.wait_for_motion();

    robot.find_by_tag("attach-menu-bots-dialog").assert_exists();
    assert!(robot.find_by_tag("attach-menu-refresh-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("attach-bot-toggle-77001").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("attach-bot-launch-77001").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ClientCommand::LoadAttachMenuBots)),
        "expected LoadAttachMenuBots, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::ToggleAttachMenuBot {
                bot_id: 77_001,
                action: AttachMenuToggleAction::Install(_)
            }
        )),
        "expected ToggleAttachMenuBot install, got {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::PromptMiniAppLaunch(req)
                if req.bot_id == 77_001 && req.source == MiniAppLaunchSource::AttachMenu
        )),
        "expected PromptMiniAppLaunch from attach menu, got {cmds:?}"
    );
}
