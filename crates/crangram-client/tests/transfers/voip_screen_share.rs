//! Integration test for 1:1 private call screen sharing backed by Cranpose's
//! `cranpose_services::screen_capture` streaming API (`README.md:858`).

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use crangram_client::ClientCommand;
use crangram_tl::{
    TlDeserialize, TlSerialize,
    api::{
        enums,
        functions::{
            messages::GetDhConfig,
            phone::{AcceptCall, DiscardCall, GetCallConfig, ReceivedCall, RequestCall},
        },
        types,
    },
};
use crangram_voip::protocol::CallMedia;
use cranpose_services::{
    CallMuteState, CallUiBackend, CallUiDescriptor, CallUiEndReason, CallUiError, CallUiEvent,
    CallUiMedia, FrameFormat, ScreenCapture, ScreenCaptureConfig, ScreenCaptureError,
    ScreenCaptureState, ScreenFrame, clear_platform_screen_capture, publish_screen_frame,
    set_platform_call_ui, set_platform_screen_capture,
};

use super::support::{Reply, SignedIn};

struct StubScreenCapture {
    starts: AtomicUsize,
    stops: AtomicUsize,
}

impl StubScreenCapture {
    fn new() -> Self {
        Self {
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
        }
    }
}

impl ScreenCapture for StubScreenCapture {
    fn state(&self) -> ScreenCaptureState {
        if self.starts.load(Ordering::Acquire) > self.stops.load(Ordering::Acquire) {
            ScreenCaptureState::Streaming
        } else {
            ScreenCaptureState::Idle
        }
    }

    fn take_screenshot(&self, _config: ScreenCaptureConfig) -> Result<(), ScreenCaptureError> {
        Err(ScreenCaptureError::Unsupported)
    }

    fn supports_stream(&self) -> bool {
        true
    }

