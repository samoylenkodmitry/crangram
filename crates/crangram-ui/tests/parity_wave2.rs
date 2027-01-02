//! End-to-end headless UI tests for Parity Wave 2:
//! - App icon switcher via `cranpose_services::app_icon` (`L1040`)
//! - Mini App home-screen shortcut via `cranpose_services::home_shortcut` (`L913`) & multi-session dock (`L911`)
//! - Remote playback output route controls via `cranpose_services::media_route` (`L645`)
//! - Clickable link inside a poll option without casting a vote (`L460`)
//! - Live location arrival / proximity alerts (`L746`)
//! - Move a pending forward to another recipient keeping comment & options (`L377`)
//! - Unsupported message update prompt & official releases link (`L323`)
//! - Contact profile photo suggestion confirmation & recipient accept (`L703`)
//! - Self-assigned custom group tag (`L797`) & group ownership transfer confirmation (`L798`)
//! - Reaction alerts by sender (`L966`) & visible poll-vote creator alerts (`L462`)

#![cfg(feature = "preview")]

#[cfg(feature = "video")]
#[path = "support/ready_player.rs"]
mod ready_player;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
};

use crangram_client::{
    AccountProfile, ActiveMiniAppSession, AdminMemberEntry, AdminPermissions, ChatId, ChatInfoView,
    ClientCommand, ContactPhotoAction, ExtendedProfileView, ForwardOptions, GroupModerationState,
    LiveLocationAction, LocationShareMode, MemberRestrictions, MessageAttachment,
    MiniAppCloseGuard, MiniAppsState, NotifySettingsState, OwnershipTransferDeparture,
    PollOptionView, ReactionAlertAudience, ReactionsNotifyConfig, SharedMediaTab, TextSpan,
    TextStyleKind,
};
use cranpose_services::{
    AppIconBackend, AppIconError, AppIconOutcome, HomeShortcutBackend, HomeShortcutError,
    HomeShortcutOutcome, HomeShortcutRequest, MediaRoute, MediaRouteBackend, MediaRouteError,
    MediaRouteKind, MediaRouteState, UriHandler, UriHandlerError, clear_platform_app_icon,
    clear_platform_home_shortcut, clear_platform_media_route, clear_platform_uri_handler,
    publish_app_icon_state, publish_media_route_state, set_platform_app_icon,
    set_platform_home_shortcut, set_platform_media_route, set_platform_uri_handler, unix_time_secs,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render};

fn global_service_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

struct ServiceResetGuard;

impl Drop for ServiceResetGuard {
    fn drop(&mut self) {
        clear_platform_app_icon();
        clear_platform_home_shortcut();
        clear_platform_media_route();
        clear_platform_uri_handler();
    }
}

struct RecordingUriHandler(Rc<RefCell<Vec<String>>>);

impl UriHandler for RecordingUriHandler {
    fn open_uri(&self, uri: &str) -> Result<(), UriHandlerError> {
        self.0.borrow_mut().push(uri.to_owned());
        Ok(())
    }
}

struct MockAppIconBackend {
    active: Mutex<Option<String>>,
    available: Vec<String>,
    outcome: Mutex<AppIconOutcome>,
    requests: Mutex<Vec<Option<String>>>,
}

