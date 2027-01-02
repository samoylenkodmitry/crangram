//! Headless UI tests for the pre-send media editor (`M02`).

#![cfg(feature = "preview")]

use std::{cell::RefCell, rc::Rc};

#[path = "support/profile_settings.rs"]
mod profile_settings;
#[path = "support/settings.rs"]
mod settings_page;
mod support;

use crangram_client::{
    CaptionPlacement, ClientCommand, MediaDeliveryFormat, MediaOverlay, MediaQuality,
    MediaRotation, MediaSpoilerMode, RgbaImage, StickerBadgeKind, encode_png,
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

struct NamedPicker {
    name: String,
    mime: String,
    bytes: Vec<u8>,
}

impl FilePicker for NamedPicker {
    fn pick_file(
        &self,
        options: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        assert!(
            options
                .filters
                .iter()
                .any(|filter| filter.extensions.iter().any(|ext| ext == "mp4"))
        );
        assert!(options.mime_types().iter().any(|mime| mime == "video/mp4"));
        let name = self.name.clone();
        let mime = self.mime.clone();
        let bytes = self.bytes.clone();
        Box::pin(async move {
            let mut info = ContentMetadata::named(name);
            info.mime_type = Some(mime);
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

#[test]
fn media_editor_freeform_crop_adjustments_and_movable_overlays_dispatch_and_bake() {
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;

    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-edit-media").click());
    robot.wait_for_motion();

    // Freeform crop handles adjust TL and BR corners independently.
    assert!(robot.find_by_tag("media-editor-crop-tl-in").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-crop-br-in").click());
    robot.wait_for_motion();

    // Adjust tab steps exposure, warmth, and blur.
    assert!(robot.find_by_tag("media-editor-tab-adjust").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-adj-exposure-inc").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-adj-warmth-inc").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-adj-blur-inc").click());
    robot.wait_for_motion();

    // Overlays tab adds text, arrow, and sticker badge, then moves the selected overlay.
    assert!(robot.find_by_tag("media-editor-tab-overlays").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-overlay-text-input").click());
    assert!(robot.shell_mut().on_paste("HELLO"));
    assert!(robot.find_by_tag("media-editor-add-text-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-add-arrow-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-add-sticker-star").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-overlay-move-right").click());
    robot.wait_for_motion();

    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();

    let commands = sent.borrow();
    let req = commands
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::SendEditedMedia { request, .. } => Some(request),
            _ => None,
        })
        .expect("SendEditedMedia dispatched");
    assert_eq!(req.spec.crop.left_permille, 50);
    assert_eq!(req.spec.crop.top_permille, 50);
    assert_eq!(req.spec.crop.width_permille, 900);
    assert_eq!(req.spec.adjustments.exposure, 20);
    assert_eq!(req.spec.adjustments.warmth, 25);
    assert_eq!(req.spec.adjustments.blur_radius, 2);
    assert_eq!(req.spec.overlays.len(), 3);
    assert!(matches!(&req.spec.overlays[0], MediaOverlay::Text { text, .. } if text == "HELLO"));
    assert!(matches!(&req.spec.overlays[1], MediaOverlay::Arrow { .. }));
    assert!(matches!(
        &req.spec.overlays[2],
        MediaOverlay::Sticker {
            badge: StickerBadgeKind::Star,
            x_permille: 530,
            ..
        }
    ));
}

#[test]
fn media_editor_video_offers_mute_as_gif_toggle_and_dispatches_muted_gif() {
    set_platform_file_picker(Rc::new(NamedPicker {
        name: "demo.mp4".to_owned(),
        mime: "application/octet-stream".to_owned(),
        bytes: include_bytes!("../../crangram-client/tests/support/tone.mp4").to_vec(),
    }));
    let _guard = PickerGuard;

    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(private_editor(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-edit-media").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-tab-options").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-mute-gif-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-effect").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("c08-effect-71").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();

    let commands = sent.borrow();
    let req = commands
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::SendEditedMedia { request, .. } => Some(request),
            _ => None,
        })
        .expect("SendEditedMedia dispatched");
    assert_eq!(req.spec.delivery, MediaDeliveryFormat::MutedGif);
    assert_eq!(req.mime_type, "video/mp4");
    assert_eq!(req.effect_id, Some(71));
}

fn private_editor() -> crangram_client::AppSnapshot {
    let mut snap = conversation();
    snap.effects_dice_emoji
        .available_effects
        .push(crangram_client::MessageEffectItem {
            id: 71,
            emoticon: "🍀".into(),
            static_icon_id: None,
            effect_sticker_id: 41,
            effect_animation_id: None,
            premium_required: false,
        });
    snap.effects_dice_emoji.selected_effect_id = Some(89);
    snap
}

#[test]
fn private_photo_effect_stays_in_the_editor_until_the_user_sends() {
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;
    let snap = private_editor();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(320, 568);
    robot
        .shell_mut()
        .set_pointer_source(cranpose::prelude::PointerSource::Touch);
    for tag in ["composer-attach-btn", "composer-attach-edit-media"] {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
    }
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").long_press());
    robot.wait_for_motion();
    assert!(
        !sent
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::SendEditedMedia { .. })),
        "holding Send must open the effect picker without sending"
    );
    robot.find_by_tag("message-effect-grid").assert_exists();
    assert!(!robot.find_by_tag("c08-effect-clear").exists());
    assert!(robot.find_by_tag("c08-effect-71").click());
    robot.wait_for_motion();
    robot.find_by_text("🍀").assert_exists();
    for tag in [
        "media-editor-effect",
        "c08-effect-clear",
        "media-editor-effect",
        "c08-effect-71",
        "media-editor-send-btn",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    assert!(!sent.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SelectMessageEffect(_) | ClientCommand::SetAlbumEffect { .. }
    )));
    for tag in [
        "composer-attach-btn",
        "composer-attach-edit-media",
        "media-editor-send-btn",
    ] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    let requests: Vec<_> = sent
        .borrow()
        .iter()
        .filter_map(|cmd| match cmd {
            ClientCommand::SendEditedMedia { request, .. } => Some(request.effect_id),
            _ => None,
        })
        .collect();
    assert_eq!(requests, [Some(71), None]);
}

#[test]
fn groups_do_not_offer_editor_effects() {
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;
    let mut snap = private_editor();
    let chat = crangram_client::ChatId::Group(4);
    snap.active_chat = Some(chat);
    snap.dialogs[0].id = chat;
    let mut robot = render(snap, |_| {});
    for tag in ["composer-attach-btn", "composer-attach-edit-media"] {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
    }
    robot.wait_for_motion();
    robot.find_by_tag("media-editor-send-btn").assert_exists();
    assert!(!robot.find_by_tag("media-editor-effect").exists());
}

struct SequencePicker {
    items: std::sync::Mutex<std::collections::VecDeque<(String, String, Vec<u8>)>>,
}

impl FilePicker for SequencePicker {
    fn pick_file(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentHandle>, FilePickerError>> {
        let next = self.items.lock().expect("lock").pop_front();
        Box::pin(async move {
            Ok(next.map(|(name, mime, bytes)| {
                let mut info = ContentMetadata::named(name);
                info.mime_type = Some(mime);
                BytesContent::new(info, bytes).handle()
            }))
        })
    }

    fn pick_folder(
        &self,
        _: FilePickerOptions,
    ) -> PickerFuture<Result<Option<ContentFolderRef>, FilePickerError>> {
        Box::pin(async { Ok(None) })
    }
}

fn sample_video() -> Vec<u8> {
    let frames: Vec<crangram_client::CapturedRgbaFrame> = (0..6)
        .map(|i| {
            crangram_client::CapturedRgbaFrame::new(
                64,
                64,
                vec![(i * 40) as u8; 64 * 64 * 4],
                (i as u64) * 500,
            )
            .expect("frame")
        })
        .collect();
    crangram_client::recompress_rgba_video(&frames, MediaQuality::Original)
        .expect("encode test mp4")
}

#[test]
fn profile_video_publishes_only_the_reviewed_frame_and_audience() {
    use crangram_client::{ProfileMediaState, ProfilePhotoVisibility};
    let clip = sample_video();
    let item = (
        "avatar.mp4".to_owned(),
        "video/mp4".to_owned(),
        clip.clone(),
    );
    let picker = SequencePicker {
        items: std::sync::Mutex::new([item.clone(), item].into()),
    };
    let _guard = PickerGuard;
    set_platform_file_picker(Rc::new(picker));
    let snap = profile_settings::settings_snapshot(ProfileMediaState {
        photos_loaded: true,
        ..ProfileMediaState::default()
    });
    let uploads = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&uploads);
    let mut robot = render(snap, move |command| {
        if let ClientCommand::UploadProfileMedia {
            visibility,
            video_start_ts,
            bytes,
            ..
        } = command
        {
            sink.borrow_mut().push((visibility, video_start_ts, bytes));
        }
    });
    robot.set_viewport(420, 780);
    support::open_settings(&mut robot);
    settings_page::tap_setting(&mut robot, "settings-profile-media");
    robot.wait_for_motion();
    assert!(robot.find_by_tag("profile-vis-fallback").click());
    robot.wait_for_motion();
    for action in ["profile-preview-cancel", "profile-preview-publish"] {
        assert!(robot.find_by_tag("profile-upload-video").click());
        robot.wait_for_motion();
        robot
            .find_by_tag("profile-audience-warning")
            .assert_exists();
        assert!(robot.find_by_tag("profile-cover-next").click());
        robot.wait_for_motion();
        robot
            .find_by_text("Cover frame 2 of 6 · 0.500 s")
            .assert_exists();
        assert!(uploads.borrow().is_empty());
        assert!(robot.find_by_tag(action).click());
        robot.wait_for_motion();
    }
    assert_eq!(
        *uploads.borrow(),
        vec![(ProfilePhotoVisibility::PublicFallback, Some(0.5), clip)]
    );
}

#[test]
fn media_editor_hd_button_selects_hd_or_standard_without_opening_options() {
    for (presses, quality) in [(1, MediaQuality::High), (2, MediaQuality::Standard)] {
        set_platform_file_picker(Rc::new(PngPicker(sample_png())));
        let _guard = PickerGuard;
        let sent = Rc::new(RefCell::new(None));
        let sink = Rc::clone(&sent);
        let mut robot = render(conversation(), move |cmd| {
            if let ClientCommand::SendEditedMedia { request, .. } = cmd {
                sink.replace(Some(request.spec.quality));
            }
        });
        robot.set_viewport(320, 568);
        for tag in ["composer-attach-btn", "composer-attach-edit-media"] {
            robot.wait_for_motion();
            assert!(robot.find_by_tag(tag).click(), "{tag}");
        }
        for _ in 0..presses {
            robot.wait_for_motion();
            assert!(robot.find_by_tag("media-editor-hd").click());
        }
        robot.wait_for_motion();
        assert!(robot.find_by_tag("media-editor-send-btn").click());
        assert_eq!(*sent.borrow(), Some(quality));
    }
}

#[test]
fn live_photo_uses_the_clip_picked_in_the_editor_and_can_switch_to_loop() {
    let clip = sample_video();
    let queue = [
        ("demo.png".to_owned(), "image/png".to_owned(), sample_png()),
        (
            "motion.mp4".to_owned(),
            "video/mp4".to_owned(),
            clip.clone(),
        ),
    ];
    set_platform_file_picker(Rc::new(SequencePicker {
        items: std::sync::Mutex::new(queue.into()),
    }));
    let _guard = PickerGuard;
    let sent = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| {
        if let ClientCommand::SendEditedMedia { request, .. } = cmd {
            sink.replace(Some(request.spec));
        }
    });
    robot.set_viewport(390, 844);
    for tag in [
        "composer-attach-btn",
        "composer-attach-edit-media",
        "media-editor-tab-motion",
        "media-editor-live-motion",
        "media-editor-live-loop",
        "media-editor-send-btn",
    ] {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
    }
    robot.wait_for_motion();
    let spec = sent.borrow_mut().take().expect("edited photo");
    assert_eq!(spec.live_photo, crangram_client::LivePhotoMode::Loop);
    assert!(
        spec.live_video_bytes
            .is_some_and(|bytes| bytes.as_slice() == clip)
    );
}

#[test]
fn live_photo_rejects_an_invalid_clip_and_keeps_the_photo_for_retry() {
    let queue = [
        ("demo.png".to_owned(), "image/png".to_owned(), sample_png()),
        (
            "bad.mp4".to_owned(),
            "video/mp4".to_owned(),
            b"ftypisom".to_vec(),
        ),
    ];
    set_platform_file_picker(Rc::new(SequencePicker {
        items: std::sync::Mutex::new(queue.into()),
    }));
    let _guard = PickerGuard;
    let sent = Rc::new(RefCell::new(None));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| {
        if let ClientCommand::SendEditedMedia { request, .. } = cmd {
            sink.replace(Some(request.spec));
        }
    });
    robot.set_viewport(390, 844);
    for tag in [
        "composer-attach-btn",
        "composer-attach-edit-media",
        "media-editor-tab-motion",
        "media-editor-live-motion",
    ] {
        robot.wait_for_motion();
        assert!(robot.find_by_tag(tag).click(), "{tag}");
    }
    robot.wait_for_motion();
    robot
        .find_by_tag("media-editor-motion-error")
        .assert_exists();
    let _ = robot.find_by_tag("media-editor-send-btn").click();
    assert!(sent.borrow().is_none());
    assert!(robot.find_by_tag("media-editor-live-still").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    let spec = sent.borrow_mut().take().expect("still photo");
    assert_eq!(spec.live_photo, crangram_client::LivePhotoMode::Still);
    assert!(spec.live_video_bytes.is_none());
}

#[test]
fn media_editor_video_trims_recompresses_and_picks_custom_cover_frame() {
    let video_bytes = sample_video();
    let cover_png = sample_png();

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(("demo.mp4".to_owned(), "video/mp4".to_owned(), video_bytes));
    queue.push_back((
        "cover.png".to_owned(),
        "image/png".to_owned(),
        cover_png.clone(),
    ));
    set_platform_file_picker(Rc::new(SequencePicker {
        items: std::sync::Mutex::new(queue),
    }));
    let _guard = PickerGuard;

    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(conversation(), move |cmd| sink.borrow_mut().push(cmd));
    robot.set_viewport(390, 844);
    robot.wait_for_motion();

    assert!(robot.find_by_tag("composer-attach-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("composer-attach-edit-media").click());
    robot.wait_for_motion();

    robot.find_by_tag("media-editor-video-tool").assert_exists();
    assert!(robot.find_by_tag("media-editor-trim-start-inc").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-trim-end-dec").click());
    robot.wait_for_motion();
    assert!(
        robot
            .find_by_tag("media-editor-video-quality-compact")
            .click()
    );
    robot.wait_for_motion();
    for _ in 0..8 {
        if let Some(pos) = robot.find_by_tag("media-editor-video-tool").center() {
            robot.mouse_move(pos.x, pos.y);
            robot.shell_mut().pointer_scrolled(0.0, -80.0);
            robot.wait_for_motion();
        }
    }
    assert!(robot.find_by_tag("media-editor-cover-ts-inc").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-cover-pick-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();

    let commands = sent.borrow();
    let req = commands
        .iter()
        .find_map(|cmd| match cmd {
            ClientCommand::SendEditedMedia { request, .. } => Some(request),
            _ => None,
        })
        .expect("SendEditedMedia dispatched");
    assert_eq!(req.spec.video_trim.start_ms, 500);
    assert!(req.spec.video_trim.end_ms > 500);
    assert_eq!(req.spec.quality, MediaQuality::Compact);
    assert_eq!(
        req.spec.video_cover,
        crangram_client::VideoCoverSelection::CustomImage {
            bytes: cover_png,
            timestamp_ms: Some(1000),
        }
    );
}

#[test]
fn failed_quoted_photo_keeps_the_edits_for_an_explicit_unquoted_retry() {
    use crangram_client::{DraftReply, MessageQuote, SelectedQuote, client::DispatchFeedback};
    set_platform_file_picker(Rc::new(PngPicker(sample_png())));
    let _guard = PickerGuard;
    let mut snap = conversation();
    let selection = SelectedQuote {
        source: crangram_client::ChatId::User(2),
        message_id: 1,
        excerpt: MessageQuote::selected("🦀 blue", &[], 5, 9).expect("selected"),
    };
    snap.active_draft_external = Some(selection.clone());
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&sent);
    let preview = crangram_ui::PreviewCommands::new(move |cmd| match cmd {
        ClientCommand::SendEditedMedia { target, request } => {
            assert_eq!(target.chat, CHAT);
            sink.borrow_mut().push(request);
        }
        ClientCommand::SetDraftReply { .. } | ClientCommand::SendAttachment { .. } => {
            panic!("unexpected change to draft")
        }
        _ => {}
    })
    .with_feedback(|cmd| {
        if matches!(cmd, ClientCommand::SendEditedMedia { request, .. } if request.reply.is_some())
        {
            DispatchFeedback::KeepDraft
        } else {
            DispatchFeedback::Handled
        }
    });
    let mut robot = support::render_commands(snap, preview, None);
    robot.set_viewport(320, 720);
    robot.wait_for_motion();
    for tag in ["composer-attach-btn", "composer-attach-edit-media"] {
        assert!(robot.find_by_tag(tag).click(), "{tag}");
        robot.wait_for_motion();
    }
    robot.find_by_tag("media-editor-reply").assert_exists();
    assert!(robot.find_by_tag("media-editor-rotate-btn").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-caption-input").click());
    assert!(robot.shell_mut().on_paste("Keep my caption"));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();
    robot.find_by_tag("media-editor-send-error").assert_exists();
    assert!(robot.find_by_tag("remove-media-reply").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-editor-reply").exists());
    assert!(robot.find_by_tag("media-editor-send-btn").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("media-editor-dialog").exists());
    let sent = sent.borrow();
    let [first, retry] = sent.as_slice() else {
        panic!("expected two attempts")
    };
    assert_eq!(first.reply, Some(DraftReply::External(selection)));
    assert!(retry.reply.is_none());
    assert_eq!(first.spec.rotation, MediaRotation::Deg90);
    assert_eq!(first.spec, retry.spec);
    assert_eq!(retry.caption, "Keep my caption");
}
