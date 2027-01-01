//! Notification delivery before the first route and while a call is minimized.

#![cfg(feature = "preview")]

#[path = "support/call.rs"]
mod call;
#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use coroflow::{MutableStateFlow, TestScheduler};
use crangram_client::{AccountProfile, AuthStage, ClientCommand};
use crangram_mtproto::Environment;
use crangram_ui::PreviewCommands;
use crangram_voip::protocol::CallState;
use cranpose_services::{
    Notifier, NotifyRequest, clear_opened_links, clear_platform_notifier,
    publish_notification_permission, publish_opened_link, set_platform_notifier,
};
use support::{CHAT, SENT, conversation, render_commands};

// Both roots subscribe to the platform's process-wide inbox.
static HOST: Mutex<()> = Mutex::new(());
fn profile() -> AccountProfile {
    AccountProfile {
        premium: false,
        user_id: 7,
        first_name: "Test".into(),
        last_name: String::new(),
        username: None,
        phone: None,
        dc_id: 2,
        environment: "Production".into(),
        secret_chat_count: 0,
        cached_blobs: 0,
        push_status: "Local only".into(),
        avatar_bytes: None,
    }
}

const MESSAGE: &str = "crangram://notification/production/7/user/1/1";

#[test]
fn launch_waits_for_sign_in_and_live_taps_respect_the_account_and_call() {
    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    clear_opened_links();
    publish_opened_link(MESSAGE);
    let mut snap = conversation();
    snap.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    snap.active_chat = None;
    let updates = MutableStateFlow::new(snap.clone());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let captured = Rc::clone(&commands);
    let feed = updates.clone();
    let observer = PreviewCommands::new(move |cmd| {
        if let ClientCommand::OpenNotification(link) = cmd {
            captured.borrow_mut().push(link.to_string());
            let mut next = feed.value();
            next.active_chat = Some(CHAT);
            feed.set(next);
        }
        assert!(!matches!(
            cmd,
            ClientCommand::AcceptCall | ClientCommand::HangupCall
        ));
    })
    .with_snapshots(updates.as_state_flow());
    let time = Rc::new(TestScheduler::new());
    let mut robot = render_commands(snap.clone(), observer, Some(Rc::clone(&time)));
    robot.set_viewport(320, 640);
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Advanced settings").assert_exists();
    assert!(commands.borrow().is_empty());
    snap.auth = AuthStage::Authorized;
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(commands.borrow().is_empty());
    snap.profile = Some(profile());
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(*commands.borrow(), [MESSAGE]);
    assert_eq!(updates.value().active_chat, Some(CHAT));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text(SENT).assert_exists();
    publish_opened_link("crangram://notification/production/8/user/1/1");
    publish_opened_link("crangram://notification/test/7/user/1/1");
    let topic = "crangram://notification/production/7/channel/8/41/9";
    publish_opened_link(topic);
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(*commands.borrow(), [MESSAGE, topic]);

    let mut snap = updates.value();
    let mut call = call::incoming();
    call.state = CallState::Active;
    snap.active_call = Some(call);
    updates.set(snap);
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_text("Minimize").click());
    time.run_current();
    robot.wait_for_motion();
    publish_opened_link("crangram://notification/production/7/call/2");
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Expand").assert_exists();
    publish_opened_link("crangram://notification/production/7/call/1");
    robot.advance_time(0);
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("Minimize").assert_exists();
    assert_eq!(*commands.borrow(), [MESSAGE, topic]);
}

#[test]
fn a_native_reply_for_another_account_requires_a_named_switch_even_when_offline() {
    use crangram_client::{AccountKey, AccountSummary, ConnectionStatus, NotificationQuickAction};
    use cranpose_services::{
        NotificationResponse, clear_notification_responses, publish_notification_response,
    };

    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    clear_opened_links();
    clear_notification_responses();
    let mut snap = conversation();
    snap.profile = Some(profile());
    snap.connection = ConnectionStatus::Connecting;
    let from = AccountKey::new(Environment::Production, 7);
    let owner = AccountKey::new(Environment::Test, 7);
    let mut current = AccountSummary::placeholder(from, 2);
    current.active = true;
    let mut other = AccountSummary::placeholder(owner, 2);
    other.display_name = "Other account".into();
    snap.accounts.accounts = vec![current, other];
    snap.accounts.active_account = Some(from);

    let response = || NotificationResponse {
        notification_id: "crangram://notification/test/7/user/1/42".into(),
        action_id: "reply".into(),
        text: Some("Private native reply".into()),
    };
    publish_notification_response(response());
    let commands = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&commands);
    let mut robot = support::render(snap, move |cmd| record.borrow_mut().push(cmd));
    robot.wait_for_motion();
    robot.find_by_text("Switch and send").assert_exists();
    robot
        .find_by_text("Account · Other account · Test")
        .assert_exists();
    assert!(!robot.find_by_text("Private native reply").exists());
    assert!(robot.find_by_tag("opened-link-cancel").click());
    robot.wait_for_motion();
    assert!(!commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SwitchForNotificationAction { .. }
            | ClientCommand::HandleNotificationAction { .. }
            | ClientCommand::SwitchAccount(_)
    )));
    publish_notification_response(response());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("opened-link-confirm").click());
    robot.wait_for_motion();
    let sent = commands.borrow();
    let mut requests = sent.iter().filter_map(|cmd| match cmd {
        ClientCommand::SwitchForNotificationAction { from, link, action } => {
            Some((*from, link.account_key(), action))
        }
        ClientCommand::HandleNotificationAction { .. } => panic!("wrong current account"),
        _ => None,
    });
    assert_eq!(
        requests.next(),
        Some((
            from,
            owner,
            &NotificationQuickAction::InlineReply("Private native reply".into())
        ))
    );
    assert!(requests.next().is_none());
}