impl AppIconBackend for MockAppIconBackend {
    fn active_icon(&self) -> Option<String> {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn available_icons(&self) -> Vec<String> {
        self.available.clone()
    }

    fn set_icon(&self, icon: Option<&str>) -> Result<AppIconOutcome, AppIconError> {
        let next = icon.map(str::to_owned);
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(next.clone());
        let outcome = *self
            .outcome
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if outcome == AppIconOutcome::Applied {
            *self
                .active
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = next;
        }
        Ok(outcome)
    }
}

struct MockHomeShortcutBackend {
    requests: Mutex<Vec<HomeShortcutRequest>>,
    outcome: Mutex<HomeShortcutOutcome>,
}

impl HomeShortcutBackend for MockHomeShortcutBackend {
    fn pin_shortcut(
        &self,
        request: &HomeShortcutRequest,
    ) -> Result<HomeShortcutOutcome, HomeShortcutError> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(request.clone());
        Ok(*self
            .outcome
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

struct MockMediaRouteBackend {
    state: Mutex<MediaRouteState>,
    picker_calls: Mutex<usize>,
    selected_ids: Mutex<Vec<String>>,
}

impl MediaRouteBackend for MockMediaRouteBackend {
    fn supports_route_picker(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .picker_supported
    }

    fn current_state(&self) -> MediaRouteState {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn show_route_picker(&self) -> Result<(), MediaRouteError> {
        *self
            .picker_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Ok(())
    }

    fn select_route(&self, route_id: &str) -> Result<(), MediaRouteError> {
        self.selected_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(route_id.to_owned());
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut new_active = None;
        for route in &mut guard.routes {
            route.active = route.id == route_id;
            if route.active {
                new_active = Some(route.clone());
            }
        }
        guard.active = new_active;
        let snapshot = guard.clone();
        drop(guard);
        publish_media_route_state(snapshot);
        Ok(())
    }
}

fn open_appearance_prefs(robot: &mut support::Robot) -> f32 {
    robot.set_viewport(440, 820);
    robot.wait_for_motion();
    support::open_settings(robot);
    robot.wait_for_motion();
    scroll_to(robot, "settings-appearance-prefs", 600.0);
    assert!(robot.find_by_tag("settings-appearance-prefs").click());
    robot.wait_for_motion();
    let dialog = robot
        .find_by_tag("appearance-prefs-dialog")
        .bounds()
        .expect("dialog bounds");
    dialog.y + dialog.height - 16.0
}

#[test]
fn app_icon_switcher_handles_immediate_pending_reset_and_unsupported() {
    let _lock = global_service_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = ServiceResetGuard;

    // 1. Unsupported when no backend is installed.
    clear_platform_app_icon();
    {
        let mut snap = conversation();
        snap.active_chat = None;
        let mut robot = render(snap, |_| {});
        let limit = open_appearance_prefs(&mut robot);
        scroll_to(&mut robot, "app-icon-unsupported-note", limit);
        robot
            .find_by_tag("app-icon-unsupported-note")
            .assert_exists();
    }

    // 2. Immediate switch, pending OS confirmation + reactive publication, and reset.
    let backend = Arc::new(MockAppIconBackend {
        active: Mutex::new(None),
        available: vec!["AppIconDark".into(), "AppIconArctic".into()],
        outcome: Mutex::new(AppIconOutcome::Applied),
        requests: Mutex::new(Vec::new()),
    });
    set_platform_app_icon(Arc::clone(&backend) as _);

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, |_| {});
    let limit = open_appearance_prefs(&mut robot);
    scroll_to(&mut robot, "app-icon-option-appicondark", limit);
    robot.find_by_text("Active: Default").assert_exists();

    assert!(robot.find_by_tag("app-icon-option-appicondark").click());
    robot.wait_for_motion();
    robot.find_by_text("Active: Dark").assert_exists();
    robot
        .find_by_text("App icon switched to Dark.")
        .assert_exists();

    *backend
        .outcome
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = AppIconOutcome::PendingConfirmation;
    assert!(robot.find_by_tag("app-icon-option-appiconarctic").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Confirm the app icon change in the system prompt.")
        .assert_exists();

    // OS finishes confirmation and publishes the new active icon.
    publish_app_icon_state(Some("AppIconArctic".into()));
    robot.wait_for_motion();
    robot.find_by_text("Active: Arctic").assert_exists();

    *backend
        .outcome
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = AppIconOutcome::Applied;
    assert!(robot.find_by_tag("app-icon-option-default").click());
    robot.wait_for_motion();
    robot.find_by_text("Active: Default").assert_exists();
    assert_eq!(
        *backend
            .requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![
            Some("AppIconDark".to_owned()),
            Some("AppIconArctic".to_owned()),
            None,
        ]
    );
}

#[test]
fn mini_app_home_shortcut_and_multi_session_dock_flows() {
    let _lock = global_service_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = ServiceResetGuard;

    let shortcut_backend = Arc::new(MockHomeShortcutBackend {
        requests: Mutex::new(Vec::new()),
        outcome: Mutex::new(HomeShortcutOutcome::PendingConfirmation),
    });
    set_platform_home_shortcut(Arc::clone(&shortcut_backend) as _);

    let session_a = ActiveMiniAppSession {
        chat: CHAT,
        bot_id: 77_001,
        bot_name: "WeatherBot".into(),
        title: "Weather Mini App".into(),
        query_id: Some(11),
        url: "https://weather.example.org/app".into(),
        fullsize: false,
        fullscreen: false,
        same_origin: true,
        close_guard: MiniAppCloseGuard::RequireConfirm,
        close_confirmation_pending: false,
    };
    let session_b = ActiveMiniAppSession {
        chat: CHAT,
        bot_id: 77_002,
        bot_name: "NotesBot".into(),
        title: "Quick Notes".into(),
        query_id: Some(22),
        url: "https://notes.example.org/pad".into(),
        fullsize: false,
        fullscreen: false,
        same_origin: true,
        close_guard: MiniAppCloseGuard::AllowImmediate,
        close_confirmation_pending: false,
    };

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut snap = conversation();
    snap.mini_apps = MiniAppsState {
        active_session: Some(session_a.clone()),
        minimized_sessions: vec![session_b.clone()],
        ..MiniAppsState::default()
    };

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(460, 840);
    robot.wait_for_motion();

    // Pin to home screen verifies identity and platform outcome.
    robot
        .find_by_text("WeatherBot · weather.example.org")
        .assert_exists();
    assert!(robot.find_by_tag("mini-app-home-shortcut-btn").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("mini-app-shortcut-feedback")
        .assert_exists();
    let pinned = shortcut_backend
        .requests
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(pinned.len(), 1);
    assert_eq!(pinned[0].label, "Weather Mini App");
    assert_eq!(pinned[0].uri, "https://weather.example.org/app");

    // In-dialog switcher strip exposes minimized Mini App & minimize dispatches command.
    robot.find_by_tag("mini-app-switcher-strip").assert_exists();
    assert!(robot.find_by_tag("mini-app-minimize-btn").click());
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::MinimizeMiniApp))
    );
    drop(robot);

    // Floating minimized tray lets user reopen or dismiss sessions independently.
    let tray_cmds = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let tray_sink = Rc::clone(&tray_cmds);
    let mut tray_snap = conversation();
    tray_snap.mini_apps = MiniAppsState {
        active_session: None,
        minimized_sessions: vec![session_a, session_b],
        ..MiniAppsState::default()
    };
    let mut tray_robot = render(tray_snap, move |cmd| tray_sink.borrow_mut().push(cmd));
    tray_robot.set_viewport(460, 840);
    tray_robot.wait_for_motion();
    tray_robot
        .find_by_tag("mini-app-minimized-tray")
        .assert_exists();
    assert!(tray_robot.find_by_tag("mini-app-minimized-chip-0").click());
    tray_robot.wait_for_motion();
    assert!(
        tray_robot
            .find_by_tag("mini-app-minimized-dismiss-1")
            .click()
    );
    tray_robot.wait_for_motion();
    assert!(
        tray_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::RestoreMiniApp { index: 0 }))
    );
    assert!(
        tray_cmds
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::DismissMinimizedMiniApp { index: 1 }))
    );
}

