//! Headless UI tests for creating groups/channels, opening Telegram links, and managing active sessions.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
#[path = "support/settings.rs"]
mod settings;
mod support;
use crangram_client::{
    AccountProfile, ActiveSessionSummary, ClientCommand, CreateChatKind, TextSpan, TextStyleKind,
};
use scroll::scroll_to;
use settings::tap_setting;
use support::{conversation, render};

#[test]
fn new_chat_dialog_creates_group_channel_and_opens_telegram_link() {
    let mut snap = conversation();
    snap.active_chat = None;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // Create Group
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("newchat-tab-group").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("new-group-title").click());
    assert!(robot.shell_mut().on_paste("Rust Builders"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("create-group-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CreateGroup { title, .. } if title == "Rust Builders"
    )));

    // Create Channel
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("newchat-tab-channel").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("new-channel-title").click());
    assert!(robot.shell_mut().on_paste("Daily Updates"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("new-channel-about").click());
    assert!(robot.shell_mut().on_paste("Pure Rust news"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("create-channel-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CreateChannel {
            title,
            about,
            kind: CreateChatKind::Channel,
        } if title == "Daily Updates" && about == "Pure Rust news"
    )));

    // Open Telegram invite link
    assert!(robot.find_by_tag("open-new-chat-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("newchat-tab-link").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("join-link-input").click());
    assert!(robot.shell_mut().on_paste("https://t.me/leetcode_daily/42"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("join-link-submit").click());
    robot.wait_for_motion();

    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(link) if link == "https://t.me/leetcode_daily/42"
    )));
}

fn settings_devices() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: Some("notmyname2".into()),
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Inactive".into(),
        avatar_bytes: None,
    });
    snap.active_sessions = vec![
        ActiveSessionSummary {
            hash: 0,
            current: true,
            unconfirmed: false,
            accepts_calls: true,
            accepts_secret_chats: false,
            device_model: "MacBook Pro".into(),
            platform: "macOS".into(),
            app_name: "CranGram".into(),
            app_version: "0.1.2".into(),
            country: "US".into(),
            ip: "127.0.0.1".into(),
            date_active: 1_700_000_100,
        },
        ActiveSessionSummary {
            hash: 99_887,
            current: false,
            unconfirmed: false,
            accepts_calls: true,
            accepts_secret_chats: false,
            device_model: "Old Laptop".into(),
            platform: "Linux".into(),
            app_name: "Telegram Desktop".into(),
            app_version: "5.0".into(),
            country: "DE".into(),
            ip: "10.0.0.2".into(),
            date_active: 1_700_000_000,
        },
    ];
    snap
}

#[test]
fn a_new_login_needs_explicit_review_before_permissions_appear() {
    let mut snap = settings_devices();
    snap.active_sessions[1].unconfirmed = true;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-sessions-toggle");

    tap_setting(&mut robot, "session-manage-99887");
    robot
        .find_by_text("Do you recognize this login?")
        .assert_exists();
    assert!(!robot.find_by_tag("device-calls").exists());
    assert!(!robot.find_by_tag("device-secret-chats").exists());
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::ChangeDevice { .. }))
    );
    assert!(robot.find_by_tag("device-confirm-login").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::ChangeDevice {
            hash: 99_887,
            setting: crangram_client::DeviceSetting::ConfirmLogin
        }
    )));
}

