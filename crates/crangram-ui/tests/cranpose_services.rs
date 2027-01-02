//! Headless UI integration tests for Cranpose-backed services in CranGram:
//! - Live geographic location picker & automatic background updates (`README.md:728`)
//! - Live device address-book observation & incremental sync (`README.md:674`)
//! - 1:1 private call screen sharing controls (`README.md:858`)
//! - System Picture-in-Picture controller handoff & OS exit sync (`README.md:623`)

#![cfg(feature = "preview")]

#[path = "support/call.rs"]
mod call;
#[path = "support/scroll.rs"]
mod scroll;
mod support;
#[path = "support/virtual_clock.rs"]
mod virtual_clock;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use coroflow::MutableStateFlow;
use crangram_client::{
    AuthStage, ChatMessage, ClientCommand, ConnectionStatus, DeliveryState, MessageAttachment,
    PasskeyChallengeView, PasskeysState,
};
use crangram_mtproto::Environment;
use crangram_ui::{PreviewCommands, PreviewLocation};
use crangram_voip::protocol::CallState;
use cranpose_services::{
    CallUiEvent, ContactsError, ContactsPermission, ContactsProvider, DeviceContact, HttpError,
    LifecycleState, LocationAccuracy, LocationError, LocationFix, LocationPermission,
    LocationProvider, LocationReading, LocationStatus, PasskeyAssertionResponse,
    PasskeyAvailability, PasskeyProvider, PasskeyRegistrationResponse, PasskeyRequest,
    SpeechAvailability, SpeechBackend, SpeechError, SpeechEvent, SpeechRequest, SpeechSession,
    StubHttpClient, clear_platform_contacts, clear_platform_http_client, clear_platform_location,
    clear_platform_speech, dispatch_lifecycle_state, finish_passkey_assertion,
    finish_passkey_registration, publish_call_ui_event, publish_contacts, publish_location,
    publish_speech_event, set_platform_contacts, set_platform_http_client, set_platform_location,
    set_platform_passkey_provider, set_platform_speech, unix_time_ms,
};
use scroll::scroll_to;
use support::{CHAT, conversation, render, render_commands, render_with_scheduler};

static LOCATION_TEST: Mutex<()> = Mutex::new(());

struct StubLocationProvider {
    starts: AtomicUsize,
    stops: AtomicUsize,
}

impl StubLocationProvider {
    fn new() -> Self {
        Self {
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
        }
    }
}

impl LocationProvider for StubLocationProvider {
    fn available(&self) -> bool {
        true
    }

    fn permission(&self) -> LocationPermission {
        LocationPermission::Granted
    }

    fn request_permission(&self) {}

    fn start(&self, _accuracy: LocationAccuracy) -> Result<(), LocationError> {
        self.starts.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::AcqRel);
    }
}

struct LocationGuard;
impl Drop for LocationGuard {
    fn drop(&mut self) {
        clear_platform_location();
    }
}

struct StubContactsProvider {
    starts: AtomicUsize,
    refreshes: AtomicUsize,
}

impl StubContactsProvider {
    fn new() -> Self {
        Self {
            starts: AtomicUsize::new(0),
            refreshes: AtomicUsize::new(0),
        }
    }
}

impl ContactsProvider for StubContactsProvider {
    fn available(&self) -> bool {
        true
    }

    fn permission(&self) -> ContactsPermission {
        ContactsPermission::Granted
    }

    fn request_permission(&self) {}