#[test]
fn media_route_controls_display_routes_handoff_and_system_picker() {
    let _lock = global_service_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = ServiceResetGuard;
    #[cfg(feature = "video")]
    ready_player::install();

    let speaker = MediaRoute {
        id: "local".into(),
        name: "MacBook Speakers".into(),
        kind: MediaRouteKind::LocalSpeaker,
        active: true,
        supports_video: false,
    };
    let appletv = MediaRoute {
        id: "appletv".into(),
        name: "Living Room Apple TV".into(),
        kind: MediaRouteKind::AirPlay,
        active: false,
        supports_video: true,
    };
    let backend = Arc::new(MockMediaRouteBackend {
        state: Mutex::new(MediaRouteState {
            active: Some(speaker.clone()),
            routes: vec![speaker, appletv],
            picker_supported: true,
        }),
        picker_calls: Mutex::new(0),
        selected_ids: Mutex::new(Vec::new()),
    });
    set_platform_media_route(Arc::clone(&backend) as _);

    let mut snap = conversation();
    let mut audio_msg = snap.active_messages[0].clone();
    audio_msg.id = 601;
    audio_msg.text.clear();
    audio_msg.attachment = Some(MessageAttachment::Audio {
        title: "Midnight Run".into(),
        performer: Some("Synthwave".into()),
        mime_type: "audio/mpeg".into(),
        duration_secs: 180,
        size_bytes: 1024,
        downloaded: true,
        downloading: false,
    });
    snap.active_messages = vec![audio_msg];

    let mut robot = render(snap, |_| {});
    robot.set_viewport(480, 800);
    robot.wait_for_motion();

    // Start global audio bar and open media route sheet from it.
    assert!(robot.find_by_text("Midnight Run").click());
    robot.wait_for_motion();
    robot.find_by_tag("audio-bar-route-btn").assert_exists();
    assert!(robot.find_by_tag("audio-bar-route-btn").click());
    robot.wait_for_motion();

    robot.find_by_tag("media-route-sheet").assert_exists();
    robot
        .find_by_text("Active: MacBook Speakers (Device Speaker)")
        .assert_exists();
    assert!(robot.find_by_tag("media-route-item-1").click());
    robot.wait_for_motion();
    robot
        .find_by_text("Active: Living Room Apple TV (AirPlay)")
        .assert_exists();

    assert!(robot.find_by_tag("media-route-system-picker-btn").click());
    robot.wait_for_motion();
    assert_eq!(
        *backend
            .selected_ids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec!["appletv".to_owned()]
    );
    assert_eq!(
        *backend
            .picker_calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        1
    );
}

