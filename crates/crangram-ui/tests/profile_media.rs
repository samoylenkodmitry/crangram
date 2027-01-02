//! Headless UI tests for account usernames and profile photo/video history (`D06`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{
    ClientCommand, ProfileMediaState, ProfilePhotoEntry, ProfilePhotoVisibility,
    ProfileUsernameCheckState, PublicUsername,
};
use scroll::scroll_to;
use support::render;

#[path = "support/profile_settings.rs"]
mod settings;
use settings::settings_snapshot;
#[path = "support/settings.rs"]
mod settings_page;
use settings_page::tap_setting;

#[test]
fn settings_profile_media_checks_saves_toggles_and_reorders_usernames() {
    let snap = settings_snapshot(ProfileMediaState {
        usernames: vec![
            PublicUsername {
                username: "primary_dev".into(),
                editable: true,
                active: true,
            },
            PublicUsername {
                username: "frag_handle".into(),
                editable: false,
                active: true,
            },
        ],
        username_check: ProfileUsernameCheckState::Available {
            username: "fresh_name".into(),
        },
        photos_loaded: true,
        ..ProfileMediaState::default()
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    support::open_settings(&mut robot);
    robot.wait_for_motion();
    click_in_list(&mut robot, "settings-sheet", "settings-profile-media");

    robot.find_by_tag("profile-media-dialog").assert_exists();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadProfilePhotos { load_more: false }))
    );
    robot
        .find_by_text("@fresh_name is available")
        .assert_exists();

    assert!(robot.find_by_tag("profile-username-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("rust_coder"));
    robot.wait_for_motion();

    assert!(robot.find_by_tag("profile-username-check").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::CheckAccountUsername(name) if name.contains("rust_coder")
    )));

    assert!(robot.find_by_tag("profile-username-save").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::UpdateAccountUsername(name) if name.contains("rust_coder")
    )));

    assert!(
        robot
            .find_by_tag("profile-username-toggle-frag_handle")
            .click()
    );
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::TogglePublicUsername {
            username,
            active: false,
        } if username == "frag_handle"
    )));

    assert!(robot.find_by_tag("profile-username-up-frag_handle").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::ReorderPublicUsernames(order)
            if order == &["frag_handle".to_owned(), "primary_dev".to_owned()]
    )));
}

#[test]
fn settings_profile_media_manages_photo_history_visibility_and_2step_delete() {
    let snap = settings_snapshot(ProfileMediaState {
        photos: vec![
            ProfilePhotoEntry {
                id: 501,
                access_hash: 11,
                file_reference: vec![1],
                date: 1_700_000_001,
                dc_id: 2,
                is_video: false,
                is_active: true,
                thumb_bytes: None,
            },
            ProfilePhotoEntry {
                id: 502,
                access_hash: 22,
                file_reference: vec![2],
                date: 1_700_000_000,
                dc_id: 2,
                is_video: true,
                is_active: false,
                thumb_bytes: None,
            },
        ],
        photos_loaded: true,
        photos_has_more: true,
        ..ProfileMediaState::default()
    });

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    support::open_settings(&mut robot);
    robot.wait_for_motion();
    click_in_list(&mut robot, "settings-sheet", "settings-profile-media");

    robot.find_by_tag("profile-photo-card-501").assert_exists();
    robot.find_by_tag("profile-photo-card-502").assert_exists();
    assert!(!robot.find_by_tag("profile-photo-set-main-501").exists());
    robot
        .find_by_tag("profile-photo-set-main-502")
        .assert_exists();

    assert!(robot.find_by_tag("profile-vis-fallback").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Public fallback photo is shown to people restricted from your main photo.")
        .assert_exists();

    assert!(robot.find_by_tag("profile-photo-set-main-502").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetActiveProfilePhoto {
            photo_id: 502,
            visibility: ProfilePhotoVisibility::Main,
        }
    )));

    for confirm in [false, true] {
        assert!(robot.find_by_tag("profile-photo-set-fallback-501").click());
        robot.wait_for_motion();
        robot
            .find_by_tag("profile-audience-warning")
            .assert_exists();
        assert!(!commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::SetActiveProfilePhoto {
                visibility: ProfilePhotoVisibility::PublicFallback,
                ..
            }
        )));
        let action = if confirm {
            "profile-photo-confirm"
        } else {
            "profile-photo-cancel"
        };
        assert!(robot.find_by_tag(action).click());
        robot.wait_for_motion();
    }
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetActiveProfilePhoto {
            photo_id: 501,
            visibility: ProfilePhotoVisibility::PublicFallback,
        }
    )));

    // 2-step delete confirmation prevents accidental removal on first tap.
    assert!(robot.find_by_tag("profile-photo-delete-502").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DeleteProfilePhotos(_)))
    );
    assert!(robot.find_by_text("Confirm Delete").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DeleteProfilePhotos(ids) if ids == &[502]
    )));

    let dialog_bounds = robot
        .find_by_tag("profile-media-dialog")
        .bounds()
        .expect("profile media dialog");
    scroll_to(
        &mut robot,
        "profile-photos-more",
        dialog_bounds.y + dialog_bounds.height - 16.0,
    );
    assert!(robot.find_by_tag("profile-photos-more").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadProfilePhotos { load_more: true }))
    );
}

#[test]
fn stars_balance_is_requested_only_from_settings() {
    let snap = settings_snapshot(ProfileMediaState::default());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    robot.find_by_text("My Stars").assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadStarsBalance))
    );
    tap_setting(&mut robot, "settings-stars-balance");
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|c| matches!(c, ClientCommand::LoadStarsBalance))
            .count(),
        1
    );
}

#[test]
fn settings_hides_the_last_failure_until_requested_and_offers_retry() {
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.stars_balance = crangram_client::StarsBalance::Unavailable;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    robot.find_by_text("My Stars").assert_exists();
    tap_setting(&mut robot, "settings-stars-balance");
    robot
        .find_by_text("Stars unavailable · Retry")
        .assert_exists();
    tap_setting(&mut robot, "settings-stars-balance");
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(|c| matches!(c, ClientCommand::LoadStarsBalance))
            .count(),
        2
    );
}