    fn start_watching(&self) -> Result<(), ContactsError> {
        self.starts.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn stop_watching(&self) {}

    fn refresh(&self) -> Result<(), ContactsError> {
        self.refreshes.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}

struct ContactsGuard;
impl Drop for ContactsGuard {
    fn drop(&mut self) {
        clear_platform_contacts();
    }
}

fn local_receipts(
    snapshot: &mut crangram_client::AppSnapshot,
) -> MutableStateFlow<Vec<PreviewLocation>> {
    snapshot.accounts.active_account = Some(crangram_client::AccountKey::new(Environment::Test, 7));
    MutableStateFlow::new(
        snapshot
            .active_messages
            .iter()
            .map(|row| {
                let sent = i64::from(row.date);
                let Some(MessageAttachment::GeoLive { period_secs, .. }) = row.attachment else {
                    panic!("expected a location")
                };
                PreviewLocation {
                    chat: CHAT,
                    message_id: row.id,
                    sent,
                    expires: crangram_client::live_location_deadline(sent, period_secs),
                }
            })
            .collect::<Vec<_>>(),
    )
}

fn live_location_msg(id: i64, now_secs: i32) -> ChatMessage {
    ChatMessage {
        protected: false,
        comments: None,
        id,
        sender_id: None,
        sender_name: "Me".into(),
        outgoing: true,
        text: String::new(),
        entities: vec![],
        date: now_secs,
        time_label: "12:00".into(),
        edited: false,
        pinned: false,
        forwarded_from: None,
        forwarded_from_chat: None,
        reply_to_id: None,
        reply_preview: None,
        delivery: DeliveryState::Sent,
        reactions: vec![],
        attachment: Some(MessageAttachment::GeoLive {
            lat: 45.2671,
            lon: 19.8335,
            period_secs: 3_600,
            proximity_radius: None,
        }),
        ttl_seconds: 0,
        ttl_remaining_secs: None,
        is_service: false,
        views: None,
        post_author: None,
        grouped_id: None,
        fact_check: None,
    }
}

#[test]
fn live_location_picker_fills_gps_and_background_effect_tracks_and_throttles_fixes() {
    let _serial = LOCATION_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let provider = Arc::new(StubLocationProvider::new());
    set_platform_location(Arc::clone(&provider) as _);
    let _guard = LocationGuard;

    let (_clock, time) = location_clock();
    time.advance_time_by(std::time::Duration::from_secs(120));
    let now_ms = unix_time_ms();
    let now_secs = i32::try_from(now_ms / 1_000).expect("date");
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![live_location_msg(701, now_secs)];

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let receipts = local_receipts(&mut snap);
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_live_shares(receipts.as_state_flow());
    let mut robot = render_commands(snap, commands, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();

    // LiveLocationEffects started location tracking for the outgoing GeoLive message.
    assert!(provider.starts.load(Ordering::Acquire) >= 1);

    // The queue references the current fix without retaining its coordinates.
    publish_location(LocationReading {
        status: LocationStatus::Live,
        fix: Some(LocationFix {
            latitude: 45.2680,
            longitude: 19.8340,
            horizontal_accuracy_m: Some(5.0),
            altitude_m: None,
            heading_deg: Some(90.0),
            speed_mps: None,
            timestamp_ms: now_ms,
        }),
    });
    robot.wait_for_motion();

    let count_after_first = sent
        .borrow()
        .iter()
        .filter(|c| {
            matches!(
                c,
                ClientCommand::UploadDeviceLocation {
                    chat, message_id: 701, captured_ms, ..
                } if *chat == CHAT && *captured_ms == now_ms
            )
        })
        .count();
    assert_eq!(count_after_first, 1);

    // Tiny move (< 15 m) 2 seconds later is throttled.
    time.advance_time_by(std::time::Duration::from_secs(2));
    publish_location(LocationReading {
        status: LocationStatus::Live,
        fix: Some(LocationFix {
            latitude: 45.26801,
            longitude: 19.83401,
            horizontal_accuracy_m: Some(5.0),
            altitude_m: None,
            heading_deg: Some(95.0),
            speed_mps: None,
            timestamp_ms: now_ms + 2_000,
        }),
    });
    robot.wait_for_motion();
    let count_after_tiny = sent
        .borrow()
        .iter()
        .filter(|c| matches!(c, ClientCommand::UploadDeviceLocation { .. }))
        .count();
    assert_eq!(count_after_tiny, 1);

    // Larger move (>= 15 m) dispatches a fresh update.
    time.advance_time_by(std::time::Duration::from_secs(2));
    publish_location(LocationReading {
        status: LocationStatus::Live,
        fix: Some(LocationFix {
            latitude: 45.2695,
            longitude: 19.8355,
            horizontal_accuracy_m: Some(5.0),
            altitude_m: None,
            heading_deg: Some(180.0),
            speed_mps: None,
            timestamp_ms: now_ms + 4_000,
        }),
    });
    robot.wait_for_motion();
    let count_after_move = sent
        .borrow()
        .iter()
        .filter(|c| matches!(c, ClientCommand::UploadDeviceLocation { .. }))
        .count();
    assert_eq!(count_after_move, 2);

    // Keep map tile fetches strictly offline during this headless location test.
    struct OfflineHttpGuard;
    impl Drop for OfflineHttpGuard {
        fn drop(&mut self) {
            clear_platform_http_client();
        }
    }
    set_platform_http_client(Arc::new(StubHttpClient::new(|req| {
        Err(HttpError::RequestFailed {
            url: req.url.clone(),
            message: "offline".into(),
        })
    })));
    let _http = OfflineHttpGuard;

    // Opening LocationPickerDialog and clicking "Use My Location" populates coordinates.
    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-location").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-use-current-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("location-send-submit").click());
    robot.wait_for_motion();
    assert!(
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SendLocation { .. })),
        "Use My Location must populate valid coordinates so Submit sends SendLocation"
    );
}

struct LocationClock;

impl Drop for LocationClock {
    fn drop(&mut self) {
        cranpose_services::clear_platform_clock();
    }
}

fn location_clock() -> (LocationClock, Rc<coroflow::TestScheduler>) {
    let time = Rc::new(coroflow::TestScheduler::new());
    cranpose_services::set_platform_clock(Arc::new(virtual_clock::VirtualClock(Arc::clone(
        time.dispatcher().clock(),
    ))));
    (LocationClock, time)
}

#[test]
fn live_location_uses_only_new_fixes_captured_during_each_share() {
    let _serial = LOCATION_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_platform_location(Arc::new(StubLocationProvider::new()));
    let _guard = LocationGuard;

    let (_clock, time) = location_clock();
    time.advance_time_by(std::time::Duration::from_secs(120));
    let now_ms = unix_time_ms();
    let now_secs = i32::try_from(now_ms / 1_000).expect("fixture date");
    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    snap.active_messages = vec![
        live_location_msg(701, now_secs - 60),
        live_location_msg(702, now_secs),
    ];
    let updates = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&updates);
    let receipts = local_receipts(&mut snap);
    // History from a second installation is never a receipt.
    snap.active_messages.push(live_location_msg(703, now_secs));
    let commands = PreviewCommands::new(move |cmd| {
        if let ClientCommand::UploadDeviceLocation { message_id, .. } = cmd {
            sink.borrow_mut().push(message_id);
        }
    })
    .with_live_shares(receipts.as_state_flow());
    let mut robot = render_commands(snap, commands, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    let publish = |timestamp_ms, latitude| {
        publish_location(LocationReading {
            status: LocationStatus::Live,
            fix: Some(LocationFix {
                latitude,
                longitude: 19.8340,
                horizontal_accuracy_m: Some(5.0),
                altitude_m: None,
                heading_deg: None,
                speed_mps: None,
                timestamp_ms,
            }),
        });
    };

    publish(now_ms - 1_000, 45.268);
    robot.wait_for_motion();
    assert!(
        updates.borrow().is_empty(),
        "the cached fix predates this subscription"
    );

    publish(now_ms, 45.269);
    robot.wait_for_motion();
    updates.borrow_mut().sort_unstable();
    assert_eq!(&*updates.borrow(), &[701, 702]);
    updates.borrow_mut().clear();

    // Even a throttled fix establishes the order of provider samples.
    time.advance_time_by(std::time::Duration::from_secs(2));
    publish(now_ms + 2_000, 45.26901);
    robot.wait_for_motion();
    publish(now_ms + 1_000, 45.271);
    robot.wait_for_motion();
    assert!(
        updates.borrow().is_empty(),
        "a late reading overwrote a newer sample"
    );
    time.advance_time_by(std::time::Duration::from_secs(1));
    publish_location(LocationReading {
        status: LocationStatus::Denied,
        fix: None,
    });
    // There is no frame between losing permission, regaining it and receiving a cached fix.
    time.advance_time_by(std::time::Duration::from_secs(5));
    publish_location(LocationReading {
        status: LocationStatus::Acquiring,
        fix: None,
    });
    publish(now_ms + 6_000, 45.272);
    robot.wait_for_motion();
    assert!(
        updates.borrow().is_empty(),
        "permission recovery replayed stale coordinates"
    );

    // A bad device timestamp cannot retire valid shares.
    publish(now_ms + 3_600_000, 45.272);
    robot.wait_for_motion();
    assert!(updates.borrow().is_empty());

    time.advance_time_by(std::time::Duration::from_secs(1));
    publish(now_ms + 9_000, 45.273);
    robot.wait_for_motion();
    updates.borrow_mut().sort_unstable();
    assert_eq!(&*updates.borrow(), &[701, 702]);
}

#[test]
fn the_last_live_share_releases_the_provider_at_expiry_without_another_fix() {
    use std::time::Duration;
    let _serial = LOCATION_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_clock, time) = location_clock();
    let provider = Arc::new(StubLocationProvider::new());
    set_platform_location(Arc::clone(&provider) as _);
    let _guard = LocationGuard;
    let mut snapshot = conversation();
    snapshot.active_chat = Some(CHAT);
    snapshot.active_messages = vec![live_location_msg(710, 0), live_location_msg(711, 60)];
    let receipts = local_receipts(&mut snapshot);
    let updates = MutableStateFlow::new(snapshot.clone());
    let commands = PreviewCommands::new(|_| {})
        .with_snapshots(updates.as_state_flow())
        .with_live_shares(receipts.as_state_flow());
    let mut robot = render_commands(snapshot.clone(), commands, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    assert!(provider.starts.load(Ordering::Acquire) > 0);

    snapshot.active_chat = None;
    snapshot.active_messages.clear();
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    time.advance_time_by(Duration::from_secs(3_600));
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(
        provider.stops.load(Ordering::Acquire),
        0,
        "a second share remains active"
    );
    time.advance_time_by(Duration::from_secs(60));
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(
        provider.stops.load(Ordering::Acquire),
        1,
        "expiry must release the provider without a position update"
    );

    snapshot.active_chat = Some(CHAT);
    snapshot.active_messages = vec![live_location_msg(712, 3_660)];
    receipts.set(local_receipts(&mut snapshot).value());
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(provider.starts.load(Ordering::Acquire), 2);
    snapshot.history_loading = true;
    snapshot.active_messages.clear();
    updates.set(snapshot.clone());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(
        provider.stops.load(Ordering::Acquire),
        1,
        "loading is not a deletion"
    );
    snapshot.history_loading = false;
    receipts.set(Vec::new());
    updates.set(snapshot);
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(
        provider.stops.load(Ordering::Acquire),
        2,
        "deleting the last share stops tracking"
    );
}

#[test]
fn device_contacts_live_sync_dispatches_import_on_initial_load_and_edits() {
    let provider = Arc::new(StubContactsProvider::new());
    set_platform_contacts(Arc::clone(&provider) as _);
    let _guard = ContactsGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    let owner = crangram_client::AccountKey::new(crangram_mtproto::Environment::Production, 7);
    snap.accounts.active_account = Some(owner);
    snap.contacts_sync.sync_enabled = true;

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.wait_for_motion();

    assert!(provider.starts.load(Ordering::Acquire) >= 1);

    publish_contacts(vec![DeviceContact {
        id: "c1".into(),
        first_name: "Ada".into(),
        last_name: "Lovelace".into(),
        phones: vec!["+1 (555) 100-2000".into()],
    }]);
    robot.wait_for_motion();

    let imports_1: Vec<_> = sent
        .borrow()
        .iter()
        .filter_map(|c| match c {
            ClientCommand::AddressBook {
                account,
                action: crangram_client::AddressBookAction::SyncDevice(list),
            } if *account == owner => Some(list.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(imports_1.len(), 1);
    assert_eq!(imports_1[0][0].phone, "+15551002000");
    assert_eq!(imports_1[0][0].first_name, "Ada");

    // A later device edit publishes a higher revision -> automatic re-sync.
    publish_contacts(vec![
        DeviceContact {
            id: "c1".into(),
            first_name: "Ada".into(),
            last_name: "Lovelace".into(),
            phones: vec!["+15551002000".into()],
        },
        DeviceContact {
            id: "c2".into(),
            first_name: "Grace".into(),
            last_name: "Hopper".into(),
            phones: vec!["+15553004000".into()],
        },
    ]);
    robot.wait_for_motion();

    let imports_2: Vec<_> = sent
        .borrow()
        .iter()
        .filter_map(|c| match c {
            ClientCommand::AddressBook {
                account,
                action: crangram_client::AddressBookAction::SyncDevice(list),
            } if *account == owner => Some(list.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(imports_2.len(), 2);
    assert_eq!(imports_2[1].len(), 2);

    // Settings card shows live device status and triggers refresh_contacts.
    support::open_settings(&mut robot);
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-contacts-sync-now-btn", 600.0);
    robot
        .find_by_tag("settings-contacts-device-status")
        .assert_exists();
    assert!(robot.find_by_tag("settings-contacts-sync-now-btn").click());
    robot.wait_for_motion();
    assert!(provider.refreshes.load(Ordering::Acquire) >= 1);
}

#[test]
fn private_call_screen_share_button_dispatches_command_and_shows_sharing_badge() {
    use crangram_client::{ScreenShareAction, ScreenShareState};
    let mut active = call::incoming();
    active.state = CallState::Active;
    active.local_screen_share = Some(ScreenShareState::Off);

    let mut snap = conversation();
    snap.active_call = Some(active.clone());

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("call-screen-share-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("call-screen-share-cancel").click());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SetCallScreenShare { .. }))
    );
    assert!(robot.find_by_tag("call-screen-share-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_text("Share screen").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetCallScreenShare {
            visit: 1,
            action: ScreenShareAction::Start
        }
    )));
    active.local_screen_share = Some(ScreenShareState::Starting);
    snap.active_call = Some(active.clone());
    snapshots.set(snap.clone());
    robot.wait_for_motion();
    assert!(!robot.find_by_text("Sharing Screen").exists());
    assert!(robot.find_by_tag("call-screen-share-stop").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetCallScreenShare {
            visit: 1,
            action: ScreenShareAction::Stop
        }
    )));
    active.local_video_active = true;
    active.local_screen_share = Some(ScreenShareState::Sharing);
    snap.active_call = Some(active);
    snapshots.set(snap);
    robot.wait_for_motion();

    robot.find_by_tag("call-video-status-badge").assert_exists();
    assert!(robot.find_by_text("Sharing Screen").exists());
    assert!(robot.find_by_text("Minimize").click());
    robot.wait_for_motion();
    sent.borrow_mut().clear();
    assert!(robot.find_by_tag("call-banner-screen-stop").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SetCallScreenShare {
            visit: 1,
            action: ScreenShareAction::Stop
        }
    )));

    // Native CallKit / Android Telecom actions flow into TelegramClient through rememberCallUiEvents.
    publish_call_ui_event(CallUiEvent::SetMuted {
        call_id: 4_242,
        muted: true,
    });
    robot.wait_for_motion();
    assert!(
        sent.borrow().iter().any(|c| matches!(
            c,
            ClientCommand::HandleCallUiEvent(CallUiEvent::SetMuted {
                call_id: 4_242,
                muted: true
            })
        )),
        "native call UI events must dispatch HandleCallUiEvent"
    );
}

struct StubPasskeyProvider {
    seen_register_options: Mutex<Vec<String>>,
    seen_auth_options: Mutex<Vec<String>>,
}

impl StubPasskeyProvider {
    fn new() -> Self {
        Self {
            seen_register_options: Mutex::new(Vec::new()),
            seen_auth_options: Mutex::new(Vec::new()),
        }
    }
}

impl PasskeyProvider for StubPasskeyProvider {
    fn availability(&self) -> PasskeyAvailability {
        PasskeyAvailability::Available
    }