#[test]
fn poll_option_link_activates_without_casting_vote() {
    let _lock = global_service_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = ServiceResetGuard;

    let opened_urls = Rc::new(RefCell::new(Vec::<String>::new()));
    set_platform_uri_handler(Rc::new(RecordingUriHandler(Rc::clone(&opened_urls))));

    let votes = Rc::new(RefCell::new(Vec::<Vec<Vec<u8>>>::new()));
    let vote_sink = Rc::clone(&votes);
    let mut snap = conversation();
    let mut poll_msg = snap.active_messages[0].clone();
    poll_msg.id = 701;
    poll_msg.text.clear();
    let opt_text = "https://example.com/spec".to_owned();
    poll_msg.attachment = Some(MessageAttachment::Poll {
        poll_id: 99,
        poll_hash: 0,
        question: "Which proposal?".into(),
        question_entities: Vec::new(),
        attached_media: None,
        closed: false,
        quiz: false,
        public_voters: true,
        multiple_choice: false,
        open_answers: false,
        revoting_disabled: false,
        hide_results_until_close: false,
        creator: true,
        total_voters: 0,
        options: vec![
            PollOptionView {
                text: opt_text.clone(),
                entities: vec![TextSpan {
                    start: 0,
                    end: opt_text.len(),
                    kind: TextStyleKind::Link("https://example.com/spec".into()),
                }],
                option: b"A".to_vec(),
                voters: Some(0),
                chosen: false,
                correct: false,
                media: None,
            },
            PollOptionView {
                text: "Keep existing design".into(),
                entities: Vec::new(),
                option: b"B".to_vec(),
                voters: Some(0),
                chosen: false,
                correct: false,
                media: None,
            },
        ],
        solution: None,
        solution_entities: Vec::new(),
        solution_media: None,
    });
    snap.active_messages = vec![poll_msg];

    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::VotePoll { options, .. } = cmd {
            vote_sink.borrow_mut().push(options);
        }
    });
    robot.set_viewport(420, 760);
    robot.wait_for_motion();

    // Tapping the link inside option 0 opens the URL without casting a vote.
    assert!(robot.find_by_tag("poll-opt-text-0").click());
    robot.wait_for_motion();
    assert_eq!(
        *opened_urls.borrow(),
        vec!["https://example.com/spec".to_owned()]
    );
    assert!(
        votes.borrow().is_empty(),
        "following a link inside a poll option must not cast a vote"
    );

    // Tapping a normal option still casts a vote.
    assert!(robot.find_by_tag("poll-opt-1").click());
    robot.wait_for_motion();
    assert_eq!(*votes.borrow(), vec![vec![b"B".to_vec()]]);
}