    fn start_stream(&self, _config: ScreenCaptureConfig) -> Result<(), ScreenCaptureError> {
        self.starts.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn stop_stream(&self) -> Result<(), ScreenCaptureError> {
        self.stops.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
}

struct ScreenCaptureGuard;
impl Drop for ScreenCaptureGuard {
    fn drop(&mut self) {
        clear_platform_screen_capture();
    }
}

fn dh_config_bytes() -> Vec<u8> {
    const DH_PRIME: [u8; 256] = [
        0xC7, 0x1C, 0xAE, 0xB9, 0xC6, 0xB1, 0xC9, 0x04, 0x8E, 0x6C, 0x52, 0x2F, 0x70, 0xF1, 0x3F,
        0x73, 0x98, 0x0D, 0x40, 0x23, 0x8E, 0x3E, 0x21, 0xC1, 0x49, 0x34, 0xD0, 0x37, 0x56, 0x3D,
        0x93, 0x0F, 0x48, 0x19, 0x8A, 0x0A, 0xA7, 0xC1, 0x40, 0x58, 0x22, 0x94, 0x93, 0xD2, 0x25,
        0x30, 0xF4, 0xDB, 0xFA, 0x33, 0x6F, 0x6E, 0x0A, 0xC9, 0x25, 0x13, 0x95, 0x43, 0xAE, 0xD4,
        0x4C, 0xCE, 0x7C, 0x37, 0x20, 0xFD, 0x51, 0xF6, 0x94, 0x58, 0x70, 0x5A, 0xC6, 0x8C, 0xD4,
        0xFE, 0x6B, 0x6B, 0x13, 0xAB, 0xDC, 0x97, 0x46, 0x51, 0x29, 0x69, 0x32, 0x84, 0x54, 0xF1,
        0x8F, 0xAF, 0x8C, 0x59, 0x5F, 0x64, 0x24, 0x77, 0xFE, 0x96, 0xBB, 0x2A, 0x94, 0x1D, 0x5B,
        0xCD, 0x1D, 0x4A, 0xC8, 0xCC, 0x49, 0x88, 0x07, 0x08, 0xFA, 0x9B, 0x37, 0x8E, 0x3C, 0x4F,
        0x3A, 0x90, 0x60, 0xBE, 0xE6, 0x7C, 0xF9, 0xA4, 0xA4, 0xA6, 0x95, 0x81, 0x10, 0x51, 0x90,
        0x7E, 0x16, 0x27, 0x53, 0xB5, 0x6B, 0x0F, 0x6B, 0x41, 0x0D, 0xBA, 0x74, 0xD8, 0xA8, 0x4B,
        0x2A, 0x14, 0xB3, 0x14, 0x4E, 0x0E, 0xF1, 0x28, 0x47, 0x54, 0xFD, 0x17, 0xED, 0x95, 0x0D,
        0x59, 0x65, 0xB4, 0xB9, 0xDD, 0x46, 0x58, 0x2D, 0xB1, 0x17, 0x8D, 0x16, 0x9C, 0x6B, 0xC4,
        0x65, 0xB0, 0xD6, 0xFF, 0x9C, 0xA3, 0x92, 0x8F, 0xEF, 0x5B, 0x9A, 0xE4, 0xE4, 0x18, 0xFC,
        0x15, 0xE8, 0x3E, 0xBE, 0xA0, 0xF8, 0x7F, 0xA9, 0xFF, 0x5E, 0xED, 0x70, 0x05, 0x0D, 0xED,
        0x28, 0x49, 0xF4, 0x7B, 0xF9, 0x59, 0xD9, 0x56, 0x85, 0x0C, 0xE9, 0x29, 0x85, 0x1F, 0x0D,
        0x81, 0x15, 0xF6, 0x35, 0xB1, 0x05, 0xEE, 0x2E, 0x4E, 0x15, 0xD0, 0x4B, 0x24, 0x54, 0xBF,
        0x6F, 0x4F, 0xAD, 0xF0, 0x34, 0xB1, 0x04, 0x03, 0x11, 0x9C, 0xD8, 0xE3, 0xB9, 0x2F, 0xCC,
        0x5B,
    ];
    enums::messages::DhConfig::DhConfig(Box::new(types::messages::DhConfig {
        g: 3,
        p: DH_PRIME.to_vec(),
        version: 1,
        random: vec![0x42; 256],
    }))
    .to_bytes()
}

#[test]
fn private_call_screen_share_starts_streams_toggles_and_stops_on_hangup() {
    let backend = Arc::new(StubScreenCapture::new());
    let mut s = SignedIn::new(|query| {
        if GetCallConfig::from_bytes(query).is_ok() {
            return Reply::Result(types::DataJson { data: "{}".into() }.to_bytes());
        }
        if GetDhConfig::from_bytes(query).is_ok() {
            return Reply::Result(dh_config_bytes());
        }
        if RequestCall::from_bytes(query).is_ok() {
            let waiting = enums::PhoneCall::Waiting(Box::new(types::PhoneCallWaiting {
                video: true,
                id: 901,
                access_hash: 77,
                date: 1_770_000_000,
                admin_id: 5,
                participant_id: 42,
                protocol: types::PhoneCallProtocol {
                    udp_p2p: true,
                    udp_reflector: true,
                    min_layer: 65,
                    max_layer: 92,
                    library_versions: vec!["5.0.0".into()],
                },
                receive_date: None,
            }));
            let resp = types::phone::PhoneCall {
                phone_call: waiting,
                users: Vec::new(),
            };
            return Reply::Result(resp.to_bytes());
        }
        if DiscardCall::from_bytes(query).is_ok() {
            let updates = enums::Updates::Updates(Box::new(types::Updates {
                updates: Vec::new(),
                users: Vec::new(),
                chats: Vec::new(),
                date: 1_770_000_010,
                seq: 0,
            }));
            return Reply::Result(updates.to_bytes());
        }
        Reply::Silence
    });
    set_platform_screen_capture(Arc::clone(&backend) as _);
    let _guard = ScreenCaptureGuard;

    s.client.dispatch(ClientCommand::StartCall {
        user_id: 42,
        access_hash: 99,
        peer_name: "Alice".into(),
        media: CallMedia::Audio,
    });
    assert!(s.tick_until(|c| c.snapshot_ref().active_call.is_some()));

    // Toggle screen sharing ON.
    s.client.dispatch(ClientCommand::ToggleCallScreenShare);
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| call.local_screen_share_active && call.local_video_active)
    }));
    assert_eq!(backend.starts.load(Ordering::Acquire), 1);
    assert_eq!(backend.stops.load(Ordering::Acquire), 0);

    // Publish a synthetic screen frame and ensure ticking handles it cleanly.
    let frame = ScreenFrame::new(32, 32, FrameFormat::Rgba8, 1, 1000, vec![0x80; 32 * 32 * 4])
        .expect("valid screen frame");
    publish_screen_frame(frame);
    s.client.tick();

    // Toggle screen sharing OFF.
    s.client.dispatch(ClientCommand::ToggleCallScreenShare);
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| !call.local_screen_share_active && !call.local_video_active)
    }));
    assert_eq!(backend.stops.load(Ordering::Acquire), 1);

    // Toggle screen sharing ON again, then hang up -> stream must stop automatically.
    s.client.dispatch(ClientCommand::ToggleCallScreenShare);
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| call.local_screen_share_active)
    }));
    assert_eq!(backend.starts.load(Ordering::Acquire), 2);

    s.client.dispatch(ClientCommand::HangupCall);
    assert!(s.tick_until(|_| backend.stops.load(Ordering::Acquire) == 2));
}

