//! Headless UI tests for the pre-send media editor (`M02`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

mod support;

use crangram_client::{
    CaptionPlacement, ClientCommand, MediaQuality, MediaRotation, MediaSpoilerMode, RgbaImage,
    encode_png,
};
use cranpose_services::{
    BytesContent, ContentFolderRef, ContentHandle, ContentMetadata, FilePicker, FilePickerError,
    FilePickerOptions, PickerFuture, clear_platform_file_picker, set_platform_file_picker,
};
use support::{CHAT, conversation, render};

struct PngPicker(Vec<u8>);

impl FilePicker for PngPicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let bytes = self.0.clone();
        Box::pin(async move {
            let mut info = ContentMetadata::named("sample.png");
            info.mime_type = Some("image/png".into());
            Ok(Some(BytesContent::new(info, bytes).handle()))
        })
    }

    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

struct PickerGuard;
impl Drop for PickerGuard {
    fn drop(&mut self) {
        clear_platform_file_picker();
    }
}

fn sample_png() -> Vec<u8> {
    let mut pixels = vec![0u8; 40 * 20 * 4];
    for chunk in pixels.as_chunks_mut::<4>().0 {
        *chunk = [40, 120, 200, 255];
    }
    let img = RgbaImage::new(40, 20, pixels).expect("valid png");
    encode_png(&img, 6).expect("encode png")
}

#[test]
fn media_editor_opens_edits_crop_rotate_draw_spoiler_caption_placement_and_sends() {
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;

    let snap = conversation();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-edit-media").click());
    robot.wait_for_motion();

    assert!(
        robot.find_by_tag("media-editor-dialog").exists(),
        "Edit Photo must open the pre-send media editor dialog"
    );

    assert!(robot.find_by_tag("media-editor-crop-square").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-rotate-btn").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("media-editor-tab-draw").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-draw-mark-btn").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("media-editor-tab-options").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-spoiler-toggle").click());
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag("media-editor-caption-placement-toggle")
            .click()
    );
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-quality-compact").click());
    robot.wait_for_motion();

    assert!(
        robot.find_by_tag("media-editor-spoiler-badge").exists(),
        "toggling spoiler must show spoiler cover preview badge"
    );

    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();

    assert!(
        !robot.find_by_tag("media-editor-dialog").exists(),
        "sending edited media must close the dialog"
    );

    let commands = sent.borrow();
    let edited = commands.iter().find_map(|cmd| match cmd {
        ClientCommand::SendEditedMedia { target, request } => Some((target, request)),
        _ => None,
    });
    let (target, request) = edited.expect("must dispatch SendEditedMedia");
    assert_eq!(target.chat, CHAT);
    assert_eq!(request.spec.rotation, MediaRotation::Deg90);
    assert!(!request.spec.crop.is_full());
    assert_eq!(request.spec.strokes.len(), 1);
    assert_eq!(request.spec.spoiler, MediaSpoilerMode::Spoiler);
    assert_eq!(request.spec.caption_placement, CaptionPlacement::Above);
    assert_eq!(request.spec.quality, MediaQuality::Compact);
}

#[test]
fn choosing_a_schedule_before_editing_changes_the_action_after_rotation() {
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();
    for tag in [
        "composer-attach-btn",
        "composer-schedule-1h",
        "composer-attach-btn",
        "composer-attach-edit-media",
        "media-editor-rotate-btn",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(
        robot.find_by_text("Schedule").exists(),
        "editor must identify delayed delivery"
    );
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SendEditedMedia { target, request }
        if target.chat == CHAT && request.spec.rotation == MediaRotation::Deg90
        && matches!(request.delivery, crangram_client::SendDeliveryMode::Scheduled(at) if i64::from(at) > crangram_client::schedule_now())
    )));
}