#[test]
fn live_location_proximity_alert_badge_cancel_and_expiry() {
    let now = unix_time_secs() as i32;
    let mut snap = conversation();

    snap.accounts.active_account = Some(crangram_client::AccountKey::new(
        crangram_mtproto::Environment::Production,
        7,
    ));
    let mut active_live = snap.active_messages[0].clone();
    active_live.id = 801;
    active_live.date = now - 60;
    active_live.outgoing = true;
    active_live.text.clear();
    active_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 44.8125,
        lon: 20.4612,
        period_secs: 3_600,
        proximity_radius: Some(500),
    });

    let mut expired_live = snap.active_messages[0].clone();
    expired_live.id = 802;
    expired_live.date = now - 7_200;
    expired_live.outgoing = true;
    expired_live.text.clear();
    expired_live.attachment = Some(MessageAttachment::GeoLive {
        lat: 44.8125,
        lon: 20.4612,
        period_secs: 3_600,
        proximity_radius: Some(1_000),
    });

    snap.active_messages = vec![expired_live, active_live];

    let updates = Rc::new(RefCell::new(Vec::<LiveLocationAction>::new()));
    let update_sink = Rc::clone(&updates);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::UpdateLiveLocation { action, .. } = cmd {
            update_sink.borrow_mut().push(action);
        }
    });
    robot.set_viewport(420, 760);
    robot.wait_for_motion();

    // Active share displays arrival alert radius and cancel action.
    robot
        .find_by_text("Arrival alert: within 500 m")
        .assert_exists();
    // Expired share hides the proximity alert badge and cancel action.
    assert!(!robot.find_by_tag("geo-live-proximity-badge-802").exists());
    assert!(!robot.find_by_tag("geo-live-proximity-clear-802").exists());

    assert!(robot.find_by_tag("geo-live-proximity-clear-801").click());
    robot.wait_for_motion();
    assert_eq!(
        *updates.borrow(),
        vec![LiveLocationAction::Update {
            lat: 44.8125,
            lon: 20.4612,
            heading: None,
            proximity_radius: Some(0),
        }]
    );

    // Updating radius from the Update picker keeps existing coordinates when fields stay empty.
    assert!(robot.find_by_tag("geo-live-edit-801").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-proximity-2000").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();
    assert_eq!(
        updates.borrow().last().copied(),
        Some(LiveLocationAction::Update {
            lat: 44.8125,
            lon: 20.4612,
            heading: None,
            proximity_radius: Some(2_000),
        })
    );

    // Verify LocationShareMode::Live still accepts proximity_radius on creation.
    let _ = LocationShareMode::Live {
        period_secs: 900,
        heading: None,
        proximity_radius: Some(500),
    };
}

#[test]
fn move_pending_forward_to_another_recipient_preserves_comment_and_options() {
    let dest_a = ChatId::Group(91);
    let dest_b = ChatId::Group(92);
    let mut snap = conversation();
    let mut d1 = snap.dialogs[0].clone();
    d1.id = dest_a;
    d1.title = "First Team".into();
    let mut d2 = snap.dialogs[0].clone();
    d2.id = dest_b;
    d2.title = "Second Team".into();
    snap.dialogs.push(d1);
    snap.dialogs.push(d2);

    let time = Rc::new(coroflow::TestScheduler::new());
    let dispatched = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&dispatched);
    let mut robot = support::render_with_scheduler(
        snap,
        move |cmd| match cmd {
            ClientCommand::ForwardBatch(batch) => sink.borrow_mut().push(batch),
            ClientCommand::ForwardMessage { .. }
            | ClientCommand::ForwardMessages { .. }
            | ClientCommand::SendText { .. }
            | ClientCommand::SendDraftQuote { .. }
            | ClientCommand::SendAttachment { .. } => panic!("unexpected direct send: {cmd:?}"),
            _ => {}
        },
        Some(Rc::clone(&time)),
    );
    robot.set_viewport(420, 780);
    robot.wait_for_motion();

    // Open Forward dialog on message 1.
    assert!(robot.find_by_text("12:00").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Forward").click());
    robot.wait_for_motion();

    assert!(robot.find_by_text("First Team").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forward-hide-author").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("forward-comment-input").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Moved note"));
    robot.wait_for_motion();

    // Move forward to a different recipient without sending to First Team.
    assert!(robot.find_by_tag("forward-change-recipient").click());
    robot.wait_for_motion();
    robot.find_by_tag("forward-moved-banner").assert_exists();
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(dispatched.borrow().is_empty());

    assert!(robot.find_by_text("Second Team").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("confirm-forward").click());
    robot.wait_for_motion();

    time.advance_until_idle();
    robot.wait_for_motion();
    robot.find_by_text(support::DRAFT).assert_exists();
    let batches = dispatched.borrow();
    let [batch] = batches.as_slice() else {
        panic!("expected exactly one batch, got {}", batches.len());
    };
    assert_eq!(batch.destinations, vec![dest_b]);
    assert_eq!(batch.comment, "Moved note");
    assert_eq!(
        batch.options,
        ForwardOptions {
            drop_author: true,
            drop_media_captions: false,
            preserve_albums: true,
        }
    );
}

