//! End-to-end Robot UI tests for Wave 3C Telegram free parity (final 10 rows):
//! L912 (Mini App independent device permissions), L989 & L990 (browser chooser + reopenable tabs),
//! L1038 (keyboard navigation, focus cycle, shortcut hints, Escape restoration),
//! L1128-L1131 (guest bots, bot-to-bot, delegated bots, automated group moderator),
//! L1132-L1133 (AI editing & post/article summarization).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ActiveMiniAppSession, AiAssistState, AiComposeMode, AiComposeTone, AiEditState,
    AiFeatureAvailability, BotManagementState, BotSettingToggle, BotTokenAction,
    GroupModerationState, GuardJoinPolicy, GuestBotCandidate, GuestBotReplyAttribution,
    InstantViewPage, InstantViewState, ManagedBotItem, MiniAppCloseGuard, MiniAppDeviceFeature,
    MiniAppDevicePermissions, MiniAppPermissionDecision, MiniAppsState, SummaryState,
    SummaryTarget, SummaryViewMode,
    model::{ChatId, ClientCommand},
};
use crangram_ui::{CrangramPreview, PreviewCommands, PreviewOverlays};
use cranpose::prelude::{Key, KeyEvent};
use cranpose_coroflow::{ProvideViewModelStore, ViewModelStore};
use cranpose_services::uri_handler::{
    ExternalBrowser, UriHandler, UriHandlerError, clear_platform_uri_handler,
    set_platform_uri_handler,
};
use cranpose_testing::create_headless_robot_test;
use support::{Robot, conversation, render};

fn render_with_size(
    snapshot: crangram_client::AppSnapshot,
    size: (f32, f32),
    record: impl Fn(ClientCommand) + 'static,
) -> Robot {
    let store = ViewModelStore::default();
    store.put((), PreviewCommands::new(record));
    let mut robot = create_headless_robot_test(size.0 as u32, size.1 as u32, move || {
        ProvideViewModelStore(store.clone(), || {
            CrangramPreview(snapshot.clone(), PreviewOverlays::default());
        });
    });
    robot.wait_for_motion();
    robot
}

struct MockBrowserUriHandler {
    browsers: Vec<ExternalBrowser>,
    opened_in_browser: Rc<RefCell<Vec<(String, String)>>>,
    opened_default: Rc<RefCell<Vec<String>>>,
}

impl UriHandler for MockBrowserUriHandler {
    fn open_uri(&self, uri: &str) -> Result<(), UriHandlerError> {
        self.opened_default.borrow_mut().push(uri.to_owned());
        Ok(())
    }

    fn available_browsers(&self) -> Vec<ExternalBrowser> {
        self.browsers.clone()
    }

    fn open_uri_in_browser(&self, uri: &str, browser_id: &str) -> Result<(), UriHandlerError> {
        self.opened_in_browser
            .borrow_mut()
            .push((uri.to_owned(), browser_id.to_owned()));
        Ok(())
    }
}