#[test]
fn settings_shows_the_exact_fraction_and_blocks_a_second_request_while_loading() {
    use crangram_client::{StarAmount, StarsBalance};
    let amount = StarAmount::from_parts(42, 750_000_000).expect("valid amount");
    for state in [StarsBalance::Available(amount), StarsBalance::Loading] {
        let mut snap = settings_snapshot(ProfileMediaState::default());
        snap.self_extended_profile.stars_balance = state;
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
        support::open_settings(&mut robot);
        robot.wait_for_motion();
        assert!(!robot.find_by_text("42.75 Stars · Refresh").exists());
        tap_setting(&mut robot, "settings-stars-balance");
        let requested = commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::LoadStarsBalance));
        if state == StarsBalance::Loading {
            assert!(!requested);
            robot.find_by_text("Loading Stars…").assert_exists();
        } else {
            assert!(requested);
            robot.find_by_text("42.75 Stars · Refresh").assert_exists();
        }
    }
}

#[test]
fn my_stars_opens_a_separate_history_page_and_can_return() {
    let snap = settings_snapshot(ProfileMediaState::default());
    let mut robot = render(snap, |_| {});
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("settings-stars-history").exists());
    tap_setting(&mut robot, "settings-stars-balance");
    tap_setting(&mut robot, "settings-stars-history");
    robot.find_by_text("No Stars transactions").assert_exists();
    assert!(robot.find_by_tag("stars-history-back").click());
    robot.wait_for_motion();
    robot.find_by_tag("settings-stars-balance").assert_exists();
}

#[test]
fn transactions_show_refunds_and_keep_the_current_page_on_a_failed_load() {
    use coroflow::MutableStateFlow;
    use crangram_client::{
        SearchPhase, StarAmount, StarTransaction, StarTransferStatus, StarsPage,
    };
    let mut snap = settings_snapshot(ProfileMediaState::default());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    snap.self_extended_profile.stars_history.phase = SearchPhase::Loading;
    let updates = MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::LoadStarsHistory(page) = cmd {
            sink.borrow_mut().push(page);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-stars-balance");
    assert!(sent.borrow().is_empty());
    tap_setting(&mut robot, "settings-stars-history");
    robot.find_by_text("Loading transactions…").assert_exists();
    assert!(!robot.find_by_tag("stars-history-load").exists());
    let history = &mut snap.self_extended_profile.stars_history;
    history.phase = SearchPhase::Ready;
    history.next_offset = Some("next".into());
    history.entries = std::sync::Arc::new(vec![
        StarTransaction {
            id: "pair".into(),
            refund: false,
            date: 1_710_000_123,
            source: "Test shop".into(),
            title: Some("Journal".into()),
            amount: StarAmount::from_parts(-3, 0).expect("amount"),
            status: StarTransferStatus::Complete,
        },
        StarTransaction {
            id: "pair".into(),
            refund: true,
            date: 1_710_000_124,
            source: "Test shop".into(),
            title: None,
            amount: StarAmount::from_parts(3, 0).expect("amount"),
            status: StarTransferStatus::Pending,
        },
    ]);
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot.find_by_text("Journal · Test shop").assert_exists();
    robot.find_by_text("-3 Stars").assert_exists();
    robot
        .find_by_text("Refund · 3 Stars · Pending")
        .assert_exists();
    assert!(robot.find_by_text("Older transactions").click());
    robot.wait_for_motion();
    snap.self_extended_profile.stars_history.phase = SearchPhase::Failed;
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_text("-3 Stars").assert_exists();
    assert!(robot.find_by_text("Retry").click());
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow().as_slice(),
        [StarsPage::Latest, StarsPage::Older, StarsPage::Older]
    );
}

#[test]
fn subscriptions_keep_the_billing_period_and_retry_only_the_failed_page() {
    use coroflow::MutableStateFlow;
    use crangram_client::{
        SearchPhase, StarAmount, StarSubscription, StarsPage, SubscriptionStatus,
    };
    let mut snap = settings_snapshot(ProfileMediaState::default());
    let list = &mut snap.self_extended_profile.stars_subscriptions;
    list.entries = std::sync::Arc::new(vec![StarSubscription {
        revision: 1,
        can_rejoin: false,
        id: "weekly".into(),
        title: Some("Book club".into()),
        source: "Library".into(),
        amount: StarAmount::from_parts(123, 0).expect("amount"),
        period: std::time::Duration::from_secs(604_800),
        until_date: 1_900_000_000,
        status: SubscriptionStatus::InsufficientBalance,
    }]);
    list.next_offset = Some("more".into());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::LoadStarsSubscriptions(page) => sink.borrow_mut().push(page),
        ClientCommand::LoadStarsHistory(_) => panic!("Unexpected transaction request"),
        _ => {}
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-stars-balance");
    assert!(robot.find_by_tag("settings-stars-subscriptions").click());
    robot.wait_for_motion();
    robot.find_by_text("Book club · Library").assert_exists();
    robot.find_by_text("123 Stars every 7 days").assert_exists();
    robot.find_by_text("Insufficient Stars").assert_exists();
    assert!(robot.find_by_text("Older subscriptions").click());
    robot.wait_for_motion();
    snap.self_extended_profile.stars_subscriptions.phase = SearchPhase::Failed;
    updates.set(snap);
    robot.wait_for_motion();
    robot.find_by_text("Book club · Library").assert_exists();
    assert!(robot.find_by_text("Retry").click());
    robot.wait_for_motion();
    assert_eq!(
        sent.borrow().as_slice(),
        [StarsPage::Latest, StarsPage::Older, StarsPage::Older]
    );
}

#[test]
fn account_limits_follow_the_active_plan_and_only_load_on_request() {
    use crangram_client::{AccountLimits, LimitPair};
    for premium in [false, true] {
        let mut snapshot = settings_snapshot(ProfileMediaState::default());
        snapshot.profile.as_mut().expect("profile").premium = premium;
        snapshot.self_extended_profile.account_limits = AccountLimits::Available {
            premium: Some(premium),
            rows: vec![
                LimitPair::Count {
                    name: "Chat folders",
                    standard: 12,
                    premium: 28,
                },
                LimitPair::Upload {
                    standard: 1 << 30,
                    premium: 2 << 30,
                },
            ],
        };
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snapshot, move |cmd| sink.borrow_mut().push(cmd));
        let requested = || {
            commands
                .borrow()
                .iter()
                .filter(|cmd| matches!(cmd, ClientCommand::LoadAccountLimits))
                .count()
        };
        support::open_settings(&mut robot);
        robot.wait_for_motion();
        robot
            .find_by_text(if premium {
                "Premium account · View limits"
            } else {
                "Compare account limits"
            })
            .assert_exists();
        assert_eq!(requested(), 0);
        tap_setting(&mut robot, "settings-account-limits");
        assert_eq!(requested(), 1);
        robot
            .find_by_text(if premium {
                "Your plan is Premium"
            } else {
                "Your plan is Standard"
            })
            .assert_exists();
        robot
            .find_by_text("Standard 12 · Premium 28")
            .assert_exists();
        robot
            .find_by_text("Standard 1.00 GB · Premium 2.00 GB")
            .assert_exists();
        tap_setting(&mut robot, "settings-hide-limits");
        assert!(!robot.find_by_text("Standard 12 · Premium 28").exists());
        assert_eq!(requested(), 1);
    }
}