#[test]
fn settings_active_sessions_loads_and_terminates_remote_device() {
    let snap = settings_devices();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-sessions-toggle", 600.0);
    assert!(robot.find_by_tag("settings-sessions-toggle").click());
    robot.wait_for_motion();

    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadActiveSessions))
    );
    assert!(!robot.find_by_tag("session-manage-0").exists());
    tap_setting(&mut robot, "session-manage-99887");
    assert!(robot.find_by_tag("device-calls").click());
    assert!(robot.find_by_tag("device-secret-chats").click());
    robot.wait_for_motion();
    for expected in [
        crangram_client::DeviceSetting::Calls(false),
        crangram_client::DeviceSetting::SecretChats(true),
    ] {
        assert!(commands.borrow().iter().any(
            |c| matches!(c,ClientCommand::ChangeDevice{hash:99_887,setting} if *setting==expected)
        ));
    }
    assert!(!robot.find_by_tag("device-confirm-login").exists());
    robot.find_by_text("Current").assert_exists();
    scroll_to(&mut robot, "session-terminate-99887", 600.0);
    assert!(robot.find_by_tag("session-terminate-99887").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::TerminateSession(_)))
    );
    assert!(robot.find_by_text("Sign out").click());
    robot.wait_for_motion();

    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::TerminateSession(99_887)))
    );
}

#[test]
fn tag_taps_keep_the_conversation_open_and_search_for_the_full_tag() {
    for (tag, kind) in [
        ("#тег", TextStyleKind::Hashtag),
        ("$TEST", TextStyleKind::Cashtag),
    ] {
        let mut snap = conversation();
        let target = snap.active_chat.expect("active chat");
        snap.active_messages[0].text = tag.into();
        snap.active_messages[0].entities = vec![TextSpan {
            start: 0,
            end: tag.len(),
            kind,
        }];
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let time = Rc::new(coroflow::TestScheduler::new());
        let mut robot = support::render_with_scheduler(
            snap,
            move |cmd| sink.borrow_mut().push(cmd),
            Some(Rc::clone(&time)),
        );
        robot.set_viewport(320, 568);
        robot.wait_for_motion();
        assert!(robot.find_by_text(tag).click());
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_motion();
        assert!(robot.find_by_tag("in-chat-search-input").click());
        time.run_current();
        robot.wait_for_motion();
        assert!(robot.shell_mut().on_paste(" later"));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_motion();
        let commands = commands.borrow();
        let extended = format!("{tag} later");
        assert!(commands.iter().any(|cmd| matches!(cmd,
            ClientCommand::SearchChatMessages{chat,query} if *chat==target && query.text==extended
        )));

        assert!(!commands.iter().any(|cmd| matches!(
            cmd,
            ClientCommand::OpenChat(None) | ClientCommand::Search(_)
        )));
        let initial = commands.iter().filter(|cmd| {
            matches!(cmd,
                ClientCommand::SearchChatMessages{chat,query} if *chat==target && query.text==tag
            )
        });
        assert_eq!(initial.count(), 1);
    }
}

#[test]
fn telegram_mention_in_message_renders_and_dispatches_open_link() {
    let mut snap = conversation();
    snap.active_messages[0].text = "@leetcode_daily".into();
    snap.active_messages[0].entities = vec![TextSpan {
        start: 0,
        end: "@leetcode_daily".len(),
        kind: TextStyleKind::Mention,
    }];
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    assert!(robot.find_by_text("@leetcode_daily").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::OpenTelegramLink(link) if link == "@leetcode_daily"
    )));
}

#[test]
fn tapped_rich_links_keep_the_full_post_address_and_review_invites() {
    for target in [
        "https://t.me/public_test/17/82",
        "https://t.me/+ExampleInvite",
    ] {
        let mut snap = conversation();
        let label = "Read more";
        snap.active_messages[0].text = label.into();
        snap.active_messages[0].entities = vec![TextSpan {
            start: 0,
            end: label.len(),
            kind: TextStyleKind::Link(target.into()),
        }];
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let time = Rc::new(coroflow::TestScheduler::new());
        let mut robot = support::render_with_scheduler(
            snap,
            move |cmd| sink.borrow_mut().push(cmd),
            Some(Rc::clone(&time)),
        );
        time.run_current();
        assert!(robot.find_by_text(label).click());
        time.run_current();
        robot.wait_for_motion();
        let sent = commands.borrow();
        if target.contains('+') {
            robot.find_by_tag("join-link-submit").assert_exists();
            robot.find_by_text(target).assert_exists();
            assert!(
                !sent
                    .iter()
                    .any(|cmd| matches!(cmd, ClientCommand::OpenTelegramLink(_)))
            );
        } else {
            assert!(
                sent.iter()
                    .any(|cmd| matches!(cmd,ClientCommand::OpenTelegramLink(url) if url == target))
            );
        }
    }
}

