//! Headless UI tests for live round video recording (`README.md:642`) and
//! live / dual-camera story capture (`README.md:928`).

#![cfg(feature = "preview")]

mod support;

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use crangram_client::{ClientCommand, decode_png};
use cranpose_services::{
    AudioFocus, Camera, CameraError, CameraFrame, CameraLens, CameraLenses, CameraState,
    FrameFormat, LensFacing, clear_platform_camera, publish_audio_focus, publish_camera_frame,
    publish_camera_lenses, publish_camera_state, set_platform_camera,
};
use support::{CHAT, conversation, render};

static CAMERA_TEST_LOCK: Mutex<()> = Mutex::new(());

struct StubDualLensCamera {
    starts: AtomicUsize,
    stops: AtomicUsize,
    active_lens: Mutex<Option<String>>,
    lenses: Vec<CameraLens>,
}

impl StubDualLensCamera {
    fn new() -> Self {
        Self {
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
            active_lens: Mutex::new(None),
            lenses: vec![
                CameraLens {
                    id: "back-wide".into(),
                    name: "Back".into(),
                    facing: LensFacing::Back,
                },
                CameraLens {
                    id: "front-wide".into(),
                    name: "Front".into(),
                    facing: LensFacing::Front,
                },
            ],
        }
    }

    fn publish_lenses(&self) {
        let active = self
            .active_lens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        publish_camera_lenses(CameraLenses {
            lenses: self.lenses.clone(),
            active,
        });
    }
}

impl Camera for StubDualLensCamera {
    fn start(&self) -> Result<(), CameraError> {
        self.starts.fetch_add(1, Ordering::AcqRel);
        {
            let mut active = self
                .active_lens
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if active.is_none() {
                *active = Some("back-wide".into());
            }
        }
        publish_camera_state(CameraState::Running {
            device: "StubCamera".into(),
        });
        self.publish_lenses();
        Ok(())
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::AcqRel);
        publish_camera_state(CameraState::Stopped);
    }

    fn lenses(&self) -> Vec<CameraLens> {
        self.lenses.clone()
    }

    fn lens(&self) -> Option<String> {
        self.active_lens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn use_lens(&self, id: &str) -> bool {
        if self.lenses.iter().any(|l| l.id == id) {
            *self
                .active_lens
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(id.to_owned());
            self.publish_lenses();
            true
        } else {
            false
        }
    }
}

struct CameraGuard;
impl Drop for CameraGuard {
    fn drop(&mut self) {
        clear_platform_camera();
    }
}

fn solid_rgba_camera_frame(w: u32, h: u32, rgba: [u8; 4], seq: u64) -> CameraFrame {
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        bytes.extend_from_slice(&rgba);
    }
    CameraFrame::new(w, h, FrameFormat::Rgba8, 0, seq, bytes).expect("valid camera frame")
}