#[derive(Default)]
struct RecordingCallUiBackend {
    incoming: Mutex<Vec<CallUiDescriptor>>,
    outgoing: Mutex<Vec<CallUiDescriptor>>,
    connected: Mutex<Vec<u64>>,
    muted: Mutex<Vec<(u64, CallMuteState)>>,
    ended: Mutex<Vec<(u64, CallUiEndReason)>>,
}

impl CallUiBackend for RecordingCallUiBackend {
    fn report_incoming_call(&self, call: &CallUiDescriptor) -> Result<(), CallUiError> {
        self.incoming
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(call.clone());
        Ok(())
    }

    fn report_outgoing_call(&self, call: &CallUiDescriptor) -> Result<(), CallUiError> {
        self.outgoing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(call.clone());
        Ok(())
    }

    fn report_call_connected(&self, call_id: u64) -> Result<(), CallUiError> {
        self.connected
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(call_id);
        Ok(())
    }

    fn report_call_ended(&self, call_id: u64, reason: CallUiEndReason) -> Result<(), CallUiError> {
        self.ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((call_id, reason));
        Ok(())
    }

    fn set_call_muted(&self, call_id: u64, state: CallMuteState) -> Result<(), CallUiError> {
        self.muted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((call_id, state));
        Ok(())
    }
}

struct CallUiGuard;
impl Drop for CallUiGuard {
    fn drop(&mut self) {
        set_platform_call_ui(None);
    }
}