#[test]
fn limits_do_not_guess_the_plan_or_duplicate_pending_requests() {
    use crangram_client::{AccountLimits, LimitPair};
    for (state, label, expected) in [
        (AccountLimits::Loading, "Loading limits…", 0),
        (AccountLimits::Unavailable, "Limits unavailable · Retry", 2),
        (
            AccountLimits::Available {
                premium: None,
                rows: vec![LimitPair::Count {
                    name: "Pinned chats",
                    standard: 6,
                    premium: 13,
                }],
            },
            "Standard and Premium limits",
            2,
        ),
    ] {
        let mut snapshot = settings_snapshot(ProfileMediaState::default());
        snapshot.self_extended_profile.account_limits = state;
        let sent = Rc::new(std::cell::Cell::new(0));
        let sink = Rc::clone(&sent);
        let mut robot = render(snapshot, move |cmd| {
            if matches!(cmd, ClientCommand::LoadAccountLimits) {
                sink.set(sink.get() + 1);
            }
        });
        support::open_settings(&mut robot);
        robot.wait_for_motion();
        tap_setting(&mut robot, "settings-account-limits");
        robot.find_by_text(label).assert_exists();
        assert!(!robot.find_by_text("Your plan is Standard").exists());
        let _ = robot.find_by_tag("settings-account-limits").click();
        robot.wait_for_motion();
        assert_eq!(sent.get(), expected);
    }
}

#[test]
fn business_settings_request_the_list_only_on_open_and_accept_a_custom_prefill() {
    let snap = business_settings();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadBusinessLinks))
    );
    tap_setting(&mut robot, "settings-business-links");
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::LoadBusinessLinks))
    );
    for line in ["Flowers", "21 views", "Three roses", "https://t.me/m/Book"] {
        robot.find_by_text(line).assert_exists();
    }
    for (tag, input) in [
        ("business-link-title", "Pickup"),
        ("business-link-message", "Please reserve **two** roses"),
    ] {
        assert!(robot.find_by_tag(tag).click());
        assert!(robot.shell_mut().on_paste(input));
        robot.wait_for_motion();
    }
    assert!(robot.find_by_tag("business-link-create").click());
    robot.wait_for_motion();
    assert_eq!(
        commands
            .borrow()
            .iter()
            .filter(
                |cmd| matches!(cmd,ClientCommand::CreateBusinessLink {title,message}
        if title=="Pickup" && message=="Please reserve **two** roses")
            )
            .count(),
        1
    );
}

#[test]
fn business_link_recovery_requires_a_refresh_without_repeating_creation() {
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.business_links.status =
        crangram_client::BusinessLinkStatus::RefreshRequired;
    let calls = Rc::new(RefCell::new(0));
    let sink = Rc::clone(&calls);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::LoadBusinessLinks => *sink.borrow_mut() += 1,
        ClientCommand::CreateBusinessLink { .. } => panic!("no automatic retry"),
        _ => {}
    });
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-links");
    assert!(robot.find_by_tag("business-link-refresh").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("business-link-create").exists());
    assert_eq!(*calls.borrow(), 2);
}

fn business_settings() -> crangram_client::AppSnapshot {
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.business_links = crangram_client::BusinessLinks {
        entries: vec![crangram_client::BusinessLink {
            url: "https://t.me/m/Book".into(),
            title: Some("Flowers".into()),
            message: "Three roses".into(),
            views: 21,
        }]
        .into(),
        status: crangram_client::BusinessLinkStatus::Ready,
    };

    snap
}