    fn register(&self, request: PasskeyRequest, options_json: &str) {
        self.seen_register_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(options_json.to_owned());
        finish_passkey_registration(
            request,
            Ok(PasskeyRegistrationResponse {
                id: "cred-platform-reg".to_owned(),
                raw_id: vec![1, 2, 3],
                client_data_json: r#"{"type":"webauthn.create","origin":"https://telegram.org"}"#
                    .to_owned(),
                attestation_object: vec![0xA1, 0x01, 0x02],
            }),
        );
    }

    fn authenticate(&self, request: PasskeyRequest, options_json: &str) {
        self.seen_auth_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(options_json.to_owned());
        finish_passkey_assertion(
            request,
            Ok(PasskeyAssertionResponse {
                id: "cred-platform-login".to_owned(),
                raw_id: vec![4, 5, 6],
                client_data_json: r#"{"type":"webauthn.get","origin":"https://telegram.org"}"#
                    .to_owned(),
                authenticator_data: vec![0xB1, 0xB2],
                signature: vec![0xC1, 0xC2, 0xC3],
                user_handle: b"2:777".to_vec(),
            }),
        );
    }
}

struct PasskeyGuard;
impl Drop for PasskeyGuard {
    fn drop(&mut self) {
        set_platform_passkey_provider(None);
    }
}

static PASSKEY_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn platform_passkey_login_and_registration_submit_credentials_without_manual_fields() {
    let _lock = PASSKEY_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let provider = Arc::new(StubPasskeyProvider::new());
    set_platform_passkey_provider(Some(Arc::clone(&provider) as _));
    let _guard = PasskeyGuard;

    // 1. Pre-auth login prompt via Cranpose passkeys service.
    let mut auth_snap = conversation();
    auth_snap.auth = AuthStage::EnterPhone {
        env: Environment::Production,
    };
    auth_snap.connection = ConnectionStatus::Connected;
    auth_snap.profile = None;
    auth_snap.dialogs.clear();
    auth_snap.active_chat = None;
    auth_snap.active_messages.clear();
    auth_snap.passkeys.pending_login = Some(PasskeyChallengeView {
        rp_id: Some("telegram.org".into()),
        challenge_present: true,
        options_json: r#"{"rpId":"telegram.org","challenge":"AQID"}"#.into(),
    });

    let auth_sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let auth_sink = Rc::clone(&auth_sent);
    let mut auth_robot = render(auth_snap, move |cmd| auth_sink.borrow_mut().push(cmd));
    auth_robot.wait_for_motion();

    assert!(auth_robot.find_by_tag("auth-passkey-platform-btn").click());
    for _ in 0..8 {
        auth_robot.advance_time(16_666_667);
    }
    auth_robot.wait_for_idle();

    assert_eq!(
        provider
            .seen_auth_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len(),
        1
    );
    assert!(auth_sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::FinishPasskeyLogin(assertion)
            if assertion.id == "cred-platform-login"
                && assertion.user_handle == "2:777"
                && assertion.signature == vec![0xC1, 0xC2, 0xC3]
    )));

    // 2. Settings registration prompt via Cranpose passkeys service.
    let mut reg_snap = conversation();
    reg_snap.active_chat = None;
    reg_snap.passkeys = PasskeysState {
        loaded: true,
        pending_registration: Some(PasskeyChallengeView {
            rp_id: Some("telegram.org".into()),
            challenge_present: true,
            options_json: r#"{"rp":{"id":"telegram.org"},"user":{"id":"AQID","name":"alice"},"challenge":"BAUG"}"#.into(),
        }),
        ..PasskeysState::default()
    };

    let reg_sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let reg_sink = Rc::clone(&reg_sent);
    let mut reg_robot = render(reg_snap, move |cmd| reg_sink.borrow_mut().push(cmd));
    reg_robot.wait_for_motion();

    support::open_settings(&mut reg_robot);
    reg_robot.wait_for_motion();
    scroll_to(&mut reg_robot, "settings-passkeys", 600.0);
    assert!(reg_robot.find_by_tag("settings-passkeys").click());
    reg_robot.wait_for_motion();

    assert!(reg_robot.find_by_tag("passkey-reg-platform-btn").click());
    for _ in 0..8 {
        reg_robot.advance_time(16_666_667);
    }
    reg_robot.wait_for_idle();

    assert_eq!(
        provider
            .seen_register_options
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len(),
        1
    );
    assert!(reg_sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::RegisterPasskey(cred)
            if cred.id == "cred-platform-reg"
                && cred.attestation_data == vec![0xA1, 0x01, 0x02]
    )));
}

