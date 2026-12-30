//! End-to-end headless UI test for scanning a live NV12 camera QR code (`README.md:113`) via
//! Cranpose's `rememberCameraQrCodes` service and approving login through `AcceptLoginToken`,
//! plus manual `tg://login?token=` fallback.

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use crangram_client::{AccountProfile, ClientCommand};
use cranpose_services::{CameraFrame, FrameFormat, QrMatrix, publish_camera_frame};
use scroll::scroll_to;
use support::{conversation, render};

fn nv12_qr_frame(payload: &str, sequence: u64) -> CameraFrame {
    let matrix = QrMatrix::encode(payload.as_bytes()).expect("encode QR matrix");
    let scale = 4usize;
    let quiet = 4usize;
    let side = (matrix.size() + quiet * 2) * scale;
    let padded = if side.is_multiple_of(2) {
        side
    } else {
        side + 1
    };
    let mut bytes = vec![255u8; padded * padded];
    for my in 0..matrix.size() {
        for mx in 0..matrix.size() {
            if !matrix.is_dark(mx, my) {
                continue;
            }
            let oy = (my + quiet) * scale;
            let ox = (mx + quiet) * scale;
            for dy in 0..scale {
                for dx in 0..scale {
                    bytes[(oy + dy) * padded + (ox + dx)] = 0;
                }
            }
        }
    }
    bytes.resize(padded * padded + (padded * padded) / 2, 128);
    CameraFrame::new(
        padded as u32,
        padded as u32,
        FrameFormat::Nv12,
        90,
        sequence,
        bytes,
    )
    .expect("valid nv12 frame")
}

#[test]
fn settings_qr_scanner_decodes_live_nv12_camera_frame_and_approves_login_token() {
    let mut snap = conversation();
    snap.active_chat = None;
    snap.profile = Some(AccountProfile {
        user_id: 5,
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

    let commands = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&commands);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    // 1. Open Settings -> Active Sessions -> Link Desktop Device (Scan QR).
    assert!(robot.find_by_tag("open-settings-btn").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-sessions-toggle", 700.0);
    assert!(robot.find_by_tag("settings-sessions-toggle").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "settings-link-device-qr-btn", 700.0);
    assert!(robot.find_by_tag("settings-link-device-qr-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("qr-login-scanner-dialog").assert_exists();
    robot.find_by_tag("qr-scanner-viewfinder").assert_exists();

    // 2. Non-Telegram QR in a live NV12 camera frame reports an error and dispatches nothing.
    publish_camera_frame(nv12_qr_frame("https://example.com/not-telegram", 101));
    robot.wait_for_motion();
    robot.find_by_tag("qr-scanner-error").assert_exists();
    assert!(!robot.find_by_tag("qr-scanner-detected-card").exists());
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::AcceptLoginToken(_)))
    );

    // 3. Valid Telegram login QR in a live rotated NV12 camera frame decodes via Cranpose
    //    rememberCameraQrCodes and requires explicit confirmation before approving.
    let login_uri = "tg://login?token=AQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA";
    publish_camera_frame(nv12_qr_frame(login_uri, 102));
    robot.wait_for_motion();
    robot
        .find_by_tag("qr-scanner-detected-card")
        .assert_exists();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::AcceptLoginToken(_)))
    );

    assert!(robot.find_by_tag("qr-scanner-confirm-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("qr-login-scanner-dialog").exists());
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::AcceptLoginToken(uri) if uri == login_uri
    )));

    // 4. Manual paste fallback works cleanly without camera frames.
    commands.borrow_mut().clear();
    scroll_to(&mut robot, "settings-link-device-qr-btn", 700.0);
    assert!(robot.find_by_tag("settings-link-device-qr-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("qr-login-scanner-dialog").assert_exists();
    let manual_uri = "tg://login?token=AAECAwQFBgcICQoLDA0ODxAREhMUFRYX";
    assert!(robot.find_by_tag("qr-scanner-manual-input").click());
    assert!(robot.shell_mut().on_paste(manual_uri));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("qr-scanner-approve-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("qr-login-scanner-dialog").exists());
    assert!(commands.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::AcceptLoginToken(uri) if uri == manual_uri
    )));
}