fn account_settings() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Demo".into(),
        ..AccountProfile::default()
    });
    snap
}

#[test]
fn account_inactivity_requires_confirmation_and_reports_the_server_value() {
    use coroflow::MutableStateFlow;
    use crangram_client::{AccountInactivity as State, InactivityDays};
    let initial = account_settings();
    let updates = MutableStateFlow::new(initial.clone());
    let remote = updates.clone();
    let log = Rc::new(RefCell::new(Vec::new()));
    let sent = Rc::clone(&log);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        let mut snapshot = remote.value();
        match cmd {
            ClientCommand::LoadInactivity => {
                sent.borrow_mut().push("load");
                snapshot.inactivity = State::Current(InactivityDays::new(212).expect("current"));
            }
            ClientCommand::SetInactivity { current, requested } => {
                assert_eq!((current.days(), requested.days()), (212, 90));
                sent.borrow_mut().push("save");
                snapshot.inactivity = State::Updated(requested);
            }
            ClientCommand::LogOut => panic!("the timer must not sign out a device"),
            _ => return,
        }
        remote.set(snapshot);
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(initial, commands, None);
    robot.set_viewport(320, 640);
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-inactivity");
    robot
        .find_by_text("Current limit · 212 days")
        .assert_exists();
    assert!(robot.find_by_tag("inactivity-days").click());
    assert!(robot.shell_mut().on_paste("90"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("inactivity-review").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Change the limit from 212 days to 90 days?")
        .assert_exists();
    assert!(robot.find_by_tag("inactivity-back").click());
    robot.wait_for_motion();
    assert_eq!(*log.borrow(), ["load"]);
    assert!(robot.find_by_tag("inactivity-review").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("inactivity-confirm").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Current limit · 90 days")
        .assert_exists();
    assert!(!robot.find_by_tag("inactivity-confirm").exists());
    assert_eq!(*log.borrow(), ["load", "save"]);
}

#[test]
fn inactivity_retry_recovers_from_an_unavailable_setting_without_saving() {
    let mut snapshot = account_settings();
    snapshot.inactivity = crangram_client::AccountInactivity::Unconfirmed;
    let reads = Rc::new(std::cell::Cell::new(0));
    let sink = Rc::clone(&reads);
    let mut robot = render(snapshot, move |cmd| match cmd {
        ClientCommand::LoadInactivity => sink.set(sink.get() + 1),
        ClientCommand::SetInactivity { .. } | ClientCommand::LogOut => panic!("unexpected change"),
        _ => {}
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-inactivity");
    assert!(!robot.find_by_tag("inactivity-days").exists());
    assert!(robot.find_by_tag("inactivity-reload").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("inactivity-back").click());
    robot.wait_for_motion();
    robot.find_by_tag("settings-sheet").assert_exists();
    assert_eq!(reads.get(), 2);
}

fn open_blocked(robot: &mut support::Robot) {
    support::open_settings(robot);
    robot.wait_for_motion();
    tap_setting(robot, "settings-blocked");
}

fn blocked_settings(status: crangram_client::model::BlockStatus) -> crangram_client::AppSnapshot {
    use crangram_client::model::{BlockedPeer, BlockedPeers};
    let mut snap = conversation();
    snap.active_chat = None;
    snap.blocked = std::sync::Arc::new(BlockedPeers {
        peers: vec![BlockedPeer {
            chat: support::CHAT,
            name: "Demo Contact".into(),
        }],
        next: Some(1),
        status,
    });
    snap
}

#[test]
fn blocked_accounts_open_from_settings_and_offer_unblock_and_paging() {
    use crangram_client::model::{BlockAction, BlockStatus};
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(blocked_settings(BlockStatus::Ready), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    robot.set_viewport(390, 844);
    open_blocked(&mut robot);
    robot.find_by_text("Demo Contact").assert_exists();
    for tag in ["unblock-1", "blocked-page", "blocked-back"] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_tag("settings-blocked").assert_exists();
    let commands = commands.borrow();
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadBlocked))
    );
    assert!(commands.iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateUserBlock {
            chat: support::CHAT,
            action: BlockAction::Unblock
        }
    )));
    assert!(
        commands
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadMoreBlocked))
    );
}