#[cfg(feature = "video")]
mod system_pip_tests {
    use cranpose::{
        DisplayModeError, PlayerDisplayCapabilities, PlayerDisplayController, PlayerDisplayMode,
        clear_platform_player_display_controller, publish_player_display_mode,
        set_platform_player_display_controller,
    };

    use super::*;

    struct StubDisplayController {
        requests: Mutex<Vec<PlayerDisplayMode>>,
    }

    impl StubDisplayController {
        fn new() -> Self {
            Self {
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    impl PlayerDisplayController for StubDisplayController {
        fn capabilities(&self) -> PlayerDisplayCapabilities {
            PlayerDisplayCapabilities {
                fullscreen: true,
                picture_in_picture: true,
            }
        }

        fn request_mode(&self, mode: PlayerDisplayMode) -> Result<(), DisplayModeError> {
            self.requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(mode);
            publish_player_display_mode(mode);
            Ok(())
        }
    }

    struct DisplayControllerGuard;
    impl Drop for DisplayControllerGuard {
        fn drop(&mut self) {
            clear_platform_player_display_controller();
        }
    }

    #[test]
    fn system_pip_controller_enters_and_recovers_on_os_exit() {
        let controller = Arc::new(StubDisplayController::new());
        set_platform_player_display_controller(Arc::clone(&controller) as _);
        let _guard = DisplayControllerGuard;

        let mut snap = conversation();
        snap.active_chat = Some(CHAT);
        snap.active_messages = vec![ChatMessage {
            protected: false,
            comments: None,
            id: 95,
            sender_id: None,
            sender_name: "Alice".into(),
            outgoing: false,
            text: String::new(),
            entities: vec![],
            date: 1_760_000_000,
            time_label: "12:00".into(),
            edited: false,
            pinned: false,
            forwarded_from: None,
            forwarded_from_chat: None,
            reply_to_id: None,
            reply_preview: None,
            delivery: DeliveryState::Sent,
            reactions: vec![],
            attachment: Some(MessageAttachment::Video {
                file_name: "demo.mp4".into(),
                mime_type: "video/mp4".into(),
                duration_secs: 30,
                width: 1280,
                height: 720,
                is_gif: false,
                is_round: false,
                size_bytes: 256_000,
                thumb_bytes: None,
                downloaded: true,
                downloading: false,
                spoiler: false,
            }),
            ttl_seconds: 0,
            ttl_remaining_secs: None,
            is_service: false,
            views: None,
            post_author: None,
            grouped_id: None,
            fact_check: None,
        }];

        let mut robot = render(snap, |_| {});
        robot.wait_for_motion();

        assert!(robot.find_by_tag("video-card-95").click());
        for _ in 0..30 {
            robot.advance_time(16_666_667);
        }
        robot.wait_for_idle();

        robot.find_by_tag("video-player-modal").assert_exists();
        assert!(robot.find_by_tag("video-pip-btn").click());
        for _ in 0..30 {
            robot.advance_time(16_666_667);
        }
        robot.wait_for_idle();

        assert!(
            controller
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&PlayerDisplayMode::PictureInPicture),
            "clicking PiP must drive platform PlayerDisplayController"
        );
        robot
            .find_by_tag("video-system-pip-surface")
            .assert_exists();

        // OS-initiated PiP exit returns VideoPlayerSlot cleanly to the full modal.
        publish_player_display_mode(PlayerDisplayMode::Normal);
        for _ in 0..30 {
            robot.advance_time(16_666_667);
        }
        robot.wait_for_idle();
        robot.find_by_tag("video-player-modal").assert_exists();
    }
}

static SPEECH_TEST: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct StubSpeechBackend {
    start_failure: Mutex<Option<SpeechError>>,
    stop_failure: Mutex<Option<SpeechError>>,
    starts: Mutex<Vec<SpeechRequest>>,
    stops: AtomicUsize,
    cancels: AtomicUsize,
}

impl SpeechBackend for StubSpeechBackend {
    fn availability(&self) -> SpeechAvailability {
        SpeechAvailability::Available
    }

    fn start(&self, request: &SpeechRequest) -> Result<(), SpeechError> {
        self.starts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(request.clone());
        if let Some(error) = self.start_failure.lock().expect("start failure").take() {
            return Err(error);
        }
        SpeechSession::begin().publish(SpeechEvent::Started);
        Ok(())
    }

    fn stop(&self) -> Result<(), SpeechError> {
        self.stops.fetch_add(1, Ordering::AcqRel);
        if let Some(error) = self.stop_failure.lock().expect("stop failure").take() {
            return Err(error);
        }
        Ok(())
    }