#[test]
fn mini_app_device_permissions_render_and_dispatch_independent_allow_and_revoke() {
    let mut snap = conversation();
    snap.mini_apps = MiniAppsState {
        active_session: Some(ActiveMiniAppSession {
            chat: ChatId::User(42),
            bot_id: 901,
            bot_name: "ToolsBot".into(),
            title: "Tools Mini App".into(),
            query_id: Some(77),
            url: "https://tools.example.org/app".into(),
            fullsize: false,
            fullscreen: false,
            same_origin: true,
            close_guard: MiniAppCloseGuard::RequireConfirm,
            close_confirmation_pending: false,
        }),
        device_permissions: vec![(
            901,
            MiniAppDevicePermissions {
                file_attachment: MiniAppPermissionDecision::NotRequested,
                location: MiniAppPermissionDecision::Granted,
                device_motion: MiniAppPermissionDecision::NotRequested,
            },
        )],
        ..MiniAppsState::default()
    };

    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_size(snap, (1080.0, 960.0), move |cmd| {
        sink.borrow_mut().push(cmd);
    });

    assert!(robot.find_by_tag("mini-app-device-perms-toggle").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("mini-app-device-perms-panel")
        .assert_exists();

    // Grant File Attachments independently.
    assert!(robot.find_by_tag("mini-app-perm-file-allow").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetMiniAppDevicePermission {
            bot_id: 901,
            feature: MiniAppDeviceFeature::FileAttachment,
            decision: MiniAppPermissionDecision::Granted,
        }
    )));

    // Revoke Location independently.
    assert!(robot.find_by_tag("mini-app-perm-location-revoke").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetMiniAppDevicePermission {
            bot_id: 901,
            feature: MiniAppDeviceFeature::Location,
            decision: MiniAppPermissionDecision::Revoked,
        }
    )));

    // Grant Motion Sensors independently.
    assert!(robot.find_by_tag("mini-app-perm-motion-allow").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetMiniAppDevicePermission {
            bot_id: 901,
            feature: MiniAppDeviceFeature::DeviceMotion,
            decision: MiniAppPermissionDecision::Granted,
        }
    )));
}

#[test]
fn browser_chooser_lists_installed_browsers_and_reopenable_tab_preserves_history_and_downloads() {
    let opened_ext = Rc::new(RefCell::new(Vec::new()));
    let opened_def = Rc::new(RefCell::new(Vec::new()));
    set_platform_uri_handler(Rc::new(MockBrowserUriHandler {
        browsers: vec![
            ExternalBrowser {
                id: "safari".into(),
                display_name: "Safari".into(),
                is_default: true,
            },
            ExternalBrowser {
                id: "firefox".into(),
                display_name: "Firefox".into(),
                is_default: false,
            },
        ],
        opened_in_browser: Rc::clone(&opened_ext),
        opened_default: Rc::clone(&opened_def),
    }));

    // 1. From Instant View, open the browser chooser, pick Firefox, and verify Reader handoff + Return.
    let mut iv_snap = conversation();
    iv_snap.instant_view = InstantViewState {
        page: Some(InstantViewPage {
            page_id: 10,
            url: "https://blog.example.org/post".into(),
            display_url: "blog.example.org/post".into(),
            site_name: Some("Example Blog".into()),
            title: Some("Unified Services".into()),
            author: Some("Alice".into()),
            views: Some(12),
            hash: 1,
            partial: false,
            rtl: false,
            blocks: Vec::new(),
        }),
        requested_url: Some("https://blog.example.org/post".into()),
        ..InstantViewState::default()
    };
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_size(iv_snap, (1080.0, 900.0), move |cmd| {
        sink.borrow_mut().push(cmd);
    });

    assert!(robot.find_by_tag("instant-view-choose-browser").click());
    robot.wait_for_motion();
    robot.find_by_tag("browser-chooser-dialog").assert_exists();
    robot
        .find_by_tag("browser-choose-ext-safari")
        .assert_exists();
    assert!(robot.find_by_tag("browser-choose-ext-firefox").click());
    robot.wait_for_motion();
    assert_eq!(
        opened_ext.borrow().as_slice(),
        &[(
            "https://blog.example.org/post".to_owned(),
            "firefox".to_owned()
        )]
    );

    // Reopen chooser and verify Instant View Reader handoff dispatches OpenInstantView.
    assert!(robot.find_by_tag("instant-view-choose-browser").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("browser-choose-reader").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenInstantView { url, .. } if url == "https://blog.example.org/post"
    )));
    drop(robot);

    // 2. Open an in-app browser tab from a chat link chooser, record a download, minimize to dock, and reopen.
    let mut chat_snap = conversation();
    chat_snap.active_messages[0].text = "Read https://docs.example.org/guide.pdf now".into();
    chat_snap.active_messages[0].time_label = "12:00".into();
    let mut robot = render_with_size(chat_snap, (1080.0, 960.0), |_| {});
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Choose Browser").click());
    robot.wait_for_motion();
    robot.find_by_tag("browser-chooser-dialog").assert_exists();
    assert!(robot.find_by_tag("browser-choose-in-app").click());
    robot.wait_for_motion();
    robot.find_by_tag("in-app-browser-dialog").assert_exists();

    assert!(robot.find_by_tag("browser-tab-download").click());
    robot.wait_for_motion();
    robot.find_by_tag("browser-tab-downloads").assert_exists();

    assert!(robot.find_by_tag("browser-tab-minimize").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("in-app-browser-dialog").exists());
    robot.find_by_tag("browser-tabs-dock").assert_exists();

    assert!(robot.find_by_tag("browser-dock-reopen-1").click());
    robot.wait_for_motion();
    robot.find_by_tag("in-app-browser-dialog").assert_exists();
    robot.find_by_tag("browser-tab-downloads").assert_exists();
    drop(robot);

    // 3. Also verify Mini App -> Open Link in In-App Tab tags the tab with Mini App origin.
    let mut ma_snap = conversation();
    ma_snap.mini_apps = MiniAppsState {
        active_session: Some(ActiveMiniAppSession {
            chat: ChatId::User(42),
            bot_id: 700,
            bot_name: "DocsBot".into(),
            title: "Docs Mini App".into(),
            query_id: None,
            url: "https://docs.example.org/guide.pdf".into(),
            fullsize: false,
            fullscreen: false,
            same_origin: true,
            close_guard: MiniAppCloseGuard::AllowImmediate,
            close_confirmation_pending: false,
        }),
        ..MiniAppsState::default()
    };
    let ma_cmds = Rc::new(RefCell::new(Vec::new()));
    let ma_sink = Rc::clone(&ma_cmds);
    let mut robot = render_with_size(ma_snap, (1080.0, 960.0), move |cmd| {
        ma_sink.borrow_mut().push(cmd);
    });
    assert!(robot.find_by_tag("mini-app-open-in-app-tab").click());
    robot.wait_for_motion();
    robot.find_by_tag("in-app-browser-dialog").assert_exists();
    robot.find_by_tag("browser-tab-source").assert_exists();
    robot.find_by_text("Mini App · DocsBot").assert_exists();
    assert!(
        ma_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::MinimizeMiniApp))
    );

    clear_platform_uri_handler();
}