#[derive(Default)]
struct Alerts {
    requested: AtomicBool,
    opened: AtomicBool,
    granted: AtomicBool,
}

impl Notifier for Alerts {
    fn request_permission(&self) {
        self.requested.store(true, Ordering::Relaxed);
    }

    fn supports_settings(&self) -> bool {
        true
    }

    fn open_settings(&self) -> bool {
        self.opened.store(true, Ordering::Relaxed);
        true
    }

    fn allowed(&self) -> bool {
        self.granted.load(Ordering::Relaxed)
    }

    fn notify(&self, _: NotifyRequest) {}
    fn cancel(&self, _: &str) {}
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        clear_platform_notifier();
    }
}

#[test]
fn settings_request_is_explicit_and_tracks_the_platform_answer() {
    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    let alerts = Arc::new(Alerts::default());
    set_platform_notifier(Arc::<Alerts>::clone(&alerts));
    let _restore = Restore;
    let mut snapshot = conversation();
    snapshot.active_chat = None;
    snapshot.profile = Some(profile());
    let permissions = Rc::new(RefCell::new(Vec::new()));
    let events = Rc::clone(&permissions);
    let mut robot = support::render(snapshot, move |cmd| match cmd {
        ClientCommand::NotificationPermissionGranted => events.borrow_mut().push(true),
        ClientCommand::NotificationPermissionRevoked => events.borrow_mut().push(false),
        _ => {}
    });
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    assert!(!alerts.requested.load(Ordering::Relaxed));
    scroll::scroll_to(&mut robot, "settings-allow-notifications", 600.0);
    assert!(robot.find_by_text("Allow notifications").click());
    robot.wait_for_motion();
    assert!(alerts.requested.load(Ordering::Relaxed));
    publish_notification_permission();
    robot.wait_for_motion();
    assert!(!alerts.opened.load(Ordering::Relaxed));
    scroll::scroll_to(&mut robot, "settings-open-notifications", 600.0);
    assert!(robot.find_by_text("Open notification settings").click());
    robot.wait_for_motion();
    assert!(alerts.opened.load(Ordering::Relaxed));
    assert_eq!(permissions.borrow().as_slice(), [false]);
    assert!(!robot.find_by_text("Local only").exists());
    alerts.granted.store(true, Ordering::Relaxed);
    publish_notification_permission();
    robot.wait_for_motion();
    robot.find_by_text("Local only").assert_exists();
    assert!(!robot.find_by_text("Allow notifications").exists());
    assert!(!robot.find_by_text("Open notification settings").exists());
    alerts.granted.store(false, Ordering::Relaxed);
    publish_notification_permission();
    robot.wait_for_motion();
    robot.find_by_text("Allow notifications").assert_exists();
    robot
        .find_by_text("Open notification settings")
        .assert_exists();
    assert_eq!(permissions.borrow().as_slice(), [false, true, false]);
}

#[test]
fn incoming_telegram_links_require_confirmation_by_the_active_account() {
    use crangram_client::ConnectionStatus;

    let _guard = HOST.lock().unwrap_or_else(PoisonError::into_inner);
    clear_opened_links();
    let post = "tg://resolve?domain=public_test&post=45&t=1m23s";
    publish_opened_link(post);
    let mut snap = conversation();
    snap.active_chat = None;
    snap.connection = ConnectionStatus::Connecting;
    let updates = MutableStateFlow::new(snap.clone());
    let opened = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&opened);
    let observer = PreviewCommands::new(move |cmd| {
        if let ClientCommand::OpenTelegramLink(link) = cmd {
            sink.borrow_mut().push(link);
        }
    })
    .with_snapshots(updates.as_state_flow());
    let mut robot = render_commands(snap.clone(), observer, None);
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("opened-link-dialog").exists());
    snap.profile = Some(profile());
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(
        robot.find_by_tag("opened-link-dialog").exists(),
        "Expected a pending link, got {:?}",
        robot.get_all_text()
    );
    assert!(
        robot.find_by_text("@public_test · Message 45").exists(),
        "Wrong destination: {:?}",
        robot.get_all_text()
    );
    robot.find_by_text("Connecting…").assert_exists();
    assert!(opened.borrow().is_empty());
    snap.connection = ConnectionStatus::Connected;
    updates.set(snap.clone());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("opened-link-confirm").click());
    robot.wait_for_motion();
    assert_eq!(*opened.borrow(), [post]);
    for other in [
        "https://example.org/test",
        "https://t.me.bad/test",
        "tg://unknown",
        "@public_test",
    ] {
        publish_opened_link(other);
    }
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("opened-link-dialog").exists());
    let topic = "https://t.me/c/700/17/82?t=83";
    publish_opened_link(topic);
    robot.wait_for_motion();
    robot
        .find_by_text("Private chat · Topic 17 · Message 82")
        .assert_exists();
    assert!(robot.find_by_tag("opened-link-cancel").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("opened-link-dialog").exists());
    publish_opened_link(topic);
    robot.wait_for_motion();
    robot.find_by_tag("opened-link-dialog").assert_exists();
    snap.profile = Some(AccountProfile {
        user_id: 8,
        ..profile()
    });
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("opened-link-dialog").exists());
    assert_eq!(*opened.borrow(), [post]);
}