#[test]
fn business_link_edits_start_with_the_saved_text_and_delete_requires_confirmation() {
    use crangram_client::BusinessLinkChange;
    let changes = Rc::new(RefCell::new(Vec::new()));
    let actions = Rc::clone(&changes);
    let mut robot = render(business_settings(), move |cmd| {
        if let ClientCommand::ChangeBusinessLink { original, change } = cmd {
            assert_eq!(original.url, "https://t.me/m/Book");
            actions.borrow_mut().push(change);
        }
    });
    robot.set_viewport(420, 1200);
    let click = |robot: &mut support::Robot, tag: &str| {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-links");
    for tag in [
        "business-link-delete",
        "business-link-cancel",
        "business-link-edit",
    ] {
        click(&mut robot, tag);
    }
    assert!(changes.borrow().is_empty());
    click(&mut robot, "business-edit-save");
    assert!(
        matches!(changes.borrow().as_slice(),[BusinessLinkChange::Edit {title,message}] if title=="Flowers" && message=="Three roses")
    );
    click(&mut robot, "business-link-cancel");
    click(&mut robot, "business-link-delete");
    assert_eq!(changes.borrow().len(), 1);
    click(&mut robot, "business-delete-confirm");
    assert!(matches!(
        changes.borrow().last(),
        Some(BusinessLinkChange::Delete)
    ));
}

#[test]
fn quick_replies_check_a_shortcut_before_showing_the_message_editor() {
    use crangram_client::{QuickReplyAction as Action, QuickReplyStatus as Status};
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.quick_replies.status = Status::Ready;
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::QuickReply(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    tap_setting(&mut robot, "settings-quick-replies");
    assert!(!robot.find_by_tag("quick-reply-save").exists());
    assert!(robot.find_by_tag("quick-reply-name").click());
    assert!(robot.shell_mut().on_paste("/hours"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("quick-reply-new").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[Action::Load, Action::Prepare("/hours".into())]
    );
}

#[path = "profile_media/quick_file.rs"]
mod quick_file;

fn quick_editor() -> (
    support::Robot,
    Rc<RefCell<Vec<crangram_client::QuickReplyAction>>>,
) {
    use crangram_client::QuickReplyStatus as Status;
    let mut snap = settings_snapshot(ProfileMediaState::default());
    snap.self_extended_profile.quick_replies.status = Status::Compose("hours".into());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::QuickReply(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-quick-replies");
    robot.find_by_text("/hours").assert_exists();
    (robot, commands)
}

#[test]
fn quick_reply_editor_saves_formatted_text_without_sending_to_a_chat() {
    use crangram_client::QuickReplyAction as Action;
    let (mut robot, commands) = quick_editor();
    assert!(robot.find_by_tag("quick-reply-text").click());
    assert!(robot.shell_mut().on_paste("**Open** today"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("quick-reply-save").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[
            Action::Load,
            Action::Save {
                name: "hours".into(),
                body: "**Open** today".into()
            }
        ]
    );
    assert!(!robot.find_by_tag("quick-reply-send").exists());
}

#[test]
fn filtering_shortcuts_preserves_server_ids_and_only_opens_a_review() {
    use crangram_client::{
        QuickReplyAction as Action, QuickReplyStatus, ReplyShortcut, ShortcutId,
    };
    let mut snap = settings_snapshot(ProfileMediaState::default());
    let state = &mut snap.self_extended_profile.quick_replies;
    state.status = QuickReplyStatus::Ready;
    state.entries = vec![
        ReplyShortcut {
            id: ShortcutId(24),
            name: "hours".into(),
            count: 2,
        },
        ReplyShortcut {
            id: ShortcutId(98),
            name: "greeting".into(),
            count: 1,
        },
    ]
    .into();
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::QuickReply(action) = cmd {
            sink.borrow_mut().push(action);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-quick-replies");
    robot.find_by_text("/hours · 2 messages").assert_exists();
    assert!(robot.find_by_tag("quick-reply-name").click());
    assert!(robot.shell_mut().on_paste("/GREETING"));
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("quick-reply-new").exists());
    assert!(!robot.find_by_tag("quick-reply-24").exists());
    assert!(robot.find_by_tag("quick-reply-98").click());
    robot.wait_for_motion();
    assert_eq!(
        commands.borrow().as_slice(),
        &[Action::Load, Action::Inspect(ShortcutId(98))]
    );
}
fn shortcut_review() -> (crangram_client::AppSnapshot, crangram_client::ReplyReview) {
    use crangram_client::{QuickReplyStatus, ReplyPart, ReplyReview, ReplyShortcut, ShortcutId};
    let mut snap = settings_snapshot(ProfileMediaState::default());
    let state = &mut snap.self_extended_profile.quick_replies;
    let review = ReplyReview {
        shortcut: ReplyShortcut {
            id: ShortcutId(5),
            name: "hours".into(),
            count: 1,
        },
        parts: vec![ReplyPart {
            id: 7,
            text: "Open daily".into(),
            media: None,
        }]
        .into(),
    };
    state.entries = vec![
        review.shortcut.clone(),
        ReplyShortcut {
            id: ShortcutId(4),
            name: "returns".into(),
            count: 1,
        },
    ]
    .into();
    state.status = QuickReplyStatus::Review(review.clone());
    (snap, review)
}

#[test]
fn owners_can_move_or_rename_a_shortcut_and_cancel_deletion() {
    use crangram_client::{QuickReplyAction as Action, ShortcutChange};
    for change in [
        ShortcutChange::MoveLater,
        ShortcutChange::Rename("hours_today".into()),
        ShortcutChange::Delete,
    ] {
        let (snap, review) = shortcut_review();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&commands);
        let mut robot = render(snap, move |cmd| {
            if let ClientCommand::QuickReply(Action::Manage { review, change }) = cmd {
                sink.borrow_mut().push((review, change));
            }
        });
        support::open_settings(&mut robot);
        robot.wait_for_motion();
        tap_setting(&mut robot, "settings-quick-replies");
        assert!(!robot.find_by_tag("quick-reply-up").exists());
        assert!(!robot.find_by_tag("quick-reply-send").exists());
        match &change {
            ShortcutChange::MoveEarlier | ShortcutChange::MoveLater => {
                assert!(robot.find_by_tag("quick-reply-down").click());
            }
            ShortcutChange::Rename(_) => {
                assert!(robot.find_by_tag("quick-reply-rename").click());
                robot.wait_for_motion();
                assert!(robot.find_by_tag("quick-reply-rename-field").click());
                assert!(robot.shell_mut().on_paste("_today"));
                robot.wait_for_motion();
                assert!(robot.find_by_tag("quick-reply-rename-save").click());
            }
            ShortcutChange::Delete => {
                assert!(robot.find_by_tag("quick-reply-delete").click());
                robot.wait_for_motion();
                assert!(robot.find_by_tag("quick-reply-manage-cancel").click());
                robot.wait_for_motion();
                assert!(commands.borrow().is_empty());
                assert!(robot.find_by_tag("quick-reply-delete").click());
                robot.wait_for_motion();
                robot
                    .find_by_text("Delete /hours and all its messages?")
                    .assert_exists();
                assert!(robot.find_by_tag("quick-reply-delete-confirm").click());
            }
        }
        robot.wait_for_motion();
        assert_eq!(commands.borrow().as_slice(), &[(review, change)]);
    }
}

type AutomaticChanges = Rc<RefCell<Vec<crangram_client::BusinessReplyChange>>>;

fn automatic_page(
    previous: Option<crangram_client::BusinessReply>,
) -> (support::Robot, AutomaticChanges) {
    let (mut snap, _) = shortcut_review();
    let profile = &mut snap.self_extended_profile;
    profile.loaded = true;
    profile.quick_replies.status = crangram_client::QuickReplyStatus::Ready;
    if let Some(rule) = previous {
        match rule.timing {
            crangram_client::ReplyTiming::Greeting { .. } => profile.greeting = Some(rule),
            crangram_client::ReplyTiming::Away { .. } => profile.away = Some(rule),
        }
    }
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::UpdateBusinessReply(change) = cmd {
            sink.borrow_mut().push(change);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, "settings-automatic-replies");
    assert!(commands.borrow().is_empty());
    (robot, commands)
}

// The glass of a segmented control rocks on for more than the two seconds that one wait allows.
fn pick_segment(robot: &mut support::Robot, label: &str) {
    assert!(robot.find_by_text(label).click(), "{label}");
    robot.advance_time(1_000_000_000);
    robot.wait_for_motion();
}

fn automatic_tap(robot: &mut support::Robot, tag: &str) {
    let area = robot.find_by_tag("automatic-list").bounds().expect("list");
    scroll_to(robot, tag, area.y + area.height);
    assert!(robot.find_by_tag(tag).click(), "{tag}");
    robot.wait_for_motion();
}

#[test]
fn automatic_greeting_uses_the_chosen_shortcut_interval_and_audience() {
    use crangram_client::{BusinessReplyChange as Change, ReplyTiming, ShortcutId};
    let (mut robot, commands) = automatic_page(None);
    automatic_tap(&mut robot, "automatic-shortcuts");
    assert!(robot.find_by_text("/returns").click());
    robot.wait_for_motion();
    pick_segment(&mut robot, "21");
    automatic_tap(&mut robot, "automatic-audience");
    automatic_tap(&mut robot, "automatic-contacts");
    assert!(commands.borrow().is_empty());
    automatic_tap(&mut robot, "automatic-save");
    let log = commands.borrow();
    let [
        Change::Save {
            previous: None,
            rule,
        },
    ] = log.as_slice()
    else {
        panic!("one greeting")
    };
    assert_eq!(rule.shortcut, ShortcutId(4));
    assert_eq!(rule.timing, ReplyTiming::Greeting { inactive_days: 21 });
    assert!(rule.audience.contacts && !rule.audience.exclude_selected);
}

#[test]
fn automatic_away_rule_needs_a_complete_period_and_supports_offline_only() {
    use crangram_client::{AwaySchedule, BusinessReplyChange as Change, ReplyTiming};
    let (mut robot, commands) = automatic_page(None);
    pick_segment(&mut robot, "Away");
    automatic_tap(&mut robot, "automatic-shortcuts");
    assert!(robot.find_by_text("/hours").click());
    robot.wait_for_motion();
    automatic_tap(&mut robot, "automatic-custom");
    assert!(robot.find_by_tag("automatic-start").exists());
    assert!(!robot.find_by_tag("automatic-save").exists());
    automatic_tap(&mut robot, "automatic-always");
    automatic_tap(&mut robot, "automatic-offline");
    automatic_tap(&mut robot, "automatic-audience");
    assert!(robot.find_by_text("All except").click());
    robot.wait_for_motion();
    automatic_tap(&mut robot, "automatic-save");
    let log = commands.borrow();
    let [
        Change::Save {
            previous: None,
            rule,
        },
    ] = log.as_slice()
    else {
        panic!("one away rule")
    };
    assert_eq!(
        rule.timing,
        ReplyTiming::Away {
            schedule: AwaySchedule::Always,
            offline_only: false
        }
    );
    assert!(rule.audience.exclude_selected);
}

#[test]
fn custom_away_dates_and_edits_survive_schedule_and_tab_changes() {
    use crangram_client::{
        AwaySchedule, BusinessAudience, BusinessReply, BusinessReplyChange, ReplyTiming, ShortcutId,
    };
    let start = i32::try_from(crangram_client::schedule_now()).expect("Telegram time") + 3600;
    let schedule = AwaySchedule::Custom {
        start,
        end: start + 3600,
    };
    let previous = BusinessReply {
        shortcut: ShortcutId(5),
        timing: ReplyTiming::Away {
            schedule,
            offline_only: true,
        },
        audience: BusinessAudience {
            contacts: true,
            ..Default::default()
        },
    };
    let (mut robot, commands) = automatic_page(Some(previous.clone()));
    pick_segment(&mut robot, "Away");
    automatic_tap(&mut robot, "automatic-offline");
    automatic_tap(&mut robot, "automatic-always");
    automatic_tap(&mut robot, "automatic-custom");
    assert!(robot.find_by_tag("automatic-save").exists());
    pick_segment(&mut robot, "Greeting");
    pick_segment(&mut robot, "Away");
    assert!(commands.borrow().is_empty());
    automatic_tap(&mut robot, "automatic-save");
    let log = commands.borrow();
    let [
        BusinessReplyChange::Save {
            previous: Some(before),
            rule,
        },
    ] = log.as_slice()
    else {
        panic!("one change to the away rule")
    };
    assert_eq!(before, &previous);
    assert_eq!(
        rule.timing,
        ReplyTiming::Away {
            schedule,
            offline_only: false
        }
    );
    assert_eq!(rule.audience, previous.audience);
    assert_eq!(rule.shortcut, previous.shortcut);
}

#[test]
fn automatic_disable_can_be_cancelled_and_requires_the_original_rule() {
    use crangram_client::{
        BusinessAudience, BusinessReply, BusinessReplyChange as Change, ReplyTiming, ShortcutId,
    };
    let rule = BusinessReply {
        shortcut: ShortcutId(5),
        timing: ReplyTiming::Greeting { inactive_days: 14 },
        audience: BusinessAudience {
            users: vec![82],
            exclude_selected: true,
            ..Default::default()
        },
    };
    let (mut robot, commands) = automatic_page(Some(rule.clone()));
    for tag in ["automatic-disable", "automatic-cancel", "automatic-disable"] {
        automatic_tap(&mut robot, tag);
    }
    assert!(commands.borrow().is_empty());
    automatic_tap(&mut robot, "automatic-confirm");
    assert_eq!(commands.borrow().as_slice(), [Change::Disable(rule)]);
}

#[test]
fn automatic_recipients_find_private_chats_and_never_replace_an_unavailable_exception() {
    use crangram_client::{
        BusinessAudience, BusinessReply, BusinessReplyChange as Change, ReplyTiming, ShortcutId,
    };
    let previous = BusinessReply {
        shortcut: ShortcutId(5),
        timing: ReplyTiming::Greeting { inactive_days: 14 },
        audience: BusinessAudience {
            users: vec![82],
            exclude_selected: true,
            ..Default::default()
        },
    };
    let (mut robot, commands) = automatic_page(Some(previous.clone()));
    automatic_tap(&mut robot, "automatic-audience");
    assert!(robot.find_by_text("Remove Unavailable chat").exists());
    automatic_tap(&mut robot, "automatic-search");
    assert!(robot.shell_mut().on_paste("CHAT"));
    robot.wait_for_motion();
    automatic_tap(&mut robot, "automatic-add");
    assert!(robot.find_by_text("Remove Chat").exists());
    automatic_tap(&mut robot, "automatic-save");
    let log = commands.borrow();
    let [
        Change::Save {
            previous: Some(before),
            rule,
        },
    ] = log.as_slice()
    else {
        panic!("one edit")
    };
    assert_eq!(before, &previous);
    assert!(rule.audience.exclude_selected);
    assert_eq!(rule.audience.users, [82, 1]);
}

fn address_page(
    previous: Option<crangram_client::BusinessAddress>,
) -> (support::Robot, Rc<RefCell<Vec<ClientCommand>>>) {
    let mut snap = business_settings();
    snap.self_extended_profile.loaded = true;
    snap.appearance_prefs.text_scale_percent = 130;
    snap.self_extended_profile.business_address = previous;
    business_editor(snap, "settings-business-address")
}

fn business_editor(
    snap: crangram_client::AppSnapshot,
    tag: &str,
) -> (support::Robot, Rc<RefCell<Vec<ClientCommand>>>) {
    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| {
        if matches!(
            cmd,
            ClientCommand::UpdateBusinessAddress { .. } | ClientCommand::UpdateBusinessHours { .. }
        ) {
            sink.borrow_mut().push(cmd);
        }
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    tap_setting(&mut robot, tag);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    (robot, commands)
}

fn address_click(robot: &mut support::Robot, tag: &str) {
    click_in_list(robot, "business-address-list", tag);
}

fn click_in_list(robot: &mut support::Robot, list: &str, tag: &str) {
    let area = robot.find_by_tag(list).bounds().expect("scrollable list");
    scroll_to(robot, tag, area.y + area.height);
    assert!(robot.find_by_tag(tag).click(), "{tag}");
    robot.wait_for_motion();
}

#[test]
fn business_location_requires_a_valid_pin_and_confirmation_before_publication() {
    let (mut robot, commands) = address_page(None);
    for (tag, input) in [
        ("business-address-text", "Main Square"),
        ("business-address-lat", "45.12"),
    ] {
        address_click(&mut robot, tag);
        assert!(robot.shell_mut().on_paste(input));
        robot.wait_for_motion();
    }
    address_click(&mut robot, "business-address-review");
    assert!(!robot.find_by_tag("business-address-confirm").exists());
    address_click(&mut robot, "business-address-lon");
    assert!(robot.shell_mut().on_paste("-21.7"));
    robot.wait_for_motion();
    address_click(&mut robot, "business-address-review");
    robot.find_by_text("Main Square").assert_exists();
    address_click(&mut robot, "business-address-cancel");
    address_click(&mut robot, "business-address-review");
    assert!(commands.borrow().is_empty());
    address_click(&mut robot, "business-address-confirm");
    let sent = commands.borrow();
    let [
        ClientCommand::UpdateBusinessAddress {
            previous: None,
            address: Some(place),
        },
    ] = sent.as_slice()
    else {
        panic!("expected a single confirmed location")
    };
    assert_eq!(place.address(), "Main Square");
    assert_eq!(place.pin().expect("pin").degrees(), (45.12, -21.7));
}

#[test]
fn business_address_removal_can_be_cancelled_and_requires_the_original_value() {
    let place = crangram_client::BusinessAddress::new("Bookshop", None).expect("text address");
    let (mut robot, commands) = address_page(Some(place.clone()));
    address_click(&mut robot, "business-address-remove");
    address_click(&mut robot, "business-address-cancel");
    assert!(commands.borrow().is_empty());
    address_click(&mut robot, "business-address-remove");
    address_click(&mut robot, "business-address-confirm");
    assert!(
        matches!(commands.borrow().as_slice(),[ClientCommand::UpdateBusinessAddress{previous:Some(old),address:None}] if old==&place)
    );
}

fn hours_page(
    previous: Option<crangram_client::BusinessSchedule>,
) -> (support::Robot, Rc<RefCell<Vec<ClientCommand>>>) {
    let mut snap = business_settings();
    snap.appearance_prefs.text_scale_percent = 130;
    let state = &mut snap.self_extended_profile;
    state.loaded = true;
    state.business_timezones = crangram_client::BusinessTimezones::Ready(
        vec!["Asia/Tokyo".into(), "Europe/Belgrade".into()].into(),
    );
    state.business_hours_set = previous.is_some();
    state.business_schedule = previous;
    business_editor(snap, "settings-business-hours")
}

#[test]
fn business_hours_show_local_breaks_and_send_only_after_confirmation() {
    let (mut robot, commands) = hours_page(None);
    let click =
        |robot: &mut support::Robot, tag: &str| click_in_list(robot, "business-hours-list", tag);
    click(&mut robot, "business-hours-zone");
    assert!(robot.find_by_tag("hours-search").click());
    assert!(robot.shell_mut().on_paste("belg"));
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Asia/Tokyo").exists());
    assert!(robot.find_by_tag("hours-zone-choice").click());
    robot.wait_for_motion();
    click(&mut robot, "hours-mon");
    assert!(robot.shell_mut().on_paste("9:00-12:00,13:00-18:00"));
    robot.wait_for_motion();
    click(&mut robot, "business-hours-review");
    assert!(
        robot
            .find_by_text("Publish these hours in Europe/Belgrade?")
            .exists()
    );
    click(&mut robot, "business-hours-cancel");
    assert!(commands.borrow().is_empty());
    click(&mut robot, "business-hours-review");
    click(&mut robot, "business-hours-confirm");
    let log = commands.borrow();
    let [
        ClientCommand::UpdateBusinessHours {
            previous: None,
            hours: Some(week),
        },
    ] = log.as_slice()
    else {
        panic!("one publish")
    };
    assert_eq!(week.timezone(), "Europe/Belgrade");
    assert_eq!(week.daily_ranges()[0], "09:00-12:00, 13:00-18:00");
}

#[test]
fn business_hours_removal_needs_its_own_review() {
    let previous = crangram_client::BusinessSchedule::parse("Asia/Tokyo", ["00:00-24:00"; 7])
        .expect("public schedule");
    let (mut robot, commands) = hours_page(Some(previous.clone()));
    for tag in [
        "business-hours-remove",
        "business-hours-cancel",
        "business-hours-remove",
        "business-hours-confirm",
    ] {
        assert!(commands.borrow().is_empty());
        click_in_list(&mut robot, "business-hours-list", tag);
    }
    assert!(
        matches!(commands.borrow().as_slice(),[ClientCommand::UpdateBusinessHours{previous:Some(old),hours:None}] if old==&previous)
    );
}

#[test]
fn business_hours_do_not_treat_an_empty_or_invalid_day_as_a_removal() {
    let previous = crangram_client::BusinessSchedule::parse(
        "Asia/Tokyo",
        ["", "09:00-12:00", "", "", "", "", ""],
    )
    .expect("weekly hours");
    let (mut robot, commands) = hours_page(Some(previous));
    click_in_list(&mut robot, "business-hours-list", "hours-mon");
    assert!(robot.shell_mut().on_paste("24:45-00:10"));
    robot.wait_for_motion();
    click_in_list(&mut robot, "business-hours-list", "business-hours-review");
    assert!(
        robot
            .find_by_text("Enter a valid time in 24-hour format.")
            .exists()
    );
    assert!(!robot.find_by_tag("business-hours-confirm").exists());
    assert!(commands.borrow().is_empty());
}

#[test]
fn business_bot_settings_show_granted_access_and_send_only_a_confirmed_revocation() {
    use crangram_client::{BusinessBot, BusinessBots, BusinessBotsStatus};
    let mut snap = business_settings();
    snap.self_extended_profile.business_bots = BusinessBots {
        candidate: None,
        status: BusinessBotsStatus::Ready,
        revision: 95,
        entries: vec![BusinessBot {
            id: 513,
            name: "Bookings (@booking_bot)".into(),
            audience: "All private chats except contacts".into(),
            permissions: vec!["Mark messages as read", "Transfer or spend your Stars"],
            grant: crangram_client::BusinessBotGrant {
                revision: 95,
                bot: 513,
                audience: crangram_client::BusinessAudience {
                    contacts: true,
                    exclude_selected: true,
                    ..Default::default()
                },
                permissions: [
                    crangram_client::BusinessBotPermission::ReadMessages,
                    crangram_client::BusinessBotPermission::TransferStars,
                ]
                .into(),
            },
            exceptions: Vec::new(),
            can_disconnect: true,
        }]
        .into(),
    };
    let changes = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&changes);
    let loads = Rc::new(RefCell::new(0));
    let read = Rc::clone(&loads);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::LoadBusinessBots => *read.borrow_mut() += 1,
        ClientCommand::DisconnectBusinessBot { bot, revision } => {
            sink.borrow_mut().push((bot, revision));
        }
        _ => {}
    });
    let click = |robot: &mut support::Robot, tag: &str| {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    support::open_settings(&mut robot);
    assert_eq!(*loads.borrow(), 0);
    tap_setting(&mut robot, "settings-business-bots");
    assert_eq!(*loads.borrow(), 1);
    robot.set_viewport(320, 700);
    robot.wait_for_motion();
    for line in [
        "Bookings (@booking_bot)",
        "All private chats except contacts",
        "Mark messages as read",
        "Transfer or spend your Stars",
    ] {
        robot.find_by_text(line).assert_exists();
    }
    assert!(!robot.find_by_text("Delete incoming messages").exists());
    click(&mut robot, "business-bot-disconnect-513");
    click(&mut robot, "business-bot-cancel");
    assert!(changes.borrow().is_empty());
    click(&mut robot, "business-bot-disconnect-513");
    click(&mut robot, "business-bot-confirm");
    assert_eq!(*changes.borrow(), [(513, 95)]);
    assert!(!robot.find_by_tag("business-bot-confirm").exists());
    click(&mut robot, "business-bots-back");
    robot.find_by_tag("settings-business-bots").assert_exists();
}

#[test]
fn an_unknown_business_bot_result_allows_a_refresh_only() {
    let mut snap = business_settings();
    snap.self_extended_profile.business_bots.status =
        crangram_client::BusinessBotsStatus::RefreshRequired;
    let loads = Rc::new(RefCell::new(0));
    let sink = Rc::clone(&loads);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::LoadBusinessBots => *sink.borrow_mut() += 1,
        ClientCommand::DisconnectBusinessBot { .. } => panic!("no automatic retry"),
        _ => {}
    });
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-bots");
    assert!(robot.find_by_tag("business-bots-refresh").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("business-bot-confirm").exists());
    assert_eq!(*loads.borrow(), 2);
}

#[test]
fn a_business_username_search_never_submits_a_grant() {
    use crangram_client::BusinessBotsStatus;
    let mut snap = business_settings();
    let page = &mut snap.self_extended_profile.business_bots;
    page.status = BusinessBotsStatus::Ready;
    page.revision = 23;
    let requested = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requested);
    let mut robot = render(snap, move |cmd| match cmd {
        ClientCommand::FindBusinessBot { username, revision } => {
            sink.borrow_mut().push((username, revision));
        }
        ClientCommand::ConnectBusinessBot(_) => panic!("no grant on lookup"),
        _ => {}
    });
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-bots");
    assert!(robot.find_by_tag("business-bot-username").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("@booking_bot"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("business-bot-find").click());
    robot.wait_for_motion();
    assert_eq!(*requested.borrow(), [("@booking_bot".to_owned(), 23)]);
    assert!(!robot.find_by_tag("bot-grant-connect").exists());
}

#[test]
fn the_bot_grant_starts_empty_and_requires_review_of_the_chats_and_rights() {
    use crangram_client::{BusinessBotCandidate, BusinessBotPermission, BusinessBotsStatus};
    let mut snap = business_settings();
    let page = &mut snap.self_extended_profile.business_bots;
    page.status = BusinessBotsStatus::Ready;
    page.revision = 32;
    page.candidate = Some(BusinessBotCandidate {
        id: 513,
        name: "Bookings (@booking_bot)".into(),
    });
    let grants = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&grants);
    let snapshots = coroflow::MutableStateFlow::new(snap.clone());
    let commands = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ConnectBusinessBot(grant) = cmd {
            sink.borrow_mut().push(grant);
        }
    })
    .with_snapshots(snapshots.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    let tap = |robot: &mut support::Robot, tag: &str| {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-bots");
    robot.set_viewport(360, 800);
    robot.wait_for_motion();
    robot
        .find_by_text("Additional permissions · 0")
        .assert_exists();
    let _ = robot.find_by_tag("bot-grant-review").click();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("bot-grant-connect").exists());
    for tag in [
        "automatic-audience",
        "automatic-contacts",
        "automatic-audience",
        "bot-grant-permissions",
        "bot-grant-Reply",
        "bot-grant-permissions",
        "bot-grant-review",
    ] {
        tap(&mut robot, tag);
    }
    robot
        .find_by_text("Grant access to Bookings (@booking_bot)?")
        .assert_exists();
    robot
        .find_by_text("The bot will receive messages in chats with contacts.")
        .assert_exists();
    robot
        .find_by_text(BusinessBotPermission::Reply.label())
        .assert_exists();
    assert!(
        !robot
            .find_by_text(BusinessBotPermission::TransferStars.label())
            .exists()
    );
    tap(&mut robot, "bot-grant-cancel");
    assert!(grants.borrow().is_empty());
    tap(&mut robot, "bot-grant-review");
    tap(&mut robot, "bot-grant-connect");
    tap(&mut robot, "bot-grant-review");
    robot.find_by_tag("bot-grant-connect").assert_exists();
    // Replacing the candidate while a review is open must clear the draft and approval.
    let next = &mut snap.self_extended_profile.business_bots;
    next.revision = 33;
    next.candidate = Some(BusinessBotCandidate {
        id: 514,
        name: "Calendar (@calendar_bot)".into(),
    });
    snapshots.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("bot-grant-connect").exists());
    robot
        .find_by_text("Connect Calendar (@calendar_bot)")
        .assert_exists();
    robot
        .find_by_text("Additional permissions · 0")
        .assert_exists();
    robot.find_by_text("Choose recipients").assert_exists();
    let changes = grants.borrow();
    assert_eq!(changes.len(), 1);
    let grant = &changes[0];
    assert_eq!((grant.bot, grant.revision), (513, 32));
    assert!(grant.audience.contacts && !grant.audience.exclude_selected);
    assert_eq!(grant.audience.filter_count(), 1);
    assert_eq!(grant.permissions, [BusinessBotPermission::Reply].into());
}