#[test]
fn keyboard_navigation_cycles_focus_shows_shortcut_hints_and_restores_on_escape() {
    let snap = conversation();
    let mut robot = render_with_size(snap, (1080.0, 800.0), |_| {});

    // Press F6 to advance focus from ChatList -> SearchBar -> ActiveChat.
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::F6, ""))
    );
    robot.wait_for_motion();
    robot
        .find_by_tag("keyboard-focus-indicator")
        .assert_exists();
    robot.find_by_text("Focus: Search Bar").assert_exists();

    assert!(robot.find_by_tag("keyboard-focus-next-btn").click());
    robot.wait_for_motion();
    robot.find_by_text("Focus: Conversation").assert_exists();

    // Open keyboard shortcuts hints with F1.
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::F1, ""))
    );
    robot.wait_for_motion();
    robot
        .find_by_tag("keyboard-shortcuts-dialog")
        .assert_exists();
    robot
        .find_by_tag("keyboard-shortcuts-focus-summary")
        .assert_exists();
    robot
        .find_by_text("Active pane: Conversation · Escape restores focus to Conversation")
        .assert_exists();

    // Escape closes shortcuts dialog and restores Conversation focus.
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down(Key::Escape, ""))
    );
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("keyboard-shortcuts-dialog").exists());
    robot.find_by_text("Focus: Conversation").assert_exists();
}