#[test]
fn unsupported_message_and_suggested_profile_photo_actions() {
    let _lock = global_service_lock()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = ServiceResetGuard;

    let opened_urls = Rc::new(RefCell::new(Vec::<String>::new()));
    set_platform_uri_handler(Rc::new(RecordingUriHandler(Rc::clone(&opened_urls))));

    let mut snap = conversation();
    let mut unsupported = snap.active_messages[0].clone();
    unsupported.id = 901;
    unsupported.text.clear();
    unsupported.attachment = Some(MessageAttachment::Unsupported);

    let mut suggested = snap.active_messages[0].clone();
    suggested.id = 902;
    suggested.outgoing = false;
    suggested.text = "Suggested a profile photo".into();
    suggested.attachment = Some(MessageAttachment::SuggestedProfilePhoto {
        photo_id: 55_555,
        access_hash: 99_999,
        file_reference: vec![1, 2, 3],
        accepted: false,
    });
    snap.active_messages = vec![unsupported, suggested];

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(420, 780);
    robot.wait_for_motion();

    // Unsupported message update card opens official releases link.
    robot
        .find_by_tag("unsupported-message-card-901")
        .assert_exists();
    assert!(robot.find_by_tag("unsupported-releases-link-901").click());
    robot.wait_for_motion();
    assert_eq!(
        *opened_urls.borrow(),
        vec!["https://github.com/samoylenkodmitry/crangram/releases/latest".to_owned()]
    );

    // Recipient accepts suggested profile photo via public command.
    assert!(robot.find_by_tag("suggested-photo-accept-902").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::AcceptSuggestedProfilePhoto {
            chat,
            message_id: 902,
            photo_id: 55_555,
            access_hash: 99_999,
            ..
        } if *chat == CHAT
    )));
    drop(robot);

    // Contact info Suggest Photo asks for explicit confirmation before launching picker.
    let mut info_snap = conversation();
    info_snap.profile = Some(AccountProfile {
        premium: false,
        user_id: 5,
        first_name: "Dmitry".into(),
        last_name: String::new(),
        username: None,
        phone: None,
        dc_id: 2,
        push_status: "Disabled".into(),
        cached_blobs: 0,
        secret_chat_count: 0,
        environment: "Production".into(),
        avatar_bytes: None,
    });
    info_snap.chat_info = Some(ChatInfoView {
        history_cleanup: Default::default(),
        chat: ChatId::User(401),
        title: "Alex".into(),
        username: Some("alex".into()),
        phone: None,
        bio: "Contact".into(),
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
        extended: ExtendedProfileView {
            has_fallback_photo: true,
            ..ExtendedProfileView::default()
        },
    });
    let mut info_robot = render(info_snap, |_| {});
    info_robot.wait_for_motion();
    scroll_to(&mut info_robot, "info-contact-photo-suggest", 580.0);
    assert!(info_robot.find_by_tag("info-contact-photo-suggest").click());
    info_robot.wait_for_motion();
    info_robot.find_by_text("Confirm Suggest").assert_exists();
    let _ = ContactPhotoAction::Suggest;
}