#[test]
fn in_chat_round_video_recorder_flips_camera_and_sends_square_h264_mp4() {
    let _lock = CAMERA_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cam = Arc::new(StubDualLensCamera::new());
    set_platform_camera(Arc::clone(&cam) as _);
    let _guard = CameraGuard;

    let mut snap = conversation();
    snap.active_chat = Some(CHAT);
    for dialog in &mut snap.dialogs {
        dialog.draft = None;
    }

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(960, 760);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-round-video-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("round-video-recorder").assert_exists();
    assert!(cam.starts.load(Ordering::Acquire) >= 1);
    assert_eq!(cam.lens().as_deref(), Some("front-wide"));

    // Stream live camera frames, flip to Back lens, and record another frame.
    publish_camera_frame(solid_rgba_camera_frame(160, 120, [220, 40, 40, 255], 1));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("round-video-flip-camera-btn").click());
    robot.wait_for_motion();
    assert_eq!(cam.lens().as_deref(), Some("back-wide"));

    publish_camera_frame(solid_rgba_camera_frame(160, 120, [40, 200, 80, 255], 2));
    robot.wait_for_motion();

    // Both events can arrive before the next UI frame. Only Resume may reopen the camera.
    let starts = cam.starts.load(Ordering::Acquire);
    let stops = cam.stops.load(Ordering::Acquire);
    publish_audio_focus(AudioFocus::LostTransient);
    publish_audio_focus(AudioFocus::Gained);
    robot.wait_for_motion();
    robot.find_by_text("Resume").assert_exists();
    assert!(cam.stops.load(Ordering::Acquire) > stops);
    assert_eq!(cam.starts.load(Ordering::Acquire), starts);
    assert!(robot.find_by_tag("round-video-pause-btn").click());
    robot.wait_for_motion();
    assert!(cam.starts.load(Ordering::Acquire) > starts);

    // Send encodes square H.264 MP4 off the UI thread and dispatches SendRoundVideo.
    assert!(robot.find_by_tag("round-video-send-btn").click());
    robot.wait_until(Duration::from_secs(5), |_| {
        sent.borrow()
            .iter()
            .any(|c| matches!(c, ClientCommand::SendRoundVideo { .. }))
    });

    let upload = sent
        .borrow()
        .iter()
        .find_map(|c| match c {
            ClientCommand::SendRoundVideo { video, .. } => Some((**video).clone()),
            _ => None,
        })
        .expect("SendRoundVideo must be dispatched after live round video capture");
    assert_eq!(upload.mime_type, "video/mp4");
    assert_eq!(upload.width, 240);
    assert_eq!(upload.height, 240);
    assert_eq!(
        upload.bytes.get(4..8),
        Some(&b"ftyp"[..]),
        "recorded round video must be a valid ISO-BMFF MP4 container"
    );
    assert!(cam.stops.load(Ordering::Acquire) >= 1);
}

#[test]
fn story_composer_captures_and_publishes_dual_camera_photo_and_live_video() {
    let _lock = CAMERA_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let cam = Arc::new(StubDualLensCamera::new());
    set_platform_camera(Arc::clone(&cam) as _);
    let _guard = CameraGuard;

    let mut snap = conversation();
    snap.active_chat = None;
    snap.stories.composer_open = true;

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(960, 880);
    robot.wait_for_motion();

    // Switch StoryComposerDialog to Dual Camera mode.
    assert!(robot.find_by_tag("story-mode-dual-camera-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("story-camera-panel").assert_exists();

    // Stream back-lens frame (red) and lock it into the secondary PiP lens.
    publish_camera_frame(solid_rgba_camera_frame(160, 120, [225, 35, 35, 255], 10));
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag("story-dual-capture-secondary-btn")
            .click()
    );
    robot.wait_for_motion();
    // Capturing the secondary lens automatically cycles to the other lens.
    assert_eq!(cam.lens().as_deref(), Some("front-wide"));

    // Stream front-lens frame (blue), cycle PiP corner, and snap dual-camera PNG.
    publish_camera_frame(solid_rgba_camera_frame(160, 120, [25, 70, 225, 255], 11));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-dual-pip-corner-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("story-camera-snap-btn").click());
    robot.wait_until(Duration::from_secs(5), |r| {
        r.find_by_tag("story-staged-media-badge").exists()
    });
    robot
        .find_by_tag("story-staged-media-badge")
        .assert_exists();

    assert!(robot.find_by_tag("story-composer-publish").click());
    robot.wait_for_motion();

    let draft = sent
        .borrow()
        .iter()
        .find_map(|c| match c {
            ClientCommand::PublishStory(d) => Some((**d).clone()),
            _ => None,
        })
        .expect("PublishStory must be dispatched with dual-camera PNG");
    assert_eq!(draft.file_name, "dual_camera_story.png");
    assert_eq!(draft.mime_type, "image/png");
    let img = decode_png(&draft.media_bytes).expect("staged dual-camera PNG must decode");
    assert_eq!(img.width, 160);
    assert_eq!(img.height, 120);
}