#[test]
fn native_call_ui_reports_incoming_call_and_applies_os_actions() {
    let backend = Arc::new(RecordingCallUiBackend::default());
    let accepted = Arc::new(AtomicUsize::new(0));
    let accepted_rpc = Arc::clone(&accepted);
    let discarded = Arc::new(AtomicUsize::new(0));
    let discarded_rpc = Arc::clone(&discarded);

    let mut s = SignedIn::new(move |query| {
        if GetCallConfig::from_bytes(query).is_ok() {
            return Reply::Result(types::DataJson { data: "{}".into() }.to_bytes());
        }
        if GetDhConfig::from_bytes(query).is_ok() {
            return Reply::Result(dh_config_bytes());
        }
        if ReceivedCall::from_bytes(query).is_ok() {
            return Reply::Result(true.to_bytes());
        }
        if AcceptCall::from_bytes(query).is_ok() {
            accepted_rpc.fetch_add(1, Ordering::AcqRel);
            return Reply::Result(
                types::phone::PhoneCall {
                    phone_call: enums::PhoneCall::Waiting(Box::new(types::PhoneCallWaiting {
                        video: true,
                        id: 4_242,
                        access_hash: 88,
                        date: 1_770_000_000,
                        admin_id: 42,
                        participant_id: 5,
                        protocol: types::PhoneCallProtocol {
                            udp_p2p: true,
                            udp_reflector: true,
                            min_layer: 65,
                            max_layer: 92,
                            library_versions: vec!["5.0.0".into()],
                        },
                        receive_date: None,
                    })),
                    users: Vec::new(),
                }
                .to_bytes(),
            );
        }
        if DiscardCall::from_bytes(query).is_ok() {
            discarded_rpc.fetch_add(1, Ordering::AcqRel);
            return Reply::Result(
                enums::Updates::Updates(Box::new(types::Updates {
                    updates: Vec::new(),
                    users: Vec::new(),
                    chats: Vec::new(),
                    date: 1_770_000_010,
                    seq: 0,
                }))
                .to_bytes(),
            );
        }
        Reply::Silence
    });
    set_platform_call_ui(Some(Arc::clone(&backend) as _));
    let _guard = CallUiGuard;

    // Deliver an incoming PhoneCallRequested update from Telegram.
    let incoming_update = enums::Updates::UpdateShort(types::UpdateShort {
        update: enums::Update::PhoneCall(types::UpdatePhoneCall {
            phone_call: enums::PhoneCall::Requested(Box::new(types::PhoneCallRequested {
                video: true,
                id: 4_242,
                access_hash: 88,
                date: 1_770_000_000,
                admin_id: 42,
                participant_id: 5,
                g_a_hash: vec![0xAA; 32],
                protocol: types::PhoneCallProtocol {
                    udp_p2p: true,
                    udp_reflector: true,
                    min_layer: 65,
                    max_layer: 92,
                    library_versions: vec!["5.0.0".into()],
                },
            })),
        }),
        date: 1_770_000_000,
    });
    s.deliver(incoming_update.to_bytes());
    assert!(s.tick_until(|c| c.snapshot_ref().active_call.is_some()));

    {
        let incoming = backend
            .incoming
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].call_id, 4_242);
        assert_eq!(incoming[0].media, CallUiMedia::Video);
    }

    // Stale OS event for a different call ID is ignored.
    s.client
        .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::End(9_999)));
    s.client.tick();
    assert!(s.client.snapshot_ref().active_call.is_some());

    // Answering from the native lock-screen sheet sends phone.acceptCall.
    s.client
        .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::Answer(4_242)));
    assert!(s.tick_until(|_| accepted.load(Ordering::Acquire) == 1));

    // OS mute toggle updates local call state without looping back to set_call_muted.
    s.client
        .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::SetMuted {
            call_id: 4_242,
            muted: true,
        }));
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| call.muted)
    }));
    assert!(
        backend
            .muted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "OS-originated mute must not echo back into set_call_muted"
    );

    // The OS may repeat a hold. Neither releasing it nor an old control may open the mic.
    for held in [true, true, false] {
        s.client
            .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::SetHeld {
                call_id: 4_242,
                held,
            }));
        s.client.tick();
        assert!(
            s.client
                .snapshot_ref()
                .active_call
                .as_ref()
                .is_some_and(|call| call.held == held && call.muted)
        );
    }
    s.client.dispatch(ClientCommand::SetCallMuted {
        visit: 9_999,
        state: CallMuteState::Unmuted,
    });
    s.client.tick();
    assert!(
        s.client
            .snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| call.muted)
    );

    // In-app mute toggle syncs the new state back to the OS call UI.
    s.client.dispatch(ClientCommand::ToggleCallMute);
    assert!(s.tick_until(|c| {
        c.snapshot_ref()
            .active_call
            .as_ref()
            .is_some_and(|call| !call.muted)
    }));
    assert_eq!(
        *backend
            .muted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![(4_242, CallMuteState::Unmuted)]
    );

    for held in [true, false] {
        s.client
            .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::SetHeld {
                call_id: 4_242,
                held,
            }));
        s.client.tick();
        assert!(
            s.client
                .snapshot_ref()
                .active_call
                .as_ref()
                .is_some_and(|call| call.held == held && call.muted == held)
        );
    }

    // Ending from the native call UI hangs up and dismisses the OS call screen.
    s.client
        .dispatch(ClientCommand::HandleCallUiEvent(CallUiEvent::End(4_242)));
    assert!(s.tick_until(|_| discarded.load(Ordering::Acquire) == 1));
    assert_eq!(
        *backend
            .ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        vec![(4_242, CallUiEndReason::LocalEnded)]
    );
}