#[test]
fn business_access_edits_start_from_the_current_grant_and_require_review() {
    use crangram_client::{
        BusinessAudience, BusinessBot, BusinessBotGrant, BusinessBotPermission as Right,
        BusinessBots, BusinessBotsStatus,
    };
    let grant = BusinessBotGrant {
        revision: 5,
        bot: 513,
        audience: BusinessAudience {
            new_chats: true,
            ..Default::default()
        },
        permissions: [Right::Reply].into(),
    };
    let mut snap = business_settings();
    snap.self_extended_profile.business_bots = BusinessBots {
        status: BusinessBotsStatus::Ready,
        revision: grant.revision,
        entries: vec![BusinessBot {
            id: grant.bot,
            name: "Bookings".into(),
            audience: "new chats except Bob".into(),
            permissions: vec![Right::Reply.label()],
            can_disconnect: true,
            grant: grant.clone(),
            exceptions: vec![(304, "Bob".into())],
        }]
        .into(),
        candidate: None,
    };
    let snapshots = coroflow::MutableStateFlow::new(snap.clone());
    let writes = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&writes);
    let commands = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::UpdateBusinessBot(change) => sink.borrow_mut().push(change),
        ClientCommand::ConnectBusinessBot(_) | ClientCommand::DisconnectBusinessBot { .. } => {
            panic!("edits must keep the connection")
        }
        _ => {}
    })
    .with_snapshots(snapshots.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), commands, None);
    let tap = |robot: &mut support::Robot, tag: &str| {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    };
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-bots");
    robot.set_viewport(360, 800);
    robot.wait_for_motion();
    tap(&mut robot, "business-bot-edit-513");
    robot
        .find_by_text("The bot cannot access Bob.")
        .assert_exists();
    robot
        .find_by_text("Additional permissions · 1")
        .assert_exists();
    let _ = robot.find_by_tag("bot-grant-review").click();
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("bot-grant-dialog").exists());
    for tag in [
        "automatic-audience",
        "automatic-contacts",
        "automatic-audience",
        "bot-grant-permissions",
        "bot-grant-Reply",
        "bot-grant-permissions",
        "bot-grant-review",
    ] {
        tap(&mut robot, tag);
    }
    robot
        .find_by_text("Update access for Bookings?")
        .assert_exists();
    robot
        .find_by_text("No additional permissions")
        .assert_exists();
    tap(&mut robot, "bot-grant-cancel");
    assert!(writes.borrow().is_empty());
    tap(&mut robot, "bot-grant-review");
    tap(&mut robot, "bot-grant-connect");
    let mut expected = grant;
    expected.permissions.clear();
    expected.audience.contacts = true;
    assert_eq!(writes.borrow().as_slice(), &[expected]);
    tap(&mut robot, "bot-grant-review");
    robot.find_by_tag("bot-grant-dialog").assert_exists();
    snap.self_extended_profile.business_bots.revision += 1;
    snapshots.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("bot-grant-dialog").exists());
    assert_eq!(writes.borrow().len(), 1);
}