#[test]
fn blocked_users_keep_the_pending_row_visible_and_disable_duplicate_taps() {
    use crangram_client::model::BlockStatus;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        blocked_settings(BlockStatus::Updating(support::CHAT)),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    open_blocked(&mut robot);
    robot.find_by_text("Unblocking…").assert_exists();
    let _ = robot.find_by_tag("unblock-1").click();
    let _ = robot.find_by_tag("blocked-page").click();
    robot.wait_for_idle();
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateUserBlock { .. } | ClientCommand::LoadMoreBlocked
    )));
}

fn connected_sites(status: crangram_client::WebsiteStatus) -> crangram_client::AppSnapshot {
    use crangram_client::{Website, WebsiteAccess, WebsiteId};
    let mut snap = conversation();
    snap.active_chat = None;
    snap.websites = std::sync::Arc::new(WebsiteAccess {
        sites: vec![Website {
            id: WebsiteId(12),
            domain: "calendar.example".into(),
            bot: Some("Calendar bot".into()),
            browser: "Browser".into(),
            platform: "Desktop".into(),
            region: "Example".into(),
            ip: "192.0.2.10".into(),
            created: 1_750_000_000,
            active: 1_755_000_000,
        }],
        status,
    });
    snap
}

fn open_websites(robot: &mut support::Robot) {
    support::open_settings(robot);
    robot.wait_for_motion();
    tap_setting(robot, "settings-websites");
}

#[test]
fn website_access_requires_separate_confirmation_for_one_login_and_all_logins() {
    use crangram_client::{WebsiteId, WebsiteRevocation, WebsiteStatus};
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(connected_sites(WebsiteStatus::Ready), move |cmd| {
        sink.borrow_mut().push(cmd);
    });
    robot.set_viewport(320, 640);
    open_websites(&mut robot);
    robot.find_by_text("calendar.example").assert_exists();
    robot.find_by_text("Calendar bot").assert_exists();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadWebsites))
    );
    let revoked = || {
        commands
            .borrow()
            .iter()
            .filter_map(|c| match c {
                ClientCommand::RevokeWebsite(target) => Some(*target),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for tag in ["website-row-0", "website-cancel", "website-row-0"] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
        assert!(revoked().is_empty());
    }
    robot.find_by_text("Browser").assert_exists();
    for tag in [
        "website-confirm",
        "websites-disconnect-all",
        "website-confirm",
        "websites-back",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_tag("settings-websites").assert_exists();
    assert_eq!(
        revoked(),
        [
            WebsiteRevocation::One(WebsiteId(12)),
            WebsiteRevocation::All
        ]
    );
    assert!(!commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::TerminateOtherSessions | ClientCommand::TerminateSession(_)
    )));
}

#[test]
fn website_disconnect_keeps_rows_visible_and_blocks_repeat_actions_until_acknowledged() {
    use crangram_client::{WebsiteRevocation, WebsiteStatus};
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(
        connected_sites(WebsiteStatus::Revoking(WebsiteRevocation::All)),
        move |cmd| sink.borrow_mut().push(cmd),
    );
    open_websites(&mut robot);
    robot.find_by_text("Disconnecting…").assert_exists();
    robot.find_by_text("calendar.example").assert_exists();
    commands.borrow_mut().clear();
    for tag in [
        "website-row-0",
        "websites-disconnect-all",
        "websites-refresh",
    ] {
        let _ = robot.find_by_tag(tag).click();
        robot.wait_for_idle();
        assert!(robot.find_by_tag("website-confirm").bounds().is_none());
    }
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadWebsites | ClientCommand::RevokeWebsite(_)
    )));
}