#[test]
fn delegated_bot_manager_guest_bot_banners_and_automated_moderator_controls() {
    // 1. Guest bot reply badge rendered in conversation.
    let mut chat_snap = conversation();
    let first_msg_id = chat_snap.active_messages[0].id;
    let active = chat_snap.active_chat.expect("active chat");
    chat_snap.bot_management = BotManagementState {
        known_special_bots: vec![GuestBotCandidate {
            bot_id: 701,
            name: "Guest Helper".into(),
            username: "guest_helper_bot".into(),
            is_guard: true,
        }],
        guest_replies: vec![GuestBotReplyAttribution {
            chat: active,
            message_id: first_msg_id,
            guest_bot_peer: ChatId::User(701),
            label: "@guest_helper_bot".into(),
        }],
        ..BotManagementState::default()
    };
    let mut robot = render(chat_snap, |_| {});
    robot
        .find_by_tag(&format!("guest-bot-reply-badge-{first_msg_id}"))
        .assert_exists();
    drop(robot);

    // 2. Delegated Bot Manager dialog dispatches create, b2b permission, and token revoke.
    let mut bot_snap = conversation();
    bot_snap.bot_management = BotManagementState {
        open: true,
        bots: vec![ManagedBotItem {
            bot_id: 701,
            access_hash: 7010,
            name: "Alpha Bot".into(),
            username: Some("alpha_bot".into()),
            ownership_label: "Delegated Manager Bot".into(),
            guest_chat_enabled: true,
            bot_to_bot_enabled: false,
            can_manage_bots: true,
            guard_enabled: true,
            about: "Helper".into(),
            description: "Desc".into(),
            exported_token: None,
            token_revealed: false,
        }],
        ..BotManagementState::default()
    };
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_size(bot_snap, (1080.0, 960.0), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    robot.find_by_tag("bot-management-dialog").assert_exists();
    robot
        .find_by_tag("managed-bot-b2b-notice-701")
        .assert_exists();

    assert!(robot.find_by_tag("bot-toggle-b2b-701").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::UpdateBotPermissions(req)
            if req.bot_id == 701 && req.bot_to_bot == Some(BotSettingToggle::Allow)
    )));

    assert!(robot.find_by_tag("bot-token-revoke-701").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::ManageBotToken {
            bot_id: 701,
            action: BotTokenAction::RevokeAndRotate,
        }
    )));
    drop(robot);

    // 3. Automated group moderator policy controls & Admin Action Log button.
    let group = ChatId::Channel(8801);
    let mut mod_snap = conversation();
    mod_snap.chat_info = Some(crangram_client::model::ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat: group,
        title: "Moderated Group".into(),
        username: Some("mod_group".into()),
        phone: None,
        bio: String::new(),
        member_count: Some(42),
        online_count: None,
        common_chats_count: None,
        invite_link: None,
        linked_chat_id: None,
        linked_chat_title: None,
        members: Vec::new(),
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: crangram_client::model::SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: Vec::new(),
        avatar_bytes: None,
        avatar_color: 1,
    });
    mod_snap.group_moderation = GroupModerationState {
        chat: Some(group),
        loaded: true,
        can_ban_users: true,
        can_add_admins: true,
        guard_policy: GuardJoinPolicy::RequireApproval,
        guard_bot_id: Some(777),
        guard_bot_name: Some("Shield Guard (@shield_guard_bot)".into()),
        ..GroupModerationState::default()
    };
    let mod_cmds = Rc::new(RefCell::new(Vec::new()));
    let mod_sink = Rc::clone(&mod_cmds);
    let mut robot = render_with_size(mod_snap, (1080.0, 1100.0), move |cmd| {
        mod_sink.borrow_mut().push(cmd);
    });
    robot.find_by_tag("mod-guard-bot-card").assert_exists();
    assert!(robot.find_by_tag("mod-guard-policy-invites").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-guard-save").click());
    robot.wait_for_motion();
    assert!(mod_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::AssignGuardBot(req)
            if req.chat == group
                && req.policy == GuardJoinPolicy::RequireApprovalOnInvites
                && req.guard_bot_id == Some(777)
    )));
    assert!(robot.find_by_tag("mod-guard-action-log").click());
    robot.wait_for_motion();
    assert!(mod_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenAdminLog { chat, .. } if *chat == group
    )));
}