#[test]
fn self_custom_tag_ownership_transfer_and_reaction_alert_sender_filters() {
    let group_chat = ChatId::Channel(505);
    let mut snap = conversation();
    snap.chat_info = Some(ChatInfoView {
        history_cleanup: Default::default(),
        chat: group_chat,
        title: "Rust Guild".into(),
        username: None,
        phone: None,
        bio: String::new(),
        member_count: Some(12),
        online_count: Some(2),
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
        extended: ExtendedProfileView {
            has_fallback_photo: true,
            ..ExtendedProfileView::default()
        },
    });
    snap.group_moderation = GroupModerationState {
        chat: Some(group_chat),
        is_broadcast: false,
        loaded: true,
        can_ban_users: false,
        can_add_admins: true,
        can_manage_ranks: false,
        self_user_id: Some(77),
        is_creator: true,
        self_rank: "Builder".into(),
        default_restrictions: MemberRestrictions {
            edit_rank: false,
            ..MemberRestrictions::default()
        },
        admins: vec![
            AdminMemberEntry {
                user_id: 77,
                name: "Me".into(),
                username: None,
                is_creator: true,
                can_edit: false,
                rank: "Builder".into(),
                rights: AdminPermissions::default(),
            },
            AdminMemberEntry {
                user_id: 42,
                name: "CoAdmin".into(),
                username: Some("coadmin".into()),
                is_creator: false,
                can_edit: true,
                rank: "Lead".into(),
                rights: AdminPermissions::default(),
            },
        ],
        ..GroupModerationState::default()
    };
    snap.notify_settings = NotifySettingsState {
        reactions_loaded: true,
        reactions: ReactionsNotifyConfig::default(),
        ..NotifySettingsState::default()
    };

    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(460, 840);
    robot.wait_for_motion();

    // 1. Self-assigned custom tag in Permissions tab.
    robot.find_by_tag("mod-self-tag-card").assert_exists();
    assert!(robot.find_by_tag("mod-self-tag-save").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::EditMemberRank {
            chat,
            user_id: 77,
            rank,
        } if *chat == group_chat && rank == "Builder"
    )));

    // 2. Ownership transfer requires explicit confirmation and supports leaving after transfer.
    assert!(robot.find_by_tag("mod-tab-admins").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-transfer-owner-42").click());
    robot.wait_for_motion();
    robot
        .find_by_tag("mod-transfer-confirm-panel-42")
        .assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::TransferGroupOwnership { .. }))
    );
    assert!(robot.find_by_tag("mod-transfer-leave-toggle-42").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("mod-transfer-confirm-btn-42").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::TransferGroupOwnership {
            chat,
            user_id: 42,
            password: None,
            departure: OwnershipTransferDeparture::LeaveGroup,
        } if *chat == group_chat
    )));
    drop(robot);

    // 3. Reaction alerts by sender & visible poll vote alerts inside Settings -> Notifications.
    let notify_cmds = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let notify_sink = Rc::clone(&notify_cmds);
    let mut notify_snap = conversation();
    notify_snap.active_chat = None;
    notify_snap.notify_settings = NotifySettingsState {
        reactions_loaded: true,
        reactions: ReactionsNotifyConfig::default(),
        ..NotifySettingsState::default()
    };
    let mut notify_robot = render(notify_snap, move |cmd| notify_sink.borrow_mut().push(cmd));
    notify_robot.set_viewport(460, 840);
    notify_robot.wait_for_motion();
    support::open_settings(&mut notify_robot);
    notify_robot.wait_for_motion();
    let sheet = notify_robot
        .find_by_tag("settings-sheet")
        .bounds()
        .expect("settings sheet");
    let limit = sheet.y + sheet.height - 16.0;
    scroll_to(
        &mut notify_robot,
        "settings-react-notify-messages-contacts",
        limit,
    );
    notify_robot
        .find_by_tag("settings-poll-vote-privacy-note")
        .assert_exists();
    assert!(
        notify_robot
            .find_by_tag("settings-react-notify-messages-contacts")
            .click()
    );
    notify_robot.wait_for_motion();
    scroll_to(
        &mut notify_robot,
        "settings-react-notify-poll-votes-off",
        limit,
    );
    assert!(
        notify_robot
            .find_by_tag("settings-react-notify-poll-votes-off")
            .click()
    );
    notify_robot.wait_for_motion();
    assert!(notify_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::UpdateReactionsNotifySettings(cfg)
            if cfg.messages == ReactionAlertAudience::Contacts
    )));
    assert!(notify_cmds.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::UpdateReactionsNotifySettings(cfg)
            if cfg.poll_votes == ReactionAlertAudience::Off
    )));
}