#[test]
fn download_queue_targets_the_displayed_document_across_chats() {
    use std::sync::Arc;

    use crangram_client::model::{ChatId, DownloadAction, DownloadStatus, FileProgress};
    let mut snap = account_settings();
    snap.downloads = Arc::from([
        FileProgress {
            chat: ChatId::User(9),
            message_id: 7,
            document_id: 80,
            name: Arc::from("Field notes.pdf"),
            percent: 42,
            status: DownloadStatus::Loading,
        },
        FileProgress {
            chat: ChatId::Channel(9),
            message_id: 7,
            document_id: 81,
            name: Arc::from("Recording"),
            percent: 13,
            status: DownloadStatus::Failed,
        },
    ]);
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-downloads");
    robot.find_by_text("Field notes.pdf").assert_exists();
    robot.find_by_text("Downloading · 42%").assert_exists();
    assert!(robot.find_by_text("Pause all").bounds().is_none());
    assert!(robot.find_by_text("Pause").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Retry").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("downloads-back").click());
    robot.wait_for_motion();
    robot.find_by_tag("settings-downloads").assert_exists();
    let actions = commands
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::ManageDownload {
                chat,
                message_id,
                document_id,
                action,
            } => Some((*chat, *message_id, *document_id, *action)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actions,
        [
            (ChatId::User(9), 7, 80, DownloadAction::Pause),
            (ChatId::Channel(9), 7, 81, DownloadAction::Resume),
        ]
    );
}

#[test]
fn clearing_media_in_settings_requires_confirmation_and_can_be_cancelled() {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(account_settings(), move |cmd| sink.borrow_mut().push(cmd));
    let clears = || {
        commands
            .borrow()
            .iter()
            .filter(|cmd| matches!(cmd, ClientCommand::ClearCache))
            .count()
    };
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-clear-cache");
    robot.find_by_tag("cache-clear-dialog").assert_exists();
    assert!(robot.find_by_tag("cache-clear-cancel").click());
    robot.wait_for_motion();
    assert_eq!(clears(), 0);
    tap_setting(&mut robot, "settings-clear-cache");
    assert!(robot.find_by_text("Confirm Clear").click());
    robot.wait_for_motion();
    assert_eq!(clears(), 1);
}

#[test]
fn storage_reports_refresh_on_request_without_clearing_any_media() {
    use std::sync::Arc;

    use coroflow::{MutableStateFlow, TestScheduler};
    use crangram_client::{
        ChatId,
        client::storage_usage::{ChatStorage, StorageUsage},
    };

    let usage = MutableStateFlow::new(Arc::new(StorageUsage {
        chats: vec![ChatStorage {
            chat: ChatId::Group(7),
            title: "Field notes".into(),
            bytes: 3 * 1024,
        }],
        account: None,
        shared_bytes: 1024,
        other_bytes: 512,
        unsent_bytes: 512,
        files: Some(crangram_client::client::storage_usage::FileCacheUsage {
            limit: crangram_client::storage::FileCacheLimit::default(),
            used_bytes: 3 * 1024,
        }),
        ..StorageUsage::default()
    }));
    let time = Rc::new(TestScheduler::new());
    let commands = crangram_ui::PreviewCommands::new(|cmd| {
        assert!(!matches!(cmd, ClientCommand::ClearCache));
    })
    .with_storage_usage(usage.as_state_flow());
    let mut robot = support::render_commands(account_settings(), commands, Some(Rc::clone(&time)));
    robot.set_viewport(320, 568);
    time.advance_until_idle();
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    time.advance_until_idle();
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-storage");
    time.run_current();
    robot.wait_for_motion();
    for label in [
        "5.0 KB",
        "Field notes",
        "3.0 KB",
        "Shared files",
        "Unsent attachments",
    ] {
        robot.find_by_text(label).assert_exists();
    }
    assert!(robot.find_by_tag("storage-file-limit").click());
    robot.wait_for_motion();
    robot.find_by_tag("storage-limit-mib").assert_exists();
    assert!(robot.find_by_tag("storage-limit-cancel").click());
    robot.wait_for_motion();
    robot.find_by_text("Field notes").assert_exists();
    usage.set(Arc::new(StorageUsage {
        incomplete: true,
        ..StorageUsage::default()
    }));
    assert!(robot.find_by_tag("storage-refresh").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("storage-incomplete").assert_exists();
    robot.find_by_text("Unavailable").assert_exists();
    assert!(robot.find_by_text("Field notes").bounds().is_none());
    usage.set(Arc::new(StorageUsage::default()));
    assert!(robot.find_by_tag("storage-refresh").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("storage-empty").assert_exists();
    assert!(robot.find_by_tag("storage-back").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("settings-storage").assert_exists();
}

#[test]
fn download_batches_target_only_running_or_paused_files_in_the_displayed_queue() {
    use std::sync::Arc;

    use coroflow::MutableStateFlow;
    use crangram_client::model::{ChatId, DownloadBatch, DownloadStatus, FileProgress};

    let mut page = account_settings();
    let item = |chat, document_id, status| FileProgress {
        chat,
        message_id: 7,
        document_id,
        status,
        name: "Notes.pdf".into(),
        percent: 23,
    };
    let first = item(ChatId::User(7), 10, DownloadStatus::Loading);
    let second = item(ChatId::Channel(7), 11, DownloadStatus::Loading);
    let paused = item(ChatId::Group(7), 12, DownloadStatus::Paused);
    let failed = item(ChatId::User(8), 13, DownloadStatus::Failed);
    page.downloads = Arc::from([first, second, paused.clone(), failed.clone()]);
    let updates = MutableStateFlow::new(page.clone());
    let actions = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&actions);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ManageDownloads { files, action } = cmd {
            let targets = files
                .iter()
                .filter(|row| action.includes(row.status))
                .map(|f| (f.chat, f.message_id, f.document_id))
                .collect::<Vec<_>>();
            sink.borrow_mut().push((action, targets));
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(page.clone(), commands, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-downloads");
    assert!(robot.find_by_text("Resume all").bounds().is_none());
    assert!(robot.find_by_text("Pause all").click());
    robot.wait_for_motion();
    assert_eq!(
        actions.take(),
        [(
            DownloadBatch::Pause,
            vec![(ChatId::User(7), 7, 10), (ChatId::Channel(7), 7, 11),]
        )]
    );

    // One transfer finished. A new document replaced another in the same message.
    let replacement = item(ChatId::Channel(7), 14, DownloadStatus::Interrupted);
    page.downloads = Arc::from([replacement, paused.clone(), failed.clone()]);
    updates.set(page.clone());
    robot.wait_for_motion();
    robot.find_by_text("Interrupted · 23%").assert_exists();
    assert!(robot.find_by_text("Pause all").bounds().is_none());
    assert!(robot.find_by_text("Resume all").click());
    robot.wait_for_motion();
    assert_eq!(
        actions.take(),
        [(
            DownloadBatch::Resume,
            vec![(ChatId::Channel(7), 7, 14), (ChatId::Group(7), 7, 12),]
        )]
    );
    page.downloads = Arc::from([
        item(ChatId::Channel(7), 14, DownloadStatus::Checking),
        paused,
    ]);
    updates.set(page.clone());
    robot.wait_for_motion();
    robot.find_by_text("Checking message · 23%").assert_exists();
    assert!(robot.find_by_text("Resume all").bounds().is_none());
    page.downloads = Arc::from([failed]);
    updates.set(page);
    robot.wait_for_motion();
    assert!(robot.find_by_text("Resume all").bounds().is_none());
    robot.find_by_text("Retry").assert_exists();
}

#[test]
fn storage_clear_confirms_one_chat_and_remeasures_after_dispatch() {
    use std::sync::Arc;

    use coroflow::{MutableStateFlow, TestScheduler};
    use crangram_client::{
        ChatId,
        client::storage_usage::{ChatStorage, StorageUsage},
    };
    let chat = ChatId::Group(7);
    let mut snap = account_settings();
    let owner = crangram_client::AccountKey::new(crangram_mtproto::Environment::Production, 7);
    snap.accounts.active_account = Some(owner);
    let usage = MutableStateFlow::new(Arc::new(StorageUsage {
        account: Some(owner),
        chats: vec![ChatStorage {
            chat,
            title: "Study group".into(),
            bytes: 3072,
        }],
        ..StorageUsage::default()
    }));
    let events = Rc::new(RefCell::new(Vec::new()));
    let sent = Rc::clone(&events);
    let updates = usage.clone();
    let commands = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::ClearChatCache {
            account,
            chat: target,
        } => {
            assert_eq!(account, owner);
            sent.borrow_mut().push(target);
            updates.set(Arc::new(StorageUsage {
                account: Some(owner),
                ..StorageUsage::default()
            }));
        }
        ClientCommand::ClearCache => panic!("global cache"),
        _ => {}
    })
    .with_storage_usage(usage.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = support::render_commands(snap, commands, Some(Rc::clone(&time)));
    robot.set_viewport(320, 568);
    time.advance_until_idle();
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    time.advance_until_idle();
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-storage");
    time.run_current();
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("storage-chat-{}", chat.stable_key()))
            .click()
    );
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("chat-cache-confirmation").assert_exists();
    assert!(!robot.find_by_tag("chat-cache-browse").exists());
    assert!(robot.find_by_tag("chat-cache-cancel").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(events.borrow().is_empty());
    assert!(
        robot
            .find_by_tag(&format!("storage-chat-{}", chat.stable_key()))
            .click()
    );
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("chat-cache-remove").click());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(events.borrow().as_slice(), &[chat]);
    robot.find_by_tag("storage-empty").assert_exists();
}

#[test]
fn a_storage_confirmation_does_not_transfer_to_the_next_account() {
    use std::sync::Arc;

    use coroflow::{MutableStateFlow, TestScheduler};
    use crangram_client::{
        AccountKey, ChatId,
        client::storage_usage::{ChatStorage, StorageUsage},
    };
    use crangram_mtproto::Environment;
    let chat = ChatId::Group(7);
    let mut snap = account_settings();
    snap.accounts.active_account = Some(AccountKey::new(Environment::Production, 7));
    let usage = MutableStateFlow::new(Arc::new(StorageUsage {
        account: snap.accounts.active_account,
        chats: vec![ChatStorage {
            chat,
            title: "Study group".into(),
            bytes: 3072,
        }],
        ..StorageUsage::default()
    }));
    let updates = MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        assert!(!matches!(
            cmd,
            ClientCommand::ClearChatCache { .. } | ClientCommand::ClearCache
        ));
    })
    .with_storage_usage(usage.as_state_flow())
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = support::render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
    time.advance_until_idle();
    robot.wait_for_motion();
    support::open_settings(&mut robot);
    time.advance_until_idle();
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-storage");
    time.run_current();
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag(&format!("storage-chat-{}", chat.stable_key()))
            .click()
    );
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("chat-cache-confirmation").assert_exists();
    snap.accounts.active_account = Some(AccountKey::new(Environment::Production, 8));
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("chat-cache-remove").exists());
    assert!(!robot.find_by_tag("chat-cache-confirmation").exists());
}