#[test]
fn my_stars_reviews_the_price_before_resuming_and_keeps_rejoining_separate() {
    use coroflow::MutableStateFlow;
    use crangram_client::{
        StarAmount, StarSubscription, SubscriptionAction as Action, SubscriptionIntent as Intent,
        SubscriptionPhase, SubscriptionReview, SubscriptionStatus,
    };
    let mut snap = settings_snapshot(ProfileMediaState::default());
    let list = &mut snap.self_extended_profile.stars_subscriptions;
    list.entries = std::sync::Arc::new(vec![StarSubscription {
        revision: 42,
        id: "library".into(),
        source: "Library".into(),
        title: Some("Book club".into()),
        amount: StarAmount::from_parts(75, 0).expect("fee"),
        period: std::time::Duration::from_secs(604_800),
        until_date: i32::MAX,
        status: SubscriptionStatus::Canceled,
        can_rejoin: true,
    }]);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let updates = MutableStateFlow::new(snap.clone());
    let actions = crangram_ui::PreviewCommands::new(move |cmd| {
        if let ClientCommand::ManageSubscription(intent) = cmd {
            sink.borrow_mut().push(intent);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), actions, None);
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-stars-balance");
    assert!(robot.find_by_tag("settings-stars-subscriptions").click());
    robot.wait_for_motion();
    robot.find_by_tag("rejoin-channel").assert_exists();
    assert!(!robot.find_by_tag("stop-renewal").exists());
    assert!(robot.find_by_tag("resume-renewal").click());
    robot.wait_for_motion();
    let request = Intent::Review {
        id: "library".into(),
        revision: 42,
        action: Action::Resume,
    };
    assert_eq!(sent.borrow().as_slice(), std::slice::from_ref(&request));
    let review = SubscriptionReview {
        id: "library".into(),
        revision: 42,
        key: 9,
        action: Action::Resume,
        phase: SubscriptionPhase::Review,
    };
    snap.self_extended_profile.subscription_review = Some(review.clone());
    updates.set(snap.clone());
    robot.wait_for_motion();
    robot
        .find_by_text("Resume automatic payments of 75 Stars every 7 days?")
        .assert_exists();
    assert!(robot.find_by_tag("subscription-change-cancel").click());
    robot.wait_for_motion();
    assert_eq!(sent.borrow().last(), Some(&Intent::Cancel(9)));
    snap.self_extended_profile.subscription_review = Some(SubscriptionReview {
        key: 10,
        action: Action::Rejoin,
        ..review
    });
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("subscription-change-confirm").click());
    robot.wait_for_motion();
    assert_eq!(sent.borrow().last(), Some(&Intent::Confirm(10)));
    snap.self_extended_profile
        .subscription_review
        .as_mut()
        .expect("review")
        .phase = SubscriptionPhase::Sending;
    updates.set(snap);
    robot.wait_for_motion();
    robot
        .find_by_tag("subscription-change-pending")
        .assert_exists();
    assert!(!robot.find_by_tag("subscription-change-confirm").exists());
}