    fn cancel(&self) {
        self.cancels.fetch_add(1, Ordering::AcqRel);
        publish_speech_event(SpeechEvent::Ended);
    }
}

struct SpeechGuard;
impl Drop for SpeechGuard {
    fn drop(&mut self) {
        clear_platform_speech();
        cranpose_services::set_platform_microphone_access(None);
    }
}

#[test]
fn speech_dictation_button_stays_hidden_when_platform_has_no_speech_backend() {
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    clear_platform_speech();
    let _guard = SpeechGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render(snap, |_| {});
    robot.set_viewport(480, 800);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("open-search-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("dialog-search-input").assert_exists();
    assert!(
        !robot.find_by_tag("search-dictation-btn").exists(),
        "voice dictation button must stay hidden when speech recognition is unsupported"
    );
}

#[test]
fn speech_dictation_populates_editable_search_query_and_cancels_on_close() {
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let backend = Arc::new(StubSpeechBackend::default());
    set_platform_speech(Some(Arc::clone(&backend) as _));
    let _guard = SpeechGuard;

    let time = Rc::new(coroflow::TestScheduler::new());
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render_with_scheduler(
        snap,
        move |cmd| sink.borrow_mut().push(cmd),
        Some(Rc::clone(&time)),
    );
    robot.set_viewport(480, 800);
    time.run_current();
    robot.wait_for_motion();

    // Open chat list search -> trailing microphone dictation button appears.
    assert!(robot.find_by_tag("open-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("search-dictation-btn").assert_exists();

    // Start voice dictation and stream live partial + final transcripts.
    assert!(robot.find_by_tag("search-dictation-btn").click());
    time.run_current();
    robot.wait_for_motion();
    {
        let starts = backend
            .starts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(starts.len(), 1);
        assert_eq!(starts[0].prompt.as_deref(), Some("Search chats"));
    }

    publish_speech_event(SpeechEvent::PartialTranscript("leet".into()));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("leet").assert_exists();

    // Tapping Stop asks the recognizer to finalize and still accepts the trailing FinalTranscript.
    assert!(robot.find_by_tag("search-dictation-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert_eq!(backend.stops.load(Ordering::Acquire), 1);

    publish_speech_event(SpeechEvent::FinalTranscript("leetcode".into()));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("leetcode").assert_exists();
    // Transcript stays editable after recognition ends (clear button replaces mic).
    robot.find_by_tag("clear-search").assert_exists();

    // Search debounce dispatches global search for the dictated transcript.
    time.advance_time_by(std::time::Duration::from_millis(300));
    robot.wait_for_motion();
    assert!(
        commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::Search(q) if q == "leetcode")),
        "dictated search query must trigger global search"
    );

    // Clear query, restart dictation, and verify closing search cancels recognition cleanly.
    assert!(robot.find_by_tag("clear-search").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("search-dictation-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("close-search-btn").click());
    time.run_current();
    robot.wait_for_motion();
    assert!(
        backend.cancels.load(Ordering::Acquire) >= 1,
        "closing search while dictating must cancel speech recognition"
    );
}

fn with_voice_search(
    run: impl FnOnce(
        &mut support::Robot,
        &coroflow::TestScheduler,
        &StubSpeechBackend,
        &RefCell<Vec<String>>,
    ),
) {
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let backend = Arc::new(StubSpeechBackend::default());
    set_platform_speech(Some(Arc::clone(&backend) as _));
    let _guard = SpeechGuard;
    let time = Rc::new(coroflow::TestScheduler::new());
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let mut snap = conversation();
    snap.active_chat = None;
    let mut robot = render_with_scheduler(
        snap,
        move |cmd| {
            if let ClientCommand::Search(text) = cmd {
                sink.borrow_mut().push(text);
            }
        },
        Some(Rc::clone(&time)),
    );
    robot.shell_mut().set_semantics_enabled(true);
    robot.set_viewport(320, 568);
    robot.shell_mut().set_font_scale(1.3);
    time.run_current();
    robot.wait_for_motion();
    use cranpose::prelude::{Key, KeyEvent, Modifiers};
    assert!(
        robot
            .shell_mut()
            .on_key_event(&KeyEvent::key_down_with_modifiers(
                Key::K,
                "",
                Modifiers::COMMAND
            ))
    );
    robot.shell_mut().on_key_event(&KeyEvent::key_up(Key::K));
    // The app bus posts the request before the list collects the new search route.
    time.run_current();
    robot.wait_for_motion();
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_tag("dialog-search-input").assert_exists();
    run(&mut robot, &time, &backend, &requests);
}

#[test]
fn search_closes_back_to_a_keyboard_operable_search_button() {
    use cranpose::prelude::Key;
    with_voice_search(|robot, time, _, _| {
        key(robot, Key::Escape);
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_tag("open-search-btn").assert_exists();
        assert!(!robot.find_by_tag("search-dictation-btn").exists());
        key(robot, Key::Enter);
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_tag("dialog-search-input").assert_exists();
        assert!(robot.shell_mut().on_paste("back in search"));
    });
}

#[test]
fn changing_accounts_closes_dictation_and_rejects_the_previous_search_before_recomposition() {
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let backend = Arc::new(StubSpeechBackend::default());
    set_platform_speech(Some(Arc::clone(&backend) as _));
    let _guard = SpeechGuard;
    let time = Rc::new(coroflow::TestScheduler::new());
    let mut snap = conversation();
    snap.active_chat = None;
    let first = crangram_client::AccountKey::new(Environment::Production, 9);
    let second = crangram_client::AccountKey::new(Environment::Test, 9);
    snap.accounts.active_account = Some(first);
    let snapshots = MutableStateFlow::new(snap.clone());
    let requests = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&requests);
    let commands = PreviewCommands::new(move |cmd| {
        if let ClientCommand::Search(text) = cmd
            && !text.is_empty()
        {
            sink.borrow_mut().push(text);
        }
    })
    .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, Some(Rc::clone(&time)));
    time.run_current();
    robot.wait_for_motion();
    assert!(robot.find_by_tag("open-search-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("search-dictation-btn").click());
    time.run_current();
    let old = SpeechSession::current().expect("first account is listening");
    old.publish(SpeechEvent::PartialTranscript("private speech".into()));
    time.run_current();
    robot.wait_for_motion();
    robot.find_by_text("private speech").assert_exists();

    snap.accounts.active_account = Some(second);
    snapshots.set(snap.clone());
    time.run_current();
    robot.wait_for_motion();
    assert!(!old.is_current());
    assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
    old.publish(SpeechEvent::FinalTranscript("private speech".into()));
    robot.find_by_tag("open-search-btn").assert_exists();
    assert!(robot.find_by_tag("open-search-btn").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("private text"));
    time.run_current();

    // Complete both changes before rendering the next frame. The debounced
    // command still belongs to the first visit to the second account.
    snap.accounts.active_account = Some(first);
    snapshots.set(snap.clone());
    time.run_current();
    snap.accounts.active_account = Some(second);
    snapshots.set(snap);
    time.run_current();
    time.advance_until_idle();
    robot.wait_for_motion();
    assert!(requests.borrow().is_empty());
    robot.find_by_tag("open-search-btn").assert_exists();
    assert!(robot.find_by_tag("open-search-btn").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("new search"));
    time.advance_until_idle();
    robot.wait_for_motion();
    assert_eq!(&*requests.borrow(), &["new search"]);
}

fn activate_speech_action(robot: &mut support::Robot, expected: &str) {
    let tree =
        cranpose_testing::placed_semantics_from_shell(robot.shell_mut()).expect("search screen");
    let nodes = tree.flatten();
    let action = nodes
        .iter()
        .find(|node| node.test_tag.as_deref() == Some("search-dictation-btn"))
        .expect("dictation control");
    assert_eq!(action.label.as_deref(), Some(expected));
    assert!(action.clickable && action.focusable && action.enabled && !action.hidden);
    let id = action.node_id;
    assert!(robot.shell_mut().accessibility_activate(id, None));
}

fn key(robot: &mut support::Robot, key: cranpose::prelude::Key) {
    use cranpose::prelude::KeyEvent;
    robot.shell_mut().on_key_event(&KeyEvent::key_down(key, ""));
    robot.shell_mut().on_key_event(&KeyEvent::key_up(key));
    robot.wait_for_motion();
}

#[test]
fn speech_dictation_announces_each_action_and_cancels_a_pending_result() {
    with_voice_search(|robot, time, backend, requests| {
        activate_speech_action(robot, "Voice search");
        time.run_current();
        robot.wait_for_motion();
        publish_speech_event(SpeechEvent::PartialTranscript("river".into()));
        time.run_current();
        robot.wait_for_motion();
        activate_speech_action(robot, "Stop voice search");
        time.run_current();
        robot.wait_for_motion();
        activate_speech_action(robot, "Cancel voice search");
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        publish_speech_event(SpeechEvent::FinalTranscript("late result".into()));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.find_by_tag("search-dictation-btn").assert_exists();
        assert!(requests.borrow().iter().all(String::is_empty));
        assert!(robot.shell_mut().on_paste("lake"));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("lake").assert_exists();
    });
}

#[test]
fn restarting_voice_search_rejects_the_previous_permission_answer_and_transcript() {
    with_voice_search(|robot, time, _, requests| {
        start_voice_search_from_keyboard(robot, time);
        let previous = SpeechSession::current().expect("voice search request");
        key(robot, cranpose::prelude::Key::Escape);
        time.run_current();
        robot.wait_for_motion();
        assert!(!previous.is_current());
        activate_speech_action(robot, "Voice search");
        time.run_current();
        robot.wait_for_motion();
        let current = SpeechSession::current().expect("new request");

        previous.publish(SpeechEvent::FinalTranscript("discard this".into()));
        previous.publish(SpeechEvent::Ended);
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("Listening…").assert_exists();
        current.publish(SpeechEvent::FinalTranscript("fresh query".into()));
        current.publish(SpeechEvent::Ended);
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.find_by_text("fresh query").assert_exists();
        assert!(
            requests
                .borrow()
                .iter()
                .all(|text| text.is_empty() || text == "fresh query")
        );
    });
}

#[test]
fn a_speech_permission_failure_with_a_working_microphone_explains_which_access_is_missing() {
    with_voice_search(|robot, time, backend, _| {
        *backend.start_failure.lock().expect("authorization error") =
            Some(SpeechError::PermissionDenied);
        start_voice_search_from_keyboard(robot, time);
        robot
            .find_by_text("Allow speech recognition in system settings")
            .assert_exists();
    });
}

#[test]
fn speech_dictation_escape_cancels_before_a_late_transcript_can_restart_search() {
    use cranpose::prelude::Key;
    with_voice_search(|robot, time, backend, requests| {
        assert!(robot.find_by_tag("search-dictation-btn").click());
        time.run_current();
        publish_speech_event(SpeechEvent::PartialTranscript("valley".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("valley").assert_exists();
        time.advance_until_idle();
        assert!(
            requests.borrow().iter().all(String::is_empty),
            "a provisional word escaped the field"
        );
        assert!(robot.find_by_tag("dialog-search-input").click());
        key(robot, Key::Escape);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        publish_speech_event(SpeechEvent::FinalTranscript("late result".into()));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.find_by_tag("dialog-search-input").assert_exists();
        assert!(!robot.find_by_tag("clear-search").exists());
        assert!(requests.borrow().iter().all(String::is_empty));
    });
}

fn start_voice_search_from_keyboard(robot: &mut support::Robot, time: &coroflow::TestScheduler) {
    use cranpose::prelude::Key;
    key(robot, Key::Tab);
    key(robot, Key::Enter);
    time.run_current();
    robot.wait_for_motion();
}

#[test]
fn speech_dictation_works_from_the_keyboard_without_submitting_a_result() {
    use cranpose::prelude::Key;
    with_voice_search(|robot, time, backend, _| {
        start_voice_search_from_keyboard(robot, time);
        assert_eq!(backend.starts.lock().expect("speech requests").len(), 1);
        publish_speech_event(SpeechEvent::PartialTranscript("Chat".into()));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_motion();
        robot.find_by_tag("search-dictation-btn").assert_exists();
        key(robot, Key::Enter);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.stops.load(Ordering::Acquire), 1);
        key(robot, Key::Escape);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        robot.find_by_tag("dialog-search-input").assert_exists();
    });
}

#[test]
fn finishing_voice_search_keeps_the_transcript_editable_from_the_keyboard() {
    with_voice_search(|robot, time, _, _| {
        start_voice_search_from_keyboard(robot, time);
        publish_speech_event(SpeechEvent::FinalTranscript("river".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("river").assert_exists();
        assert!(
            robot.shell_mut().on_paste("s"),
            "the completed transcript needs keyboard focus"
        );
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("rivers").assert_exists();
    });
}

#[test]
fn speech_dictation_allows_typing_after_a_recognizer_error_or_stop() {
    for event in [
        SpeechEvent::Error(SpeechError::NoSpeech),
        SpeechEvent::Ended,
    ] {
        with_voice_search(|robot, time, _, _| {
            start_voice_search_from_keyboard(robot, time);
            publish_speech_event(event);
            time.run_current();
            robot.wait_for_motion();
            assert!(robot.shell_mut().on_paste("north"));
            time.run_current();
            robot.wait_for_motion();
            robot.find_by_text("north").assert_exists();
        });
    }
}

#[test]
fn speech_dictation_accepts_a_new_query_after_clearing_the_transcript() {
    use cranpose::prelude::Key;
    with_voice_search(|robot, time, _, _| {
        start_voice_search_from_keyboard(robot, time);
        publish_speech_event(SpeechEvent::FinalTranscript("river".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_tag("clear-search").assert_exists();
        key(robot, Key::Tab);
        key(robot, Key::Enter);
        time.run_current();
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("clear-search").exists());
        assert!(
            robot.shell_mut().on_paste("coast"),
            "Clear should return typing to search"
        );
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("coast").assert_exists();
    });
}

#[test]
fn speech_dictation_respects_keyboard_focus_outside_the_field() {
    use cranpose::prelude::Key;
    with_voice_search(|robot, time, _, _| {
        start_voice_search_from_keyboard(robot, time);
        key(robot, Key::Tab);
        publish_speech_event(SpeechEvent::FinalTranscript("river".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("river").assert_exists();
        assert!(!robot.shell_mut().on_paste("s"));
        key(robot, Key::Enter);
        time.run_current();
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("dialog-search-input").exists());
    });
}

#[test]
fn escape_from_the_voice_button_returns_typing_to_search() {
    use cranpose::prelude::{Key, KeyEvent};
    with_voice_search(|robot, time, backend, requests| {
        start_voice_search_from_keyboard(robot, time);
        key(robot, Key::Escape);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);

        let keyboard = robot.shell_mut();
        assert!(
            keyboard.on_key_event(&KeyEvent::key_down(Key::R, "r")),
            "typing needs the search field after Escape"
        );
        keyboard.on_key_event(&KeyEvent::key_up(Key::R));
        assert!(keyboard.on_paste("iver"));
        publish_speech_event(SpeechEvent::FinalTranscript("obsolete".into()));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.wait_for_motion();
        robot.find_by_text("river").assert_exists();
        assert!(requests.borrow().iter().any(|query| query == "river"));
    });
}

#[test]
fn speech_dictation_manual_edits_survive_late_recognition_results() {
    with_voice_search(|robot, time, backend, requests| {
        assert!(robot.find_by_tag("search-dictation-btn").click());
        time.run_current();
        publish_speech_event(SpeechEvent::PartialTranscript("city".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("city").assert_exists();
        assert!(robot.find_by_tag("dialog-search-input").click());
        assert!(robot.shell_mut().on_paste(" park"));
        publish_speech_event(SpeechEvent::FinalTranscript("stale".into()));
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        robot.find_by_tag("clear-search").assert_exists();
        assert_eq!(&*requests.borrow(), &["city park"]);
    });
}

#[derive(Default)]
struct MicrophonePrompt {
    permission: Mutex<Option<cranpose_services::MicrophonePermission>>,
    requests: AtomicUsize,
    settings: AtomicUsize,
}

impl MicrophonePrompt {
    fn answer(&self, permission: cranpose_services::MicrophonePermission) {
        *self.permission.lock().expect("permission") = Some(permission);
        cranpose_services::publish_microphone_permission();
    }
}

impl cranpose_services::MicrophoneAccess for MicrophonePrompt {
    fn permission(&self) -> cranpose_services::MicrophonePermission {
        self.permission
            .lock()
            .expect("permission")
            .unwrap_or(cranpose_services::MicrophonePermission::NotAsked)
    }

    fn request(&self) {
        self.requests.fetch_add(1, Ordering::AcqRel);
    }

    fn open_settings(&self) {
        self.settings.fetch_add(1, Ordering::AcqRel);
    }
}

fn microphone_prompt(robot: &mut support::Robot) -> Arc<MicrophonePrompt> {
    let mic = Arc::new(MicrophonePrompt::default());
    cranpose_services::set_platform_microphone_access(Some(Arc::clone(&mic) as _));
    robot.wait_for_motion();
    mic
}

#[test]
fn private_call_unmute_waits_for_consent_and_targets_the_original_call() {
    use cranpose_services::MicrophonePermission;
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = SpeechGuard;
    let previous = cranpose_services::current_lifecycle_state();
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let mut active = call::incoming();
    active.state = CallState::Active;
    active.muted = true;
    let visit = active.visit;
    let mut snap = conversation();
    snap.active_call = Some(active);
    let unmuted = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&unmuted);
    let mut robot = render(snap, move |command| {
        if let ClientCommand::SetCallMuted {
            visit,
            state: cranpose_services::CallMuteState::Unmuted,
        } = command
        {
            sink.borrow_mut().push(visit);
        }
    });
    robot.set_viewport(320, 844);
    let mic = microphone_prompt(&mut robot);
    assert!(robot.find_by_tag("call-mute-btn").click());
    robot.wait_for_motion();
    assert_eq!(mic.requests.load(Ordering::Acquire), 1);
    assert!(unmuted.borrow().is_empty());
    mic.answer(MicrophonePermission::Granted);
    robot.wait_for_motion();
    assert_eq!(&*unmuted.borrow(), &[visit]);
    drop(robot);
    dispatch_lifecycle_state(previous);
}

#[test]
fn composer_requests_the_microphone_before_recording_and_requires_a_new_tap_after_settings() {
    use cranpose_services::MicrophonePermission;
    let _serial = SPEECH_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _guard = SpeechGuard;
    let previous = cranpose_services::current_lifecycle_state();
    dispatch_lifecycle_state(LifecycleState::Resumed);
    let starts = Rc::new(RefCell::new(0));
    let count = Rc::clone(&starts);
    let mut robot = render(conversation(), move |command| {
        if matches!(command, ClientCommand::StartVoiceRecording) {
            *count.borrow_mut() += 1;
        }
    });
    robot.set_viewport(390, 844);
    let mic = microphone_prompt(&mut robot);
    for answer in [MicrophonePermission::Denied, MicrophonePermission::Blocked] {
        assert!(robot.find_by_tag("composer-mic-btn").click());
        robot.wait_for_motion();
        mic.answer(answer);
        robot.wait_for_motion();
    }
    assert_eq!(mic.requests.load(Ordering::Acquire), 2);
    assert!(robot.find_by_tag("composer-mic-btn").click());
    robot.wait_for_motion();
    assert_eq!(mic.settings.load(Ordering::Acquire), 1);
    mic.answer(MicrophonePermission::Granted);
    robot.wait_for_motion();
    assert_eq!(*starts.borrow(), 0);
    assert!(robot.find_by_tag("composer-mic-btn").click());
    robot.wait_for_motion();
    assert_eq!(*starts.borrow(), 1);
    drop(robot);
    dispatch_lifecycle_state(previous);
}

#[test]
fn dismissing_the_microphone_prompt_keeps_retry_and_settings_separate() {
    use cranpose_services::MicrophonePermission;
    with_voice_search(|robot, time, backend, requests| {
        let mic = microphone_prompt(robot);
        start_voice_search_from_keyboard(robot, time);
        mic.answer(MicrophonePermission::NotAsked);
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("Voice search cancelled").assert_exists();
        robot
            .find_by_tag("search-microphone-settings")
            .assert_exists();
        assert_eq!(mic.settings.load(Ordering::Acquire), 0);

        // The next activation retries the prompt without launching Settings.
        activate_speech_action(robot, "Voice search");
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(mic.requests.load(Ordering::Acquire), 2);
        assert!(!robot.find_by_tag("search-microphone-settings").exists());
        mic.answer(MicrophonePermission::NotAsked);
        time.run_current();
        robot.wait_for_motion();
        assert!(robot.find_by_tag("search-microphone-settings").click());
        robot.wait_for_motion();
        assert_eq!(mic.settings.load(Ordering::Acquire), 1);
        mic.answer(MicrophonePermission::Granted);
        time.run_current();
        robot.wait_for_motion();
        assert!(requests.borrow().iter().all(String::is_empty));
        assert!(backend.starts.lock().expect("starts").is_empty());
        assert!(!robot.find_by_tag("search-speech-status").exists());
        activate_speech_action(robot, "Voice search");
        assert_eq!(backend.starts.lock().expect("starts").len(), 1);
    });
}

#[test]
fn repeated_microphone_denials_release_the_voice_button_and_restore_typing() {
    use cranpose_services::MicrophonePermission;
    with_voice_search(|robot, time, backend, _| {
        let mic = microphone_prompt(robot);
        for attempt in 1..=2 {
            start_voice_search_from_keyboard(robot, time);
            assert_eq!(mic.requests.load(Ordering::Acquire), attempt);
            mic.answer(MicrophonePermission::Denied);
            time.run_current();
            robot.wait_for_motion();
        }
        assert!(backend.starts.lock().expect("starts").is_empty());
        assert!(robot.shell_mut().on_paste("coast"));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("coast").assert_exists();
        robot.find_by_tag("clear-search").assert_exists();
    });
}

#[test]
fn failed_voice_commands_restore_typing_without_waiting_for_an_event() {
    with_voice_search(|robot, time, backend, _| {
        *backend.start_failure.lock().expect("start failure") = Some(SpeechError::Busy);
        start_voice_search_from_keyboard(robot, time);
        robot.find_by_text("Voice search busy").assert_exists();
        start_voice_search_from_keyboard(robot, time);
        robot.find_by_text("Listening…").assert_exists();
        assert_eq!(backend.starts.lock().expect("starts").len(), 2);
        *backend.stop_failure.lock().expect("stop failure") = Some(SpeechError::NoSpeech);
        key(robot, cranpose::prelude::Key::Enter);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        robot.find_by_text("No speech detected").assert_exists();
        assert!(robot.shell_mut().on_paste("north"));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("north").assert_exists();
    });
}

#[test]
fn a_pause_discards_provisional_speech_even_if_the_final_result_arrives_before_the_next_frame() {
    with_voice_search(|robot, time, backend, requests| {
        let previous = cranpose_services::current_lifecycle_state();
        dispatch_lifecycle_state(LifecycleState::Resumed);
        time.run_current();
        start_voice_search_from_keyboard(robot, time);
        publish_speech_event(SpeechEvent::PartialTranscript("unfinished".into()));
        time.run_current();
        robot.wait_for_motion();
        robot.find_by_text("unfinished").assert_exists();
        dispatch_lifecycle_state(LifecycleState::Paused);
        publish_speech_event(SpeechEvent::FinalTranscript("late result".into()));
        dispatch_lifecycle_state(LifecycleState::Resumed);
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        dispatch_lifecycle_state(previous);
        assert_eq!(backend.cancels.load(Ordering::Acquire), 1);
        assert!(requests.borrow().iter().all(String::is_empty));
        assert!(!robot.find_by_tag("clear-search").exists());
        robot.find_by_tag("search-dictation-btn").assert_exists();
    });
}

#[test]
fn a_failed_transcript_clears_the_preview_and_shows_a_safe_error() {
    with_voice_search(|robot, time, _, requests| {
        start_voice_search_from_keyboard(robot, time);
        publish_speech_event(SpeechEvent::PartialTranscript("working".into()));
        time.run_current();
        robot.wait_for_motion();
        publish_speech_event(SpeechEvent::Error(SpeechError::Failed(
            "provider details".into(),
        )));
        publish_speech_event(SpeechEvent::Ended);
        time.run_current();
        robot.wait_for_motion();
        time.advance_until_idle();
        robot.find_by_tag("search-speech-status").assert_exists();
        robot.find_by_text("Voice search failed").assert_exists();
        assert!(!robot.find_by_text("provider details").exists());
        assert!(!robot.find_by_text("working").exists());
        assert!(requests.borrow().iter().all(String::is_empty));
        assert!(robot.shell_mut().on_paste("new query"));
        time.run_current();
        robot.wait_for_motion();
        assert!(!robot.find_by_tag("search-speech-status").exists());
    });
}

#[test]
fn speech_dictation_starts_once_on_permission_and_ignores_a_repeat_notification() {
    use cranpose_services::MicrophonePermission;
    with_voice_search(|robot, time, backend, _| {
        let mic = microphone_prompt(robot);
        assert_eq!(mic.requests.load(Ordering::Acquire), 0);
        activate_speech_action(robot, "Voice search");
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(mic.requests.load(Ordering::Acquire), 1);
        assert!(backend.starts.lock().expect("starts").is_empty());
        mic.answer(MicrophonePermission::Granted);
        time.run_current();
        robot.wait_for_motion();
        mic.answer(MicrophonePermission::Granted);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(backend.starts.lock().expect("starts").len(), 1);
        activate_speech_action(robot, "Stop voice search");
    });
}

#[test]
fn speech_dictation_never_starts_after_cancelling_a_permission_request() {
    use cranpose_services::MicrophonePermission;
    with_voice_search(|robot, time, backend, _| {
        let mic = microphone_prompt(robot);
        activate_speech_action(robot, "Voice search");
        time.run_current();
        robot.wait_for_motion();
        activate_speech_action(robot, "Cancel voice search");
        mic.answer(MicrophonePermission::Granted);
        time.run_current();
        robot.wait_for_motion();
        assert!(backend.starts.lock().expect("starts").is_empty());
        assert_eq!(backend.cancels.load(Ordering::Acquire), 0);
    });
}

#[test]
fn speech_dictation_keeps_recording_off_after_settings_until_an_explicit_start() {
    use cranpose_services::MicrophonePermission;
    with_voice_search(|robot, time, backend, _| {
        let mic = microphone_prompt(robot);
        activate_speech_action(robot, "Voice search");
        mic.answer(MicrophonePermission::Blocked);
        time.run_current();
        robot.wait_for_motion();
        assert_eq!(mic.settings.load(Ordering::Acquire), 0);
        activate_speech_action(robot, "Open microphone settings");
        assert_eq!(mic.settings.load(Ordering::Acquire), 1);
        mic.answer(MicrophonePermission::Granted);
        time.run_current();
        robot.wait_for_motion();
        assert!(backend.starts.lock().expect("starts").is_empty());
        activate_speech_action(robot, "Voice search");
        assert_eq!(backend.starts.lock().expect("starts").len(), 1);
    });
}

#[path = "support/profile_settings.rs"]
mod settings;
#[path = "support/settings.rs"]
mod settings_page;
use settings_page::tap_setting;

#[test]
fn business_pin_needs_an_explicit_location_request_and_a_separate_publication() {
    let _serial = LOCATION_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let provider = Arc::new(StubLocationProvider::new());
    set_platform_location(Arc::clone(&provider) as _);
    let _guard = LocationGuard;
    let mut snap = settings::settings_snapshot(crangram_client::ProfileMediaState::default());
    snap.self_extended_profile.loaded = true;
    let changes = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&changes);
    let mut robot = render(snap, move |cmd| {
        if let ClientCommand::UpdateBusinessAddress { address, .. } = cmd {
            sink.borrow_mut().push(address);
        }
    });
    support::open_settings(&mut robot);
    tap_setting(&mut robot, "settings-business-address");
    assert!(robot.find_by_tag("business-address-text").click());
    robot.wait_for_motion();
    assert!(robot.shell_mut().on_paste("Market"));
    robot.wait_for_motion();
    assert_eq!(provider.starts.load(Ordering::Acquire), 0);
    assert!(robot.find_by_tag("location-use-current-btn").click());
    robot.wait_for_motion();
    assert_eq!(provider.starts.load(Ordering::Acquire), 1);
    assert!(robot.find_by_text("Cancel location request").click());
    robot.wait_for_motion();
    assert_eq!(provider.stops.load(Ordering::Acquire), 1);
    assert!(robot.find_by_tag("location-use-current-btn").click());
    robot.wait_for_motion();
    publish_location(LocationReading {
        status: LocationStatus::Live,
        fix: Some(LocationFix {
            latitude: 45.125,
            longitude: -21.625,
            horizontal_accuracy_m: None,
            altitude_m: None,
            heading_deg: None,
            speed_mps: None,
            timestamp_ms: unix_time_ms(),
        }),
    });
    robot.wait_for_motion();
    assert_eq!(provider.stops.load(Ordering::Acquire), 2);
    assert!(robot.find_by_tag("business-address-review").click());
    robot.wait_for_motion();
    assert!(changes.borrow().is_empty());
    assert!(robot.find_by_tag("business-address-confirm").click());
    robot.wait_for_motion();
    let saved = changes.borrow();
    let [Some(place)] = saved.as_slice() else {
        panic!("expected one reviewed address")
    };
    assert_eq!(place.address(), "Market");
    assert_eq!(
        place.pin().expect("reviewed pin").degrees(),
        (45.125, -21.625)
    );
}