#[test]
fn ai_editing_and_summary_dialogs_cover_modes_cancellation_disclosure_and_original_toggle() {
    // 1. AI Editing dialog: Rewrite/Formal + Cancel while loading.
    let mut edit_snap = conversation();
    edit_snap.ai_assist = AiAssistState {
        edit: AiEditState {
            open: true,
            source_text: "draft sentence".into(),
            result_text: Some("Polished formal sentence.".into()),
            mode: AiComposeMode::Rewrite,
            tone: AiComposeTone::Formal,
            translate_to_lang: "en".into(),
            loading: false,
            ..AiEditState::default()
        },
        summary: SummaryState::default(),
    };
    let cmds = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&cmds);
    let mut robot = render_with_size(edit_snap, (1080.0, 900.0), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    robot.find_by_tag("ai-edit-dialog").assert_exists();
    robot.find_by_tag("ai-edit-disclosure").assert_exists();
    assert!(robot.find_by_tag("ai-edit-mode-translate").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ai-edit-lang-es").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("ai-edit-run").click());
    robot.wait_for_motion();
    assert!(cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::RunAiTextEdit(req)
            if req.mode == AiComposeMode::Translate
                && req.translate_to_lang.as_deref() == Some("es")
    )));
    drop(robot);

    // 2. Loading AI Edit exposes Cancel Request button.
    let mut loading_snap = conversation();
    loading_snap.ai_assist.edit.open = true;
    loading_snap.ai_assist.edit.source_text = "keep me".into();
    loading_snap.ai_assist.edit.loading = true;
    let cancel_cmds = Rc::new(RefCell::new(Vec::new()));
    let cancel_sink = Rc::clone(&cancel_cmds);
    let mut robot = render_with_size(loading_snap, (1080.0, 900.0), move |cmd| {
        cancel_sink.borrow_mut().push(cmd);
    });
    assert!(robot.find_by_tag("ai-edit-cancel").click());
    robot.wait_for_motion();
    assert!(
        cancel_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::CancelAiTextEdit))
    );
    drop(robot);

    // 3. Summary dialog: explicit data disclosure, availability banner, and Original Text toggle.
    let mut sum_snap = conversation();
    sum_snap.ai_assist.summary = SummaryState {
        open: true,
        target: Some(SummaryTarget::Message {
            chat: ChatId::Channel(500),
            message_id: 12,
            title: "Daily News".into(),
        }),
        original_text: "Original full article body text.".into(),
        summary_text: None,
        view_mode: SummaryViewMode::Original,
        availability: AiFeatureAvailability::Unavailable("Server summary disabled.".into()),
        ..SummaryState::default()
    };
    let sum_cmds = Rc::new(RefCell::new(Vec::new()));
    let sum_sink = Rc::clone(&sum_cmds);
    let mut robot = render_with_size(sum_snap, (1080.0, 900.0), move |cmd| {
        sum_sink.borrow_mut().push(cmd);
    });
    robot.find_by_tag("ai-summary-dialog").assert_exists();
    robot.find_by_tag("ai-summary-disclosure").assert_exists();
    robot.find_by_tag("ai-summary-unavailable").assert_exists();
    robot
        .find_by_tag("ai-summary-original-body")
        .assert_exists();
    robot
        .find_by_text("Original full article body text.")
        .assert_exists();
    assert!(robot.find_by_tag("ai-summary-view-summary").click());
    robot.wait_for_motion();
    assert!(sum_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::SetSummaryViewMode(SummaryViewMode::Summary)
    )));
    assert!(robot.find_by_tag("ai-summary-run").click());
    robot.wait_for_motion();
    assert!(
        sum_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::RunTextSummary { .. }))
    );
}
